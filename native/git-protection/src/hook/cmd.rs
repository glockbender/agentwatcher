//! Reads the command line `cmd /c` runs, far enough to find `git` and `cd` in it. `cmd` comes
//! up only inside another command; the hook reads no input as `cmd` of its own (ADR-0033).

use super::commands::{self, git_subcommand};
use super::powershell::DYNAMIC;
use super::shell::{self, Command, DEPTH_LIMIT, Parsed, TOO_DEEP};
use std::time::Instant;

type Check<T> = Result<T, String>;

/// The command line after `/c` or `/k`. Without one `cmd` reads its commands from its input,
/// which the hook does not see.
pub(super) fn launched_script(args: &[String]) -> Result<String, &'static str> {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        // Git Bash turns `/c` into a path, so `//c` is how it is written there.
        let Some(option) = arg.strip_prefix("//").or_else(|| arg.strip_prefix('/')) else {
            break;
        };
        // No other switch of `cmd` starts with these letters, and the command may follow
        // without a blank: `cmd /cgit push` runs `git push`.
        if option
            .chars()
            .next()
            .is_some_and(|c| matches!(c.to_ascii_lowercase(), 'c' | 'k' | 'r'))
        {
            let script = std::iter::once(&option[1..])
                .chain(args[i + 1..].iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            let trimmed = script.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(trimmed);
            return Ok(unquoted.to_owned());
        }
        i += 1;
    }
    Err("cmd reading its commands from its input")
}

/// Whether `/k` keeps `cmd` open for more commands after the one it is given (ADR-0070).
pub(super) fn stays_open(args: &[String]) -> bool {
    args.iter()
        .map_while(|arg| arg.strip_prefix("//").or_else(|| arg.strip_prefix('/')))
        .filter_map(|option| option.chars().next())
        .map(|letter| letter.to_ascii_lowercase())
        .find(|letter| matches!(letter, 'c' | 'k' | 'r'))
        == Some('k')
}

struct Line {
    words: Vec<String>,
    /// A pipe or a `<` gives the command its input.
    fed: bool,
    /// Inside `( … )`, a block whose folder changes the hook does not follow.
    grouped: bool,
    /// A redirection writes to a file the hook cannot rule out as Git's own
    /// (`commands::may_name_git_files`, or one `%` or `!` names).
    writes: bool,
}

/// Splits at `&`, `&&`, `|`, `||`, brackets and line ends outside quotes; `^` escapes the next
/// character. A word keeps no quotes, and one with `%` or `!` expands when it runs. A
/// redirection goes with its file, even written against a word: `main>nul` is `main`.
fn lines(text: &str) -> Vec<Line> {
    let mut split = Split::default();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                split.started = true;
            }
            '^' if !quoted => {
                if let Some(next) = chars.next() {
                    split.word.push(next);
                    split.started = true;
                }
            }
            '>' | '<' if !quoted => {
                // `2>` names a handle, not a word.
                if split.word.len() == 1 && split.word.bytes().all(|b| b.is_ascii_digit()) {
                    split.word.clear();
                    split.started = false;
                }
                split.end_word();
                split.fed |= c == '<';
                chars.next_if_eq(&'>');
                if chars.next_if_eq(&'&').is_some() {
                    while chars.next_if(char::is_ascii_digit).is_some() {}
                } else {
                    split.target = true;
                }
            }
            '&' | '|' | '(' | ')' | '\n' | '\r' if !quoted => {
                // `x | (bash)` gives the commands in the brackets their input.
                let fed = c == '(' && split.fed;
                split.end_line();
                split.fed = fed || (c == '|' && chars.next_if_eq(&'|').is_none());
                match c {
                    '(' => split.depth += 1,
                    ')' => split.depth = split.depth.saturating_sub(1),
                    _ => {}
                }
            }
            c if c.is_whitespace() && !quoted => split.end_word(),
            _ => {
                split.expands |= matches!(c, '%' | '!');
                split.word.push(c);
                split.started = true;
            }
        }
    }
    split.end_line();
    split.result
}

// Each flag records a separate fact about the word or line being split.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct Split {
    result: Vec<Line>,
    words: Vec<String>,
    word: String,
    started: bool,
    expands: bool,
    /// Whether the next word names the file of a redirection, which is no word of the command.
    target: bool,
    /// `Line::fed` of the line being split.
    fed: bool,
    /// `Line::writes` of the line being split.
    writes: bool,
    depth: usize,
}

impl Split {
    fn end_word(&mut self) {
        if self.started {
            if self.target {
                self.target = false;
                self.writes |= self.expands || commands::may_name_git_files(&self.word);
            } else {
                self.words.push(if self.expands {
                    DYNAMIC.to_owned()
                } else {
                    std::mem::take(&mut self.word)
                });
            }
        }
        self.word.clear();
        self.started = false;
        self.expands = false;
    }

    fn end_line(&mut self) {
        self.end_word();
        self.target = false;
        let writes = std::mem::take(&mut self.writes);
        let fed = std::mem::take(&mut self.fed);
        // `> .git\HEAD` with no command still writes the file.
        if !self.words.is_empty() || writes {
            self.result.push(Line {
                words: std::mem::take(&mut self.words),
                fed,
                grouped: self.depth > 0,
                writes,
            });
        }
    }
}

