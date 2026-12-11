//! Extracts commands and their working-directory scopes without executing shell input.
//! Heredoc bodies are code only when their pipeline feeds an interpreter.

use super::commands::{self, Embedded};
use super::{cmd, powershell};
use std::mem;
use std::time::Instant;

// Each flag records a separate fact about how the command was found.
#[allow(clippy::struct_excessive_bools)]
pub(super) struct Command {
    pub(super) scope: usize,
    pub(super) words: Vec<String>,
    /// Whether this command was found with names read exactly as written as well: no command
    /// that started it, no other launcher in that same command, and for a heredoc body no
    /// stage of the pipeline that hands it to a shell, is found only the way the system finds
    /// names. A branch it switches to is remembered only then, since `EVAL git checkout x`
    /// finds no `EVAL`; otherwise the policy is unsure of the branch.
    pub(super) exact: bool,
    /// Whether Git Bash on Windows runs this command, so a folder it names as `/c/x` is
    /// `C:/x`. Only the POSIX reading of a command on Windows says so, and what it reads inside
    /// that text inherits it; a command another reader hands over never does: a `bash` that
    /// PowerShell starts may as well be WSL's, where `/c/x` is no drive.
    pub(super) drive_paths: bool,
    /// Found inside a script or command that a program fills in or runs elsewhere (`xargs`,
    /// `parallel`, `find -exec`, `git submodule foreach`, `ssh`): its words are not all it runs.
    pub(super) filled: bool,
    /// A command the policy does not read ran earlier in the input, or one wrote through a
    /// redirection: either may have switched the branch.
    pub(super) after_unread: bool,
}

pub(super) struct Parsed {
    pub(super) parents: Vec<usize>,
    /// Only the commands the policy reads: `git`, `cd` and `pushd`.
    pub(super) commands: Vec<Command>,
    /// Every simple command in the input, the dropped ones included, so the policy can tell
    /// a lone `git push` from one that shares the input with commands it never sees.
    pub(super) total: usize,
    /// The first thing a PowerShell or `cmd` reading could not follow for certain, such as a
    /// program named only when it runs (ADR-0033).
    pub(super) unclear: Option<String>,
    /// Whether the input, or a script decoded from it, mentions a push in any spelling the
    /// readers undo: an unclear input is refused only then.
    pub(super) push_words: bool,
    /// How many commands so far the policy does not read and cannot call harmless.
    pub(super) unread: usize,
}

impl Parsed {
    pub(super) fn new(text: &str) -> Self {
        Self {
            parents: vec![0],
            commands: Vec::new(),
            total: 0,
            unclear: None,
            push_words: push_words(text),
            unread: 0,
        }
    }

    pub(super) fn unclear(&mut self, reason: &str) {
        self.unclear.get_or_insert_with(|| reason.to_owned());
    }

    pub(super) fn child_scope(&mut self, parent: usize) -> usize {
        self.parents.push(parent);
        self.parents.len() - 1
    }
}

/// Whether the text says `push` once the quotes and escapes of POSIX shells, PowerShell and
/// `cmd` are taken out, with blanks and the characters that join strings: `pu''sh`, ``pu`sh``,
/// `pu^sh`, `pu$()sh` and `'pu' + 'sh'` all run `push`. A push spelled from character codes is
/// not found (ADR-0033).
pub(super) fn push_words(text: &str) -> bool {
    text.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '`' | '\''
                        | '"'
                        | '^'
                        | '\\'
                        | '$'
                        | '('
                        | ')'
                        | '{'
                        | '}'
                        | '+'
                        | ','
                        | '\u{2018}'
                        | '\u{2019}'
                        | '\u{201A}'
                        | '\u{201B}'
                        | '\u{201C}'
                        | '\u{201D}'
                        | '\u{201E}'
                )
        })
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .contains("push")
}

pub(super) const DEPTH_LIMIT: usize = 6;
pub(super) const TOO_DEEP: &str = "The shell nesting is too deep to check. Split the command.";
type Check<T> = Result<T, String>;

#[cfg(test)]
pub(super) fn parse(text: &str, deadline: Instant) -> Check<Parsed> {
    let mut parsed = Parsed::new(text);
    read_into(text, &mut parsed, 0, 0, true, false, deadline)?;
    Ok(parsed)
}

