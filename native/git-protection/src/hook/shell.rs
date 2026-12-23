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
    plain_words(text).contains("push")
}

/// Whether the text says `git` and later `push`, each as a word: a program that prints it may
/// print a push. `.githooks/pre-push` and `acme/push-agent` are no words of their own.
fn git_push_words(text: &str) -> bool {
    // Each character kept, and whether a word may begin at it: something was taken out before
    // it, or it follows an escape such as `\n`.
    let mut plain: Vec<(char, bool)> = Vec::new();
    let mut begins = true;
    let mut escaped = false;
    for c in text.chars() {
        if joins(c) {
            begins = true;
            escaped = c == '\\';
            continue;
        }
        for lower in c.to_lowercase() {
            plain.push((lower, mem::take(&mut begins)));
        }
        begins = mem::take(&mut escaped) && matches!(c, 'n' | 't' | 'r');
    }
    let says = |at: usize, word: &str| {
        plain.len() >= at + word.len()
            && plain[at..].iter().zip(word.chars()).all(|(p, c)| p.0 == c)
    };
    let part = |at: usize, others: &str| {
        plain
            .get(at)
            .is_some_and(|(c, _)| c.is_alphanumeric() || others.contains(*c))
    };
    let begins = |at: usize, others: &str| at == 0 || plain[at].1 || !part(at - 1, others);
    let ends = |at: usize, others: &str| {
        plain.get(at).is_none_or(|(_, begins)| *begins) || !part(at, others)
    };
    let mut git = false;
    (0..plain.len()).any(|at| {
        if !git && says(at, "git") && begins(at, "-_.") {
            let exe = if says(at + 3, ".exe") { 4 } else { 0 };
            git = ends(at + 3 + exe, "-_./@:");
        }
        git && says(at, "push") && begins(at, "-_./") && ends(at + 4, "-_./")
    })
}