/// A folder `cd` moves to that the hook can follow: no expansion or wildcard, and no drive
/// unless written with its root, since `cd D:x` without `/d` leaves the current drive alone.
fn usable(path: &str, switches_drive: bool) -> bool {
    let b = path.as_bytes();
    let drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    path != DYNAMIC
        && !path.contains(['*', '?'])
        && (!path.contains(':') || (switches_drive && drive && !path[2..].contains(':')))
}

/// The words without the `@` before a command, which only keeps it from being echoed.
fn unechoed(mut words: Vec<String>) -> Vec<String> {
    if let Some(first) = words.first_mut()
        && let Some(rest) = first.strip_prefix('@')
    {
        if rest.is_empty() {
            words.remove(0);
        } else {
            *first = rest.to_owned();
        }
    }
    words
}

/// Commands of `cmd` itself that only print, beside the programs `commands::harmless` names:
/// none of them runs a program or writes a file. `rem` is a comment.
pub(super) const PRINTS: [&str; 6] = ["rem", "type", "dir", "cls", "ver", "vol"];

/// Reads a `cmd` command line into `parsed`, its commands in `scope`. `filled`: a program fills
/// in what it runs (`shell::Command::filled`).
pub(super) fn read_into(
    text: &str,
    parsed: &mut Parsed,
    scope: usize,
    depth: usize,
    exact: bool,
    filled: bool,
    deadline: Instant,
) -> Check<()> {
    if depth > DEPTH_LIMIT {
        return Err(TOO_DEEP.into());
    }
    // `cmd /c $s` from PowerShell or a POSIX shell runs whatever `$s` holds; `cmd` itself
    // leaves a `$` alone, so one in its command line came from the shell that started it.
    if text.contains('$') {
        parsed.unclear("a cmd command line known only when it runs");
    }
    // A write through a redirection counts once its line has run, as the POSIX reading counts
    // it (`Parsed::unread`).
    let mut wrote = false;
    let mut waits = false;
    for line in lines(text) {
        if Instant::now() >= deadline {
            return Err(super::TIMEOUT.into());
        }
        if std::mem::replace(&mut wrote, line.writes) {
            parsed.unread += 1;
        }
        if line.words.is_empty() {
            continue;
        }
        parsed.total += 1;
        let (words, grouped, fed) = (unechoed(line.words), line.grouped, line.fed);
        if words.is_empty() {
            continue;
        }
        let name = words[0].to_ascii_lowercase();
        // `cd..`, `cd\other` and `D:` change the folder or the drive with no blank after them.
        let glued = ["cd", "chdir", "pushd"].iter().any(|command| {
            name.strip_prefix(command)
                .is_some_and(|rest| rest.starts_with(['.', '\\', '/']))
        });
        let drive =
            name.len() == 2 && name.ends_with(':') && name.as_bytes()[0].is_ascii_alphabetic();
        if glued || drive {
            parsed.unclear("a folder change the hook cannot follow");
            continue;
        }
        match name.as_str() {
            "if" | "for" | "call" | "start" | "goto" => {
                parsed.unclear("a cmd construct the hook does not follow");
                continue;
            }
            "popd" => {
                parsed.unclear("a return to an earlier folder");
                continue;
            }
            "cd" | "chdir" | "pushd" => {
                let args: Vec<_> = words[1..]
                    .iter()
                    .filter(|w| !w.eq_ignore_ascii_case("/d"))
                    .collect();
                let switches_drive = args.len() + 1 < words.len();
                match args.as_slice() {
                    [path] if !grouped && usable(path, switches_drive) => {
                        parsed.commands.push(Command {
                            scope,
                            words: vec!["cd".into(), (*path).clone()],
                            exact: true,
                            drive_paths: false,
                            filled,
                            after_unread: parsed.unread > 0,
                        });
                    }
                    _ => parsed.unclear("a folder change the hook cannot follow"),
                }
                continue;
            }
            _ => {}
        }
        if commands::program(&words[0]) == "git" {
            let args = &words[1..];
            let pos = git_subcommand(args);
            if args[..(pos + 1).min(args.len())]
                .iter()
                .any(|w| w == DYNAMIC)
            {
                parsed.unclear("a Git command whose subcommand is known only when it runs");
            }
        }
        if words[0] == DYNAMIC {
            parsed.unclear("a program named only when it runs");
            continue;
        }
        let exact = exact && !grouped;
        let harmless = commands::harmless(&words) || PRINTS.contains(&name.as_str());
        let launched = shell::launched(words, parsed, scope, depth, exact, filled, deadline)?;
        waits |= std::mem::take(&mut parsed.waits) && !fed;
        match launched {
            Some(command) if commands::moves_folder(&command.words) => {
                parsed.unclear("a folder change through another program");
            }
            Some(command) => parsed.commands.push(command),
            // It may have switched the branch a later push goes from.
            None if !harmless => parsed.unread += 1,
            None => {}
        }
    }
    parsed.waits |= waits;
    Ok(())
}