/// Reads POSIX shell text into `parsed`, its commands in `scope`. `drive_paths`: Git Bash on
/// Windows runs it (`Command::drive_paths`).
pub(super) fn read_into(
    text: &str,
    parsed: &mut Parsed,
    scope: usize,
    depth: usize,
    exact: bool,
    drive_paths: bool,
    deadline: Instant,
) -> Check<()> {
    let normalized = normalize(text);
    Parser::new(&normalized, 0, depth, scope, exact, parsed, deadline)?
        .drive_paths(drive_paths)
        .scan(false)?;
    Ok(())
}

/// One command another reader found, as this module reads its words: the scripts it runs
/// inside itself are read into `parsed`, and the command is returned when the policy reads it.
/// `filled`: a program fills in what that reader's text runs (`Command::filled`). A command it
/// returns nothing for is the caller's to count in `Parsed::unread`.
pub(super) fn launched(
    words: Vec<String>,
    parsed: &mut Parsed,
    scope: usize,
    depth: usize,
    exact: bool,
    filled: bool,
    deadline: Instant,
) -> Check<Option<Command>> {
    let mut parser = Parser::new("", 0, depth, scope, exact, parsed, deadline)?;
    parser.filled = filled;
    parser.nested_command(words, depth, exact)
}

fn normalize(text: &str) -> String {
    text.replace('\r', "").replace("\\\n", "")
}

#[derive(Default)]
struct Pipeline {
    commands: Vec<Command>,
    // Once a heredoc has been seen, remember whether a later stage interprets it as code.
    interpreters: Vec<bool>,
    // Whether a stage feeds a shell only when names are read the way the system finds them.
    loose: bool,
    delimiters: Vec<(usize, String)>,
}

// Each flag records a separate fact about the text being read.
#[allow(clippy::struct_excessive_bools)]
struct Parser<'a, 'p> {
    text: &'a str,
    pos: usize,
    depth: usize,
    scope: usize,
    exact: bool,
    /// Whether a program fills in what this text runs (`shell::Command::filled`).
    filled: bool,
    parsed: &'p mut Parsed,
    deadline: Instant,
    words: Vec<String>,
    pipe: Pipeline,
    redirected: bool,
    /// A redirection writes to a file the hook cannot rule out as Git's own: one in `.git`, or
    /// one named through the shell.
    writes_unknown: bool,
    // Whether the body is code, whether that was found with exact names, and its delimiter.
    heredocs: Vec<(bool, bool, String)>,
    groups: Vec<(u8, usize)>,
    drive_paths: bool,
}

impl<'a, 'p> Parser<'a, 'p> {
    fn new(
        text: &'a str,
        pos: usize,
        depth: usize,
        scope: usize,
        exact: bool,
        parsed: &'p mut Parsed,
        deadline: Instant,
    ) -> Check<Self> {
        if depth > DEPTH_LIMIT {
            return Err(TOO_DEEP.into());
        }
        Ok(Self {
            text,
            pos,
            depth,
            scope,
            exact,
            filled: false,
            parsed,
            deadline,
            words: vec![],
            redirected: false,
            writes_unknown: false,
            pipe: Pipeline::default(),
            heredocs: vec![],
            groups: vec![],
            drive_paths: false,
        })
    }

    const fn drive_paths(mut self, drive_paths: bool) -> Self {
        self.drive_paths = drive_paths;
        self
    }