fn plain_words(text: &str) -> String {
    text.chars()
        .filter(|c| !joins(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the character only parts or joins pieces of words (`push_words`).
fn joins(c: char) -> bool {
    c.is_whitespace()
        || matches!(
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
    let normalized = normalize(text, parsed);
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

/// Drops carriage returns. One after a backslash keeps bash and zsh from joining the lines, which
/// the text without it no longer shows.
fn normalize(text: &str, parsed: &mut Parsed) -> String {
    if text.contains("\\\r\n") {
        parsed.unclear("a line that ends in a backslash and a carriage return");
    }
    text.replace('\r', "")
}

/// Where a heredoc ends, as the shell reads it.
struct HeredocEnd {
    word: String,
    /// `<<-`: tabs before the word, and nothing else, are dropped.
    tabs: bool,
    /// A delimiter with a quote or a backslash in it keeps the body's lines as written.
    quoted: bool,
}

/// A heredoc: where it ends, and what becomes of its body.
struct Heredoc {
    end: HeredocEnd,
    /// Its pipeline ended before the body was read and runs it as code; whether that was found
    /// with exact names.
    code: Option<bool>,
    /// Read before its pipeline ended: a `|` at the end of a line leaves the next stage for
    /// after the body.
    body: Option<String>,
}

/// What a stage of a pipeline is given to read: a heredoc by its number, or a `<<<` text.
enum Input {
    Heredoc(usize),
    Text(String),
}

struct Stage {
    /// It runs its input as code.
    reads: bool,
    // Where its text starts and ends.
    from: usize,
    to: usize,
}

#[derive(Default)]
struct Pipeline {
    commands: Vec<Command>,
    stages: Vec<Stage>,
    // Whether a stage feeds a shell only when names are read the way the system finds them.
    loose: bool,
    // By the number of their stage.
    inputs: Vec<(usize, Input)>,
}

/// An open `(` or `{`.
struct Group {
    kind: u8,
    scope: usize,
    start: usize,
    /// The pipeline the group is a stage of, up to the group.
    pipe: Pipeline,
    /// A command in it runs the group's input as code.
    reads: bool,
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
    // The group just closed, which is a command so far: whether it runs its input as code.
    closed: Option<bool>,
    // Where the command being read starts.
    start: usize,
    /// A redirection writes to a file the hook cannot rule out as Git's own: one in `.git`, or
    /// one named through the shell.
    writes_unknown: bool,
    heredocs: Vec<Heredoc>,
    // How many of them have their bodies read.
    heredocs_read: usize,
    groups: Vec<Group>,
    // Where the pipelines of the open loops, `if`s and `case`s start.
    loops: Vec<usize>,
    drive_paths: bool,
    // A `((` was found with no end, so a long text is not searched for one again.
    open_brackets: bool,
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
            closed: None,
            start: pos,
            writes_unknown: false,
            pipe: Pipeline::default(),
            heredocs: vec![],
            heredocs_read: 0,
            groups: vec![],
            loops: vec![],
            drive_paths: false,
            open_brackets: false,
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
        let text = normalize(text, self.parsed);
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
        if commands::printed_code(&words).any(git_push_words) {
            self.parsed
                .unclear("a command that another one prints when it runs");
        }
        // Its checkout and its folder may be others than the ones here, as after a command that
        // may have switched the branch.
        if commands::starts_elsewhere(&words) && !found.is_empty() {
            self.parsed.unread += 1;
        }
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

    /// Whether a command is being read: its words, a redirection, or a group just closed.
    fn pending(&self) -> bool {
        !self.words.is_empty() || self.redirected || self.closed.is_some()
    }

    fn end_command(&mut self) -> Check<()> {
        if !self.pending() {
            return Ok(());
        }
        let words = mem::take(&mut self.words);
        let mut reads = self.closed.take() == Some(true);
        let from = self.compound_start(&words);
        let group_alone = words.is_empty() && !self.redirected;
        if !group_alone {
            self.parsed.total += 1;
            let feeds = commands::reads_stdin(&words, commands::program);
            self.pipe.loose |= feeds != commands::reads_stdin(&words, commands::exact);
            reads |= feeds;
        }
        self.pipe.stages.push(Stage {
            reads,
            from,
            to: self.pos,
        });
        if group_alone {
            return Ok(());
        }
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
        Ok(())
    }

    /// Where the text of the command `words` starts. A loop, an `if` or a `case` prints what its
    /// commands and the stages in front of it do, so its last word answers for all of that.
    fn compound_start(&mut self, words: &[String]) -> usize {
        let mut from = self.start;
        for word in words {
            match word.as_str() {
                "for" | "select" | "case" | "while" | "until" | "if" => {
                    let first = self.pipe.stages.first();
                    self.loops
                        .push(first.map_or(self.start, |stage| stage.from));
                }
                "done" | "fi" | "esac" => from = self.loops.pop().unwrap_or(0),
                "do" | "then" | "else" | "elif" | "!" | "}" => {}
                _ => break,
            }
        }
        from
    }

    fn end_pipeline(&mut self) -> Check<()> {
        self.finish_pipeline(false)
    }

    /// Hands on the commands of the pipeline. `apart`: it has several stages or runs in the
    /// background. A `cd` there runs in a subshell in bash, and the folder stays where it was;
    /// zsh runs a pipe's last stage in the shell itself. Either way the hook cannot say where
    /// the next push runs.
    fn hand_on(&mut self, pipe: &mut Pipeline, apart: bool) {
        if apart {
            let before = pipe.commands.len();
            pipe.commands
                .retain(|command| !commands::moves_folder(&command.words));
            if pipe.commands.len() < before {
                self.parsed
                    .unclear("a folder change in a pipe or a background job");
            }
        }
        self.parsed.commands.append(&mut pipe.commands);
    }

    /// `background`: the pipeline ends with `&`, so it runs in a subshell of its own.
    fn finish_pipeline(&mut self, background: bool) -> Check<()> {
        self.end_command()?;
        let mut pipe = mem::take(&mut self.pipe);
        let apart = background || pipe.stages.len() > 1;
        self.hand_on(&mut pipe, apart);
        // What one command is given also reaches a shell downstream of that command.
        let mut feeds_shell = false;
        for stage in pipe.stages.iter_mut().rev() {
            feeds_shell |= stage.reads;
            stage.reads = feeds_shell;
        }
        if let Some(group) = self.groups.last_mut() {
            group.reads |= pipe.stages.first().is_some_and(|stage| stage.reads);
            group.pipe.loose |= pipe.loose;
        }
        if self.parsed.push_words
            && pipe.stages.windows(2).any(|stages| {
                stages[1].reads && git_push_words(&self.text[stages[0].from..stages[0].to])
            })
        {
            self.parsed
                .unclear("a shell that runs what another command prints");
        }
        let exact = self.exact && !pipe.loose;
        for (stage, input) in pipe.inputs {
            if !pipe.stages.get(stage).is_some_and(|stage| stage.reads) {
                continue;
            }
            match input {
                Input::Text(text) => self.nested(&text, exact, self.filled)?,
                Input::Heredoc(n) => {
                    if let Some(body) = self.heredocs[n].body.take() {
                        self.nested(&body, exact, self.filled)?;
                    } else {
                        self.heredocs[n].code = Some(exact);
                    }
                }
            }
        }
        Ok(())
    }

    fn read_heredocs(&mut self) -> Check<()> {
        while let Some(Heredoc { end, code, .. }) = self.heredocs.get(self.heredocs_read) {
            let code = *code;
            let mut body = String::new();
            let mut line = String::new();
            let mut ended = false;
            while self.pos < self.text.len() && !ended {
                let written = self
                    .remaining()
                    .split_once('\n')
                    .map_or(self.remaining(), |(line, _)| line);
                self.pos = (self.pos + written.len() + 1).min(self.text.len());
                // The shell joins the lines of an unquoted body before it looks for the end.
                let escapes = written.bytes().rev().take_while(|b| *b == b'\\').count();
                if !end.quoted && escapes % 2 == 1 {
                    line.push_str(&written[..written.len() - 1]);
                    continue;
                }
                line.push_str(written);
                let word = if end.tabs {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                ended = word == end.word;
                if !ended {
                    body.push_str(&line);
                    body.push('\n');
                }
                line.clear();
            }
            if !ended {
                // Bash also ends one at `EOF)` inside `$(…)`, so more may follow than was read.
                self.parsed.unclear("a heredoc without its last line");
            }
            if let Some(exact) = code {
                self.nested(&body, exact, self.filled)?;
            } else {
                self.heredocs[self.heredocs_read].body = Some(body);
            }
            self.heredocs_read += 1;
        }
        Ok(())
    }

    /// Opens a group whose bracket was just read.
    fn open(&mut self, kind: u8) -> Check<()> {
        if self.pending() || self.pipe.stages.is_empty() {
            self.end_pipeline()?;
        }
        // After a `|` the group is the next stage of the pipeline, which goes on behind it.
        let mut pipe = mem::take(&mut self.pipe);
        self.hand_on(&mut pipe, true);
        self.groups.push(Group {
            kind,
            scope: self.scope,
            start: self.pos - 1,
            pipe,
            reads: false,
        });
        if kind == b'(' {
            self.scope = self.child_scope();
        }
        Ok(())
    }

    fn close(&mut self, kind: u8) -> Check<bool> {
        if self.groups.last().is_none_or(|group| group.kind != kind) {
            return Ok(false);
        }
        self.end_pipeline()?;
        if let Some(group) = self.groups.pop() {
            self.scope = group.scope;
            self.pipe = group.pipe;
            self.start = group.start;
            self.closed = Some(group.reads);
        }
        Ok(true)
    }

    fn scan(mut self, until_paren: bool) -> Check<usize> {
        while self.pos < self.text.len() {
            if Instant::now() >= self.deadline {
                return Err(super::TIMEOUT.into());
            }
            let rest = self.remaining();
            if !self.pending() {
                self.start = self.pos;
            }
            match rest.as_bytes()[0] {
                b' ' | b'\t' => self.pos += 1,
                b'\n' => {
                    self.pos += 1;
                    // After a `|` the pipeline goes on in the next line.
                    if self.pending() {
                        self.end_pipeline()?;
                    }
                    self.read_heredocs()?;
                }
                b'\\' if rest.starts_with("\\\n") => self.pos += 2,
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
                b'(' => {
                    let inner = rest
                        .strip_prefix("((")
                        .filter(|_| self.words.is_empty() || self.words == ["for"])
                        .and_then(|inner| self.arithmetic_in(inner));
                    if let Some(inner) = inner {
                        self.arithmetic(inner)?;
                        self.words.push(rest[..inner.len() + 4].to_owned());
                        self.pos += inner.len() + 4;
                    } else {
                        self.pos += 1;
                        self.open(b'(')?;
                    }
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
        while let Some(blank) = [" ", "\t", "\\\n"]
            .iter()
            .find(|blank| self.remaining().starts_with(**blank))
        {
            self.pos += blank.len();
        }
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
        let start = self.pos;
        let (target, _) = self.word()?;
        if op.contains('>') && commands::may_name_git_files(&target) {
            self.writes_unknown = true;
        }
        let stage = self.pipe.stages.len();
        if matches!(op, "<<" | "<<-") {
            let end = HeredocEnd {
                word: target,
                tabs: op == "<<-",
                quoted: self.text[start..self.pos].contains(['\'', '"', '\\']),
            };
            let number = self.heredocs.len();
            self.pipe.inputs.push((stage, Input::Heredoc(number)));
            self.heredocs.push(Heredoc {
                end,
                code: None,
                body: None,
            });
        } else if op == "<<<" {
            self.pipe.inputs.push((stage, Input::Text(target)));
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

    /// The arithmetic after `((`, when `))` closes it: otherwise the shell reads two subshells.
    fn arithmetic_in(&mut self, inner: &'a str) -> Option<&'a str> {
        if self.open_brackets {
            return None;
        }
        let end = closing(inner, b'(', b')');
        self.open_brackets = end == inner.len();
        inner[end..].starts_with("))").then(|| &inner[..end])
    }

    fn expansion(&mut self, out: &mut Vec<u8>) -> Check<bool> {
        let rest = self.remaining();
        let start = self.pos;
        if let Some(inner) = rest
            .strip_prefix("$((")
            .and_then(|inner| self.arithmetic_in(inner))
        {
            self.arithmetic(inner)?;
            self.pos += inner.len() + 5;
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
            if rest.starts_with("\\\n") {
                self.pos += 2;
                continue;
            }
            if rest.starts_with("$\\\n") {
                // Inside double quotes bash joins these into `$(` or `${`, and zsh does not.
                self.parsed.unclear("a `$` at the end of a joined line");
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

    /// Quotes, escapes and joins do not hide the words, and parts of other words are none.
    #[test]
    fn git_and_push_are_words_of_their_own() {
        for text in [
            "gi''t pu\\sh",
            "/usr/bin/git -C x push;",
            r#"["GIT","push"]"#,
            r"printf 'x\ngit\tpush\n'",
            "echo git.exe push",
            "я=$(git push)",
            "git status; git push",
        ] {
            assert!(git_push_words(text), "{text}");
        }
        for text in [
            "push git",
            ".githooks/pre-push",
            "github.com/acme/push/x",
            "https://git.example.invalid/push",
            "git/push-agent",
            "git pushed",
            "git fetch --no-push",
            "digit push",
            "git",
            "",
        ] {
            assert!(!git_push_words(text), "{text}");
        }
    }

    /// The reader works by byte positions, so no text, cut off anywhere, may stop it.
    #[test]
    fn a_text_cut_off_anywhere_is_read() {
        for text in [
            "cat <<-'EOF' \\\n | bash\n\tж \\\n\tEOF\ngit pu\\\nsh",
            "cat <<E\\\\\"Ж\"\nя\\\n\\\\\\\nE\n$\\\n(git push)",
            "((1+(2))); ((ж); (я)) | bash <<< \"$(cat <<Ж\nж\nЖ)\"",
            "echo $((1+$(я))) $((ж); я) `ж` <(я) 2> \\\n ж || bash -c \"${ж}\\\nя\"",
        ] {
            for end in (0..=text.len()).filter(|end| text.is_char_boundary(*end)) {
                for start in (0..end).filter(|start| text.is_char_boundary(*start)) {
                    let part = &text[start..end];
                    let deadline = Instant::now() + std::time::Duration::from_secs(5);
                    assert!(parse(part, deadline).is_ok(), "{part:?}");
                }
            }
        }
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