    fn remaining(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn child_scope(&mut self) -> usize {
        self.parsed.child_scope(self.scope)
    }

    fn nested(&mut self, text: &str, exact: bool, filled: bool) -> Check<()> {
        if text.is_empty() {
            return Ok(());
        }
        let scope = self.child_scope();
        let text = normalize(text);
        let mut parser = Parser::new(
            &text,
            0,
            self.depth + 1,
            scope,
            exact,
            self.parsed,
            self.deadline,
        )?
        .drive_paths(self.drive_paths);
        parser.filled = filled;
        parser.scan(false)?;
        Ok(())
    }

    fn nested_command(
        &mut self,
        words: Vec<String>,
        depth: usize,
        exact: bool,
    ) -> Check<Option<Command>> {
        if depth > DEPTH_LIMIT {
            return Err(TOO_DEEP.into());
        }
        let found = commands::embedded(&words, commands::program);
        let inner = exact && found == commands::embedded(&words, commands::exact);
        let filled = self.filled || commands::fills_arguments(&words);
        // The command itself gets added words only from a program in front of it.
        let own = self.filled || commands::adds_arguments(&words);
        for script in found {
            match script {
                Embedded::Script(text) => self.nested(&text, inner, filled)?,
                // Another process too, so a folder it changes stays its own.
                Embedded::PowerShell(Ok(text)) => {
                    let scope = self.child_scope();
                    self.parsed.push_words |= push_words(&text);
                    powershell::read_into(
                        &text,
                        self.parsed,
                        scope,
                        self.depth + 1,
                        inner,
                        filled,
                        self.deadline,
                    )?;
                }
                // The script is not there to read, so it may hold a push (ADR-0033).
                Embedded::PowerShell(Err(reason)) | Embedded::Cmd(Err(reason)) => {
                    self.parsed.unclear(reason);
                    self.parsed.push_words = true;
                }
                // `forfiles` undoes character codes, so the line may spell a push the input hid.
                Embedded::Cmd(Ok(text)) => {
                    let scope = self.child_scope();
                    self.parsed.push_words |= push_words(&text);
                    cmd::read_into(
                        &text,
                        self.parsed,
                        scope,
                        self.depth + 1,
                        inner,
                        filled,
                        self.deadline,
                    )?;
                }
                // Its own process, like a script: a `cd` there leaves this shell's folder alone.
                Embedded::Command(args) => {
                    // What runs inside the command is filled in as much as the command itself.
                    let outer = mem::replace(&mut self.filled, filled);
                    let found = self.nested_command(args.to_owned(), depth + 1, inner);
                    self.filled = outer;
                    if let Some(mut command) = found? {
                        command.scope = self.child_scope();
                        command.filled |= filled;
                        self.parsed.commands.push(command);
                    }
                }
            }
        }
        // `env cd x` and `/usr/bin/cd x` leave the folder where it was, and taking them to move it
        // would have the hook judge the next push in another repository.
        if commands::moves_folder(&words) && !commands::moves_this_shells_folder(&words) {
            self.parsed
                .unclear("a folder change through another program");
            return Ok(None);
        }
        if commands::moves_folder(&words)
            || words
                .get(commands::command_index(&words))
                .is_some_and(|w| commands::program(w) == "git")
        {
            return Ok(Some(Command {
                words,
                scope: self.scope,
                exact,
                drive_paths: self.drive_paths,
                filled: own,
                after_unread: self.parsed.unread > 0,
            }));
        }
        Ok(None)
    }

    fn end_command(&mut self) -> Check<()> {
        if !self.words.is_empty() || self.redirected {
            self.parsed.total += 1;
            let words = mem::take(&mut self.words);
            let feeds = commands::reads_stdin(&words, commands::program);
            self.pipe.loose |= feeds != commands::reads_stdin(&words, commands::exact);
            self.pipe.interpreters.push(feeds);
            let harmless = commands::harmless(&words);
            if let Some(command) = self.nested_command(words, self.depth, self.exact)? {
                self.pipe.commands.push(command);
            } else if !harmless {
                self.parsed.unread += 1;
            }
            if mem::take(&mut self.writes_unknown) {
                self.parsed.unread += 1;
            }
            self.redirected = false;
        }
        Ok(())
    }

    fn end_pipeline(&mut self) -> Check<()> {
        self.finish_pipeline(false)
    }

    /// `background`: the pipeline ends with `&`, so it runs in a subshell of its own.
    fn finish_pipeline(&mut self, background: bool) -> Check<()> {
        self.end_command()?;
        let mut pipe = mem::take(&mut self.pipe);
        // A `cd` in a background job or in a pipe of several stages runs in a subshell in bash,
        // and the folder stays where it was; zsh runs a pipe's last stage in the shell itself.
        // Either way the hook cannot say where the next push runs.
        if background || pipe.interpreters.len() > 1 {
            let before = pipe.commands.len();
            pipe.commands
                .retain(|command| !commands::moves_folder(&command.words));
            if pipe.commands.len() < before {
                self.parsed
                    .unclear("a folder change in a pipe or a background job");
            }
        }
        self.parsed.commands.append(&mut pipe.commands);
        // A heredoc on one command also supplies a shell downstream of that command.
        let mut feeds_shell = false;
        for flag in pipe.interpreters.iter_mut().rev() {
            feeds_shell |= *flag;
            *flag = feeds_shell;
        }
        let exact = self.exact && !pipe.loose;
        self.heredocs
            .extend(pipe.delimiters.into_iter().map(|(index, delimiter)| {
                (
                    pipe.interpreters.get(index) == Some(&true),
                    exact,
                    delimiter,
                )
            }));
        Ok(())
    }

    fn read_heredocs(&mut self) -> Check<()> {
        for (code, exact, delimiter) in mem::take(&mut self.heredocs) {
            let start = self.pos;
            let mut end = start;
            while self.pos < self.text.len() {
                let line_start = self.pos;
                let line = self
                    .remaining()
                    .split_once('\n')
                    .map_or(self.remaining(), |(line, _)| line);
                self.pos = (self.pos + line.len() + 1).min(self.text.len());
                if line.trim_matches([' ', '\t']) == delimiter {
                    end = line_start;
                    break;
                }
                end = self.pos;
            }
            if code {
                self.nested(&self.text[start..end], exact, self.filled)?;
            }
        }
        Ok(())
    }

    fn open(&mut self, kind: u8) -> Check<()> {
        self.end_pipeline()?;
        self.groups.push((kind, self.scope));
        if kind == b'(' {
            self.scope = self.child_scope();
        }
        Ok(())
    }

    fn close(&mut self, kind: u8) -> Check<bool> {
        if self.groups.last().is_none_or(|(open, _)| *open != kind) {
            return Ok(false);
        }
        self.end_pipeline()?;
        if let Some((_, scope)) = self.groups.pop() {
            self.scope = scope;
        }
        Ok(true)
    }

    fn scan(mut self, until_paren: bool) -> Check<usize> {
        while self.pos < self.text.len() {
            if Instant::now() >= self.deadline {
                return Err(super::TIMEOUT.into());
            }
            let rest = self.remaining();
            match rest.as_bytes()[0] {
                b' ' | b'\t' => self.pos += 1,
                b'\n' => {
                    self.pos += 1;
                    self.end_pipeline()?;
                    self.read_heredocs()?;
                }
                b'#' => self.pos += rest.find('\n').unwrap_or(rest.len()),
                b';' | b'&' | b'|'
                    if rest.starts_with(";;")
                        || rest.starts_with("&&")
                        || rest.starts_with("||") =>
                {
                    self.pos += 2;
                    self.end_pipeline()?;
                }
                b';' => {
                    self.pos += 1;
                    self.end_pipeline()?;
                }
                b'|' => {
                    self.pos += if rest.starts_with("|&") { 2 } else { 1 };
                    self.end_command()?;
                }
                b'&' if !rest.starts_with("&>") => {
                    self.pos += 1;
                    self.finish_pipeline(true)?;
                }
                b'(' if rest.starts_with("((")
                    && (self.words.is_empty() || self.words == ["for"]) =>
                {
                    let end = rest[2..].find("))").map_or(rest.len(), |n| n + 4);
                    self.words.push(rest[..end].to_owned());
                    self.pos += end;
                }
                b'(' => {
                    self.pos += 1;
                    self.open(b'(')?;
                }
                b')' => {
                    self.pos += 1;
                    if !self.close(b'(')? {
                        self.end_pipeline()?;
                        if until_paren {
                            return Ok(self.pos);
                        }
                    }
                }
                _ => {
                    if let Some((op, len)) = redirect(rest) {
                        self.pos += len;
                        self.read_redirect(op)?;
                    } else {
                        let (word, quoted) = self.word()?;
                        if !quoted && self.words.is_empty() && word == "{" {
                            self.open(b'{')?;
                        } else if quoted
                            || word != "}"
                            || !self.words.is_empty()
                            || !self.close(b'{')?
                        {
                            self.words.push(word);
                        }
                    }
                }
            }
        }
        self.end_pipeline()?;
        self.read_heredocs()?;
        Ok(self.pos)
    }

    fn read_redirect(&mut self, op: &str) -> Check<()> {
        self.redirected = true;
        self.pos += self
            .remaining()
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        if matches!(op, ">&" | "<&") {
            let digits = self
                .remaining()
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            let hyphen = self.remaining()[digits..].starts_with('-');
            if digits > 0 || hyphen {
                self.pos += digits + usize::from(hyphen);
                return Ok(());
            }
        }
        let (target, _) = self.word()?;
        if op.contains('>') && commands::may_name_git_files(&target) {
            self.writes_unknown = true;
        }
        if matches!(op, "<<" | "<<-") {
            self.pipe
                .delimiters
                .push((self.pipe.interpreters.len(), target));
        }
        Ok(())
    }

    fn substitution(&mut self) -> Check<()> {
        let child = self.child_scope();
        let filled = self.filled;
        let drive_paths = self.drive_paths;
        let mut parser = Parser::new(
            self.text,
            self.pos + 2,
            self.depth + 1,
            child,
            self.exact,
            self.parsed,
            self.deadline,
        )?
        .drive_paths(drive_paths);
        parser.filled = filled;
        self.pos = parser.scan(true)?;
        Ok(())
    }

    fn arithmetic(&mut self, inner: &str) -> Check<()> {
        let mut rest = inner;
        while let Some(i) = rest.find("$(") {
            if rest[i..].starts_with("$((") {
                rest = &rest[i + 3..];
                continue;
            }
            let body = &rest[i + 2..];
            let end = closing(body, b'(', b')');
            self.nested(&body[..end], self.exact, self.filled)?;
            rest = &body[(end + 1).min(body.len())..];
        }
        Ok(())
    }

    fn expansion(&mut self, out: &mut Vec<u8>) -> Check<bool> {
        let rest = self.remaining();
        let start = self.pos;
        if let Some(inner) = rest.strip_prefix("$((") {
            let end = closing(inner, b'(', b')');
            self.arithmetic(&inner[..end])?;
            self.pos += (3
                + end
                + 1
                + usize::from(inner.get(end + 1..).is_some_and(|s| s.starts_with(')'))))
            .min(rest.len());
        } else if rest.starts_with("$(") || rest.starts_with("<(") || rest.starts_with(">(") {
            self.substitution()?;
        } else if let Some(inner) = rest.strip_prefix('`') {
            let end = inner.find('`').unwrap_or(inner.len());
            self.nested(&inner[..end], self.exact, self.filled)?;
            self.pos += (end + 2).min(rest.len());
        } else {
            return Ok(false);
        }
        out.extend_from_slice(&self.text.as_bytes()[start..self.pos]);
        Ok(true)
    }

    fn word(&mut self) -> Check<(String, bool)> {
        let mut out = Vec::new();
        let mut double = false;
        let mut quoted = false;
        while self.pos < self.text.len() {
            // Structural characters are ASCII; copy other bytes as an intact UTF-8 character.
            let rest = self.remaining();
            let b = rest.as_bytes()[0];
            if (matches!(b, b'$' | b'`') || (!double && matches!(b, b'<' | b'>')))
                && self.expansion(&mut out)?
            {
                continue;
            }
            if !double && (matches!(b, b' ' | b'\t' | b'\n') || b";&|()<>".contains(&b)) {
                break;
            }
            if b == b'"' {
                double = !double;
                quoted = true;
                self.pos += 1;
            } else if b == b'\\' {
                let following = rest[1..].chars().next();
                if double && following.is_none_or(|c| !matches!(c, '$' | '`' | '"' | '\\')) {
                    out.push(b);
                }
                self.pos += 1;
                if let Some(c) = following {
                    out.extend_from_slice(&self.text.as_bytes()[self.pos..self.pos + c.len_utf8()]);
                    self.pos += c.len_utf8();
                }
            } else if !double && (b == b'\'' || rest.starts_with("$'")) {
                let ansi = b == b'$';
                let begin = 1 + usize::from(ansi);
                let inner = &rest[begin..];
                let end = quote_end(inner.as_bytes(), b'\'', ansi);
                // The shell decodes `\x2e` and the like, which the policy does not: keeping the
                // `$'` marks the word as one the shell works out.
                if ansi && inner.as_bytes()[..end].contains(&b'\\') {
                    out.extend_from_slice(b"$'");
                }
                out.extend_from_slice(&inner.as_bytes()[..end]);
                self.pos += (begin + end + 1).min(rest.len());
                quoted = true;
            } else if !double && rest.starts_with("${") {
                let len = (closing(&rest[2..], b'{', b'}') + 3).min(rest.len());
                out.extend_from_slice(&rest.as_bytes()[..len]);
                self.pos += len;
            } else {
                let Some(first) = rest.chars().next() else {
                    break;
                };
                let len = first.len_utf8();
                out.extend_from_slice(&rest.as_bytes()[..len]);
                self.pos += len;
            }
        }
        String::from_utf8(out)
            .map(|text| (text, quoted))
            .map_err(|_| "Invalid shell text.".into())
    }
}

fn redirect(rest: &str) -> Option<(&str, usize)> {
    if rest.starts_with("<(") || rest.starts_with(">(") {
        return None;
    }
    let prefix = if rest.starts_with('&') {
        1
    } else {
        rest.bytes().take_while(u8::is_ascii_digit).count()
    };
    let suffix = &rest[prefix..];
    let op = ["<<<", "<<-", "<<", ">>", ">|", "<>", ">&", "<&", ">", "<"]
        .into_iter()
        .find(|s| suffix.starts_with(s))?;
    Some((
        if rest.starts_with('&') {
            &rest[..prefix + op.len()]
        } else {
            op
        },
        prefix + op.len(),
    ))
}

fn quote_end(bytes: &[u8], quote: u8, escaped: bool) -> usize {
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == quote {
            return i;
        }
        i += if escaped && b == b'\\' { 2 } else { 1 };
    }
    bytes.len()
}

fn closing(text: &str, opening: u8, close: u8) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\\' => i += 2,
            b'\'' | b'"' => i += 2 + quote_end(&bytes[i + 1..], b, b == b'"'),
            b if b == opening => {
                depth += 1;
                i += 1;
            }
            b if b == close => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heredoc_is_code_only_if_downstream_interprets_it() {
        let script = "cat <<'A' | cat\ngit push origin main\nA\ncat <<'B' | bash\ngit push origin topic\nB\n";
        let parsed = parse(script, Instant::now() + std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(parsed.commands.len(), 1);
        assert_eq!(parsed.commands[0].words, ["git", "push", "origin", "topic"]);
        assert_ne!(parsed.commands[0].scope, 0);
    }

    /// macOS and Windows find `git` whatever its case and with `.exe`; a path may use `\`.
    /// `CD` is no builtin, so it does not move the folder the checks look at.
    #[test]
    fn git_is_recognised_however_the_system_finds_it() {
        let script = "GIT push -f origin main; git.EXE push; 'C:\\Program Files\\Git\\cmd\\git.exe' push; /usr/bin/Git push; CD /tmp; Sudo GIT push; BASH -c 'Git push'";
        let parsed = parse(script, Instant::now() + std::time::Duration::from_secs(1)).unwrap();
        let first: Vec<_> = parsed
            .commands
            .iter()
            .map(|command| command.words[commands::command_index(&command.words)].clone())
            .collect();
        assert_eq!(
            first,
            [
                "GIT",
                "git.EXE",
                "C:\\Program Files\\Git\\cmd\\git.exe",
                "/usr/bin/Git",
                "GIT",
                "Git"
            ]
        );
    }

    #[test]
    fn excessive_shell_depth_is_rejected() {
        let script = format!(
            "{}git status{}",
            "$(".repeat(DEPTH_LIMIT + 1),
            ")".repeat(DEPTH_LIMIT + 1)
        );
        assert!(parse(&script, Instant::now() + std::time::Duration::from_secs(1)).is_err());
    }
}
