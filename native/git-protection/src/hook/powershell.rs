//! Reads PowerShell input the way Windows PowerShell 5.1 parses it, as far as the hook needs:
//! every command anywhere in the input, and the words a program started from it receives.
//! What it cannot follow for certain makes the reading unclear, and an unclear input that
//! mentions a push is refused (ADR-0033). How PowerShell reads each kind of input was measured
//! on Windows 10.0.22621 with PowerShell 5.1.22621.4249; `tests/fixtures/powershell-reading.json`
//! holds its answers, and the tests hold this reader to them.

use super::commands::{self, git_subcommand};
use super::shell::{self, Command, DEPTH_LIMIT, Parsed, TOO_DEEP};
use std::mem;
use std::time::Instant;

type Check<T> = Result<T, String>;

/// How deep brackets, blocks and strings may nest inside one input.
const NESTING_LIMIT: usize = 64;

/// The word the policy sees for a value known only when the command runs: it has the `$` by
/// which the policy tells an expansion, and no ref is named so.
pub(super) const DYNAMIC: &str = "$(…)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Element {
    /// A constant: a bare word, or a quoted string with nothing to expand.
    Text(String),
    /// `-name`, or `-name:value` when `argument` is set; `text` is all of it as written.
    Parameter { text: String, argument: bool },
    /// A value known only when the command runs; `block` for a script block `{…}`.
    Dynamic { source: String, block: bool },
    /// `--%` and the rest of the line, which PowerShell hands on without reading it.
    StopParsing(String),
}

/// How a command is invoked, named as PowerShell's parser names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operator {
    Unknown,
    Ampersand,
    Dot,
}

#[derive(Debug)]
pub(super) struct Found {
    /// Where the command starts in the input; PowerShell lists commands in this order.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the tests compare the order with PowerShell's")
    )]
    pub(super) start: usize,
    pub(super) operator: Operator,
    pub(super) elements: Vec<Element>,
    /// Whether the command is a statement of the input itself, not inside a block, a bracket,
    /// a string or a condition. Only such a `cd` moves the folder in an order the hook follows.
    pub(super) top: bool,
    /// Whether the command stands in a script block handed to another command, which decides
    /// what the block gets and where it runs: `ForEach-Object` gives it `$_`, `Invoke-Command`
    /// may run it on another machine, `Start-Job` in another process and folder. Its words are
    /// not all it runs (`shell::Command::filled`).
    pub(super) handed: bool,
    /// Whether a pipe gives the command its input.
    pub(super) fed: bool,
}

/// What one reading found. The commands are in the order they run: a command inside another
/// command's argument comes before it.
pub(super) struct Reading {
    pub(super) found: Vec<Found>,
    pub(super) unclear: Option<&'static str>,
    /// Whether the input holds a block that may run later or more than once: a function, a
    /// loop, a `trap`, or a script block handed to a command. Its commands are listed where they
    /// stand, not where they run.
    pub(super) deferred: bool,
    /// For each redirection that may write a file of Git's own, how many commands were found
    /// before it: it runs after them. In the order they were found.
    pub(super) writes: Vec<usize>,
    /// Whether PowerShell cannot parse the input and so runs nothing of it: a `<`, a bracket
    /// closed but never opened, or a pipe into a bracket or a value. POSIX text reads so.
    pub(super) refused: bool,
}

pub(super) fn read(text: &str, deadline: Instant) -> Check<Reading> {
    let mut reader = Reader {
        chars: text.chars().collect(),
        pos: 0,
        found: Vec::new(),
        unclear: None,
        deadline,
        nesting: 0,
        verbatim: false,
        deferred: false,
        invoked: false,
        writes: Vec::new(),
        fed: false,
        refused: false,
    };
    reader.statements(None, true)?;
    Ok(Reading {
        found: reader.found,
        unclear: reader.unclear,
        deferred: reader.deferred,
        writes: reader.writes,
        refused: reader.refused,
    })
}

fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\r')
}

/// PowerShell takes any Unicode space for a blank, the no-break space and `U+0085` included.
fn is_blank(c: char) -> bool {
    !is_newline(c) && c.is_whitespace()
}

fn is_dash(c: char) -> bool {
    matches!(c, '-' | '\u{2013}' | '\u{2014}' | '\u{2015}')
}

pub(super) fn is_single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}')
}

pub(super) fn is_double_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}')
}

/// A character that ends a bare word in a command.
fn ends_word(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '{' | '}' | ',')
}

fn starts_variable(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '?' | '^' | '$' | '{' | '(' | ':')
}

/// Whether a statement starting with this dash word is an expression: a negative number or
/// value, `--$x`, or one of the unary operators. Any other `-word` names a command.
fn unary(word: &str) -> bool {
    let rest: String = word.chars().skip(1).collect();
    rest.starts_with(|c: char| c.is_ascii_digit() || is_dash(c) || matches!(c, '$' | '(' | '.'))
        || ["not", "bnot", "split", "join"]
            .iter()
            .any(|op| rest.to_lowercase().split('(').next() == Some(op))
}

/// A number literal of PowerShell 5.1, which a program receives as the number it is:
/// `0x10` arrives as `16` and `1kb` as `1024`.
fn is_number(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut body = ["kb", "mb", "gb", "tb", "pb"]
        .iter()
        .find_map(|suffix| lower.strip_suffix(suffix))
        .unwrap_or(&lower);
    if let Some(hex) = body.strip_prefix("0x") {
        let hex = hex.strip_suffix('l').unwrap_or(hex);
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    body = body
        .strip_suffix('l')
        .or_else(|| body.strip_suffix('d'))
        .unwrap_or(body);
    let (mantissa, exponent) = match body.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((whole, fraction)) => {
            (digits(whole) && (fraction.is_empty() || digits(fraction)))
                || (whole.is_empty() && digits(fraction))
        }
        None => digits(mantissa),
    };
    mantissa_ok && exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

pub(super) const BLOCK_KEYWORDS: [&str; 29] = [
    "if",
    "elseif",
    "else",
    "while",
    "do",
    "until",
    "for",
    "foreach",
    "switch",
    "try",
    "catch",
    "finally",
    "trap",
    "function",
    "filter",
    "workflow",
    "configuration",
    "param",
    "begin",
    "process",
    "end",
    "dynamicparam",
    "data",
    "class",
    "using",
    "break",
    "continue",
    "parallel",
    "sequence",
];

// Each flag records a separate fact about the text being read.
#[allow(clippy::struct_excessive_bools)]
struct Reader {
    chars: Vec<char>,
    pos: usize,
    found: Vec<Found>,
    unclear: Option<&'static str>,
    deadline: Instant,
    nesting: usize,
    /// Reading the bare name of a command, in which nothing expands: `a$x` and `a$(b)` name the
    /// programs so called (measured on Windows 10.0.22621).
    verbatim: bool,
    deferred: bool,
    /// Reading the block that `&` or `.` runs where it stands, not one handed to a command.
    invoked: bool,
    /// `Reading::writes`.
    writes: Vec<usize>,
    /// `Found::fed` of the pipeline element about to be read.
    fed: bool,
    /// `Reading::refused`.
    refused: bool,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn at(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.peek_at(i).is_some_and(|d| d.eq_ignore_ascii_case(&c)))
    }

    fn source(&self, start: usize) -> String {
        self.chars[start..self.pos].iter().collect()
    }

    fn unclear(&mut self, reason: &'static str) {
        self.unclear.get_or_insert(reason);
    }

    fn enter(&mut self) -> Check<()> {
        if Instant::now() >= self.deadline {
            return Err(super::TIMEOUT.into());
        }
        self.nesting += 1;
        if self.nesting > NESTING_LIMIT {
            return Err(TOO_DEEP.into());
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.nesting -= 1;
    }

    /// Blanks, and a backtick before a line end or a blank, which PowerShell skips as well.
    fn skip_blanks(&mut self) {
        while let Some(c) = self.peek() {
            if is_blank(c) {
                self.pos += 1;
            } else if c == '`' && self.peek_at(1).is_some_and(char::is_whitespace) {
                self.pos += if self.peek_at(1) == Some('\r') && self.peek_at(2) == Some('\n') {
                    3
                } else {
                    2
                };
            } else {
                break;
            }
        }
    }

    fn skip_blanks_and_lines(&mut self) {
        loop {
            self.skip_blanks();
            match self.peek() {
                Some(c) if is_newline(c) => self.pos += 1,
                Some('#' | '<') if self.comment() => {}
                _ => return,
            }
        }
    }

    /// Skips a comment that starts here and says whether there was one.
    fn comment(&mut self) -> bool {
        if self.peek() == Some('#') {
            while self.peek().is_some_and(|c| !is_newline(c)) {
                self.pos += 1;
            }
            true
        } else if self.at("<#") {
            self.pos += 2;
            while self.pos < self.chars.len() && !self.at("#>") {
                self.pos += 1;
            }
            if self.pos >= self.chars.len() {
                self.unclear("a comment that does not end");
            } else {
                self.pos += 2;
            }
            true
        } else {
            false
        }
    }

    /// PowerShell 7 reads `` `e `` as the escape character and `` `u{…} `` as a code point;
    /// 5.1 reads the letter. Read as 5.1 does, and unclear.
    fn version_escape(&mut self, escaped: char) {
        if matches!(escaped, 'e' | 'u') {
            self.unclear("an escape PowerShell 7 reads differently");
        }
    }

    fn expect(&mut self, close: char) {
        if self.peek() == Some(close) {
            self.pos += 1;
        } else {
            self.unclear("a bracket that does not close");
        }
    }

    /// Statements up to `close`, which is left for the caller.
    fn statements(&mut self, close: Option<char>, top: bool) -> Check<()> {
        self.enter()?;
        loop {
            if Instant::now() >= self.deadline {
                return Err(super::TIMEOUT.into());
            }
            self.skip_blanks();
            match self.peek() {
                None => {
                    if close.is_some() {
                        self.unclear("a bracket that does not close");
                    }
                    break;
                }
                Some(c) if Some(c) == close => break,
                Some(c) if c == ';' || is_newline(c) => self.pos += 1,
                Some(')' | '}' | ']') => {
                    self.unclear("a bracket that was never opened");
                    self.refused = true;
                    self.pos += 1;
                }
                Some('#' | '<') if self.comment() => {}
                Some(_) => {
                    let before = self.pos;
                    self.statement(close, top)?;
                    self.step_past(before);
                }
            }
        }
        self.leave();
        Ok(())
    }

    /// A reading that stays in place would loop until the client gives up on the hook, and a
    /// hook that runs out of time lets the command through; such a character is unclear instead.
    fn step_past(&mut self, before: usize) {
        if self.pos == before {
            self.unclear("a character the hook cannot read");
            self.pos += 1;
        }
    }

    /// A keyword at the start of a statement: a word PowerShell reserves, not followed by more
    /// of a command name (`foreach-object` is a command, and so is `trap[Exception]`).
    fn keyword(&self) -> Option<String> {
        let mut end = self.pos;
        while self.chars.get(end).is_some_and(char::is_ascii_alphabetic) {
            end += 1;
        }
        if end == self.pos || self.chars.get(end).is_some_and(|&c| !ends_word(c)) {
            return None;
        }
        let word: String = self.chars[self.pos..end]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        (matches!(word.as_str(), "return" | "throw" | "exit" | "enum")
            || BLOCK_KEYWORDS.contains(&word.as_str()))
        .then_some(word)
    }

    fn statement(&mut self, close: Option<char>, top: bool) -> Check<()> {
        let Some(word) = self.keyword() else {
            return self.pipeline(close, top);
        };
        self.pos += word.chars().count();
        match word.as_str() {
            "return" | "throw" | "exit" => self.pipeline(close, top),
            // The parameters of a block; its statements follow.
            "param" => {
                self.skip_blanks();
                if self.peek() == Some('(') {
                    self.pos += 1;
                    self.nested(')')?;
                }
                Ok(())
            }
            // Constants only.
            "enum" => {
                while self.peek().is_some_and(|c| c != '{') {
                    self.pos += 1;
                }
                self.skip_balanced('{', '}');
                Ok(())
            }
            _ => {
                self.deferred |= matches!(
                    word.as_str(),
                    "for"
                        | "foreach"
                        | "while"
                        | "do"
                        | "until"
                        | "function"
                        | "filter"
                        | "workflow"
                        | "trap"
                );
                self.keyword_tail(close)
            }
        }
    }

    /// What follows a keyword: conditions, names and types, until a block `{…}` ends the
    /// statement. The next statement may follow on the same line, as after `trap { … }`.
    fn keyword_tail(&mut self, close: Option<char>) -> Check<()> {
        loop {
            self.skip_blanks();
            match self.peek() {
                None | Some(')' | '}') => return Ok(()),
                Some(c) if c == ';' || is_newline(c) || Some(c) == close => return Ok(()),
                Some('{') => {
                    self.pos += 1;
                    self.statements(Some('}'), false)?;
                    self.expect('}');
                    return Ok(());
                }
                Some('#' | '<') if self.comment() => {}
                Some(_) => {
                    let before = self.pos;
                    if self.expression_token()? {
                        return self.pipeline(close, false);
                    }
                    self.step_past(before);
                }
            }
        }
    }

    fn skip_balanced(&mut self, open: char, close: char) {
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == open {
                depth += 1;
            } else if c == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return;
                }
            }
        }
        self.unclear("a bracket that does not close");
    }

    fn pipeline(&mut self, close: Option<char>, top: bool) -> Check<()> {
        let mut fed = false;
        loop {
            self.skip_blanks();
            self.fed = fed;
            self.pipeline_element(close, top)?;
            self.skip_blanks();
            if self.at("&&") || self.at("||") {
                // PowerShell 7 runs the next pipeline; 5.1 runs nothing of such an input.
                self.pos += 2;
                fed = false;
                self.skip_blanks_and_lines();
            } else if self.peek() == Some('|') {
                self.pos += 1;
                fed = true;
                self.skip_blanks_and_lines();
            } else {
                if self.peek() == Some('&') {
                    // A background job in PowerShell 7.
                    self.pos += 1;
                }
                return Ok(());
            }
        }
    }

    fn pipeline_element(&mut self, close: Option<char>, top: bool) -> Check<()> {
        let Some(c) = self.peek() else {
            return Ok(());
        };
        let next = self.peek_at(1);
        if c == '&' && next != Some('&') {
            self.pos += 1;
            return self.command(close, top, Operator::Ampersand);
        }
        if c == '.'
            && next.is_some_and(|n| {
                n.is_whitespace() || is_single_quote(n) || is_double_quote(n) || "$({".contains(n)
            })
        {
            self.pos += 1;
            return self.command(close, top, Operator::Dot);
        }
        let word = self.word_ahead();
        let expression = matches!(c, '$' | '@' | '(' | '[' | '{' | '!' | '+' | ',')
            || (is_dash(c) && unary(&word))
            || is_single_quote(c)
            || is_double_quote(c)
            || (c == '.' && next.is_some_and(|n| n.is_ascii_digit()))
            || (c.is_ascii_digit()
                && (is_number(&word) || word.split_once("..").is_some_and(|(n, _)| is_number(n))));
        if expression {
            self.refused |= mem::take(&mut self.fed);
            self.expression(close, top)
        } else {
            self.command(close, top, Operator::Unknown)
        }
    }

    fn word_ahead(&self) -> String {
        self.chars[self.pos..]
            .iter()
            .take_while(|&&c| !ends_word(c))
            .collect()
    }

    /// An expression statement. An assignment runs the statement after `=`, and `in` of a
    /// `foreach` condition the pipeline after it.
    fn expression(&mut self, close: Option<char>, top: bool) -> Check<()> {
        loop {
            self.skip_blanks();
            let Some(c) = self.peek() else {
                return Ok(());
            };
            if c == ';' || is_newline(c) || c == '|' || c == '&' || Some(c) == close {
                return Ok(());
            }
            if matches!(c, ')' | '}' | ']') {
                return Ok(());
            }
            if (c == '#' || c == '<') && self.comment() {
                continue;
            }
            self.refused |= c == '<';
            let assignment = (c == '=' && self.peek_at(1) != Some('='))
                || (matches!(c, '+' | '*' | '/' | '%') && self.peek_at(1) == Some('='))
                || (is_dash(c) && self.peek_at(1) == Some('='))
                || self.at("??=");
            if assignment {
                while self.peek() != Some('=') {
                    self.pos += 1;
                }
                self.pos += 1;
                return self.pipeline(close, top);
            }
            let before = self.pos;
            if self.expression_token()? {
                return self.pipeline(close, top);
            }
            self.step_past(before);
        }
    }

    /// One token of an expression; says whether it was `in`, after which a pipeline follows.
    fn expression_token(&mut self) -> Check<bool> {
        let Some(c) = self.peek() else {
            return Ok(false);
        };
        let next = self.peek_at(1);
        if is_single_quote(c) {
            self.single_quoted();
        } else if is_double_quote(c) {
            self.expandable(None)?;
        } else if c == '@' && next.is_some_and(|n| is_single_quote(n) || is_double_quote(n)) {
            self.here_string()?;
        } else if c == '@' && next == Some('(') {
            self.pos += 2;
            self.nested(')')?;
        } else if c == '@' && next == Some('{') {
            self.pos += 2;
            self.hashtable()?;
        } else if c == '$' {
            // A `$` before nothing a variable starts with is the character itself.
            if !self.variable(false)? {
                self.pos += 1;
            }
        } else if c == '(' {
            self.pos += 1;
            self.nested(')')?;
        } else if c == '{' {
            self.pos += 1;
            self.nested('}')?;
        } else if c == '[' {
            self.skip_balanced('[', ']');
            self.member_access()?;
        } else if c == '.' || (c == ':' && next == Some(':')) {
            self.member_access()?;
            if self.peek() == Some(c) {
                self.pos += 1;
            }
        } else if c.is_alphanumeric() || c == '_' || is_dash(c) {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || is_dash(c))
            {
                self.pos += 1;
            }
            let word = self.source(start);
            if word.eq_ignore_ascii_case("in") {
                return Ok(true);
            }
            self.member_access()?;
        } else if c == '`' {
            self.pos += 2.min(self.chars.len() - self.pos);
        } else if c == '>' {
            // PowerShell has no `>` to compare with: `'x' > .git/HEAD` writes the file.
            self.redirection()?;
        } else {
            self.pos += 1;
        }
        Ok(false)
    }

    /// `.name`, `::name` and `[index]` after a value. A method call runs code the hook does not
    /// read, `[scriptblock]::Create(…).Invoke()` among it.
    fn member_access(&mut self) -> Check<()> {
        loop {
            let dot = self.peek() == Some('.')
                && self
                    .peek_at(1)
                    .is_some_and(|n| n.is_alphabetic() || n == '_' || is_single_quote(n));
            let colons = self.at("::");
            if dot || colons {
                self.pos += if colons { 2 } else { 1 };
                if self.peek().is_some_and(is_single_quote) {
                    self.single_quoted();
                } else {
                    while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        self.pos += 1;
                    }
                }
                if self.peek() == Some('(') {
                    self.unclear("a method call");
                    self.pos += 1;
                    self.nested(')')?;
                }
            } else if self.peek() == Some('[') {
                self.pos += 1;
                self.index()?;
            } else {
                return Ok(());
            }
        }
    }

    /// The inside of `[…]` after a value, an expression, and its closing bracket.
    fn index(&mut self) -> Check<()> {
        self.enter()?;
        loop {
            self.expression(Some(']'), false)?;
            match self.peek() {
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                None => {
                    self.unclear("a bracket that does not close");
                    break;
                }
                Some(_) => self.pos += 1,
            }
        }
        self.leave();
        Ok(())
    }

    /// Statements inside a bracket that opened just before, and its closing bracket.
    fn nested(&mut self, close: char) -> Check<()> {
        self.statements(Some(close), false)?;
        self.expect(close);
        Ok(())
    }

    /// The entries of `@{…}` after the opening: a key, `=`, and a statement.
    fn hashtable(&mut self) -> Check<()> {
        self.enter()?;
        loop {
            self.skip_blanks();
            match self.peek() {
                None => {
                    self.unclear("a bracket that does not close");
                    break;
                }
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                Some(c) if c == ';' || is_newline(c) => self.pos += 1,
                Some('#' | '<') if self.comment() => {}
                Some('=') => {
                    self.pos += 1;
                    self.pipeline(Some('}'), false)?;
                }
                Some(')' | ']') => {
                    self.unclear("a bracket that was never opened");
                    self.refused = true;
                    self.pos += 1;
                }
                Some(_) => {
                    let before = self.pos;
                    self.expression_token()?;
                    self.step_past(before);
                }
            }
        }
        self.leave();
        Ok(())
    }

    /// A variable or subexpression at `$`. In a string only `$name`, `${…}` and `$(…)` count;
    /// elsewhere `.name`, `::name` and `[…]` after it belong to it too. Returns whether there
    /// was one: a `$` before anything else is just the character.
    fn variable(&mut self, in_string: bool) -> Check<bool> {
        let Some(next) = self.peek_at(1) else {
            return Ok(false);
        };
        if !starts_variable(next) {
            return Ok(false);
        }
        self.pos += 1;
        match next {
            '(' => {
                self.pos += 1;
                self.nested(')')?;
                return Ok(true);
            }
            '{' => {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == '`' {
                        self.pos += 1;
                    } else if c == '}' {
                        break;
                    }
                }
            }
            '$' | '^' | '?' => self.pos += 1,
            _ => {
                while self
                    .peek()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '?')
                    || (self.peek() == Some(':')
                        && self.peek_at(1) != Some(':')
                        && self
                            .peek_at(1)
                            .is_some_and(|n| n.is_alphanumeric() || n == '_'))
                {
                    self.pos += 1;
                }
            }
        }
        if !in_string {
            self.member_access()?;
        }
        Ok(true)
    }

    /// A single-quoted string: nothing in it is expanded, and a quote is doubled.
    fn single_quoted(&mut self) -> String {
        self.pos += 1;
        let mut value = String::new();
        while let Some(c) = self.peek() {
            if is_single_quote(c) {
                if self.peek_at(1).is_some_and(is_single_quote) {
                    value.push(c);
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                return value;
            }
            value.push(c);
            self.pos += 1;
        }
        self.unclear("a string that does not end");
        value
    }

    /// A double-quoted part of a bare command name: its quotes go, and nothing in it expands.
    fn verbatim_quoted(&mut self) -> String {
        self.pos += 1;
        let mut value = String::new();
        while let Some(c) = self.peek() {
            if is_double_quote(c) {
                if self.peek_at(1).is_some_and(is_double_quote) {
                    value.push(c);
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                return value;
            }
            if c == '`'
                && let Some(escaped) = self.peek_at(1)
            {
                value.push(escape(escaped));
                self.pos += 2;
                continue;
            }
            value.push(c);
            self.pos += 1;
        }
        self.unclear("a string that does not end");
        value
    }

    /// A double-quoted string from its opening quote, or the body of a here-string up to
    /// `end`. Returns its text and whether something in it is expanded when it runs.
    fn expandable(&mut self, end: Option<usize>) -> Check<(String, bool)> {
        self.enter()?;
        if end.is_none() {
            self.pos += 1;
        }
        let mut value = String::new();
        let mut dynamic = false;
        loop {
            if end.is_some_and(|e| self.pos >= e) {
                break;
            }
            let Some(c) = self.peek() else {
                self.unclear("a string that does not end");
                break;
            };
            if end.is_none() && is_double_quote(c) {
                if self.peek_at(1).is_some_and(is_double_quote) {
                    value.push(c);
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                break;
            }
            if c == '`' {
                let Some(escaped) = self.peek_at(1) else {
                    self.pos += 1;
                    continue;
                };
                self.version_escape(escaped);
                value.push(escape(escaped));
                self.pos += 2;
                continue;
            }
            if c == '$' && self.variable(true)? {
                dynamic = true;
                continue;
            }
            value.push(c);
            self.pos += 1;
        }
        self.leave();
        Ok((value, dynamic))
    }

    /// `@'…'@` or `@"…"@`: the header line ends after the quote, and the string ends at a line
    /// that starts with the quote and `@`.
    fn here_string(&mut self) -> Check<Element> {
        let start = self.pos;
        let double = self.peek_at(1).is_some_and(is_double_quote);
        self.pos += 2;
        while self.peek().is_some_and(is_blank) {
            self.pos += 1;
        }
        match self.peek() {
            Some('\r') if self.peek_at(1) == Some('\n') => self.pos += 2,
            Some('\n' | '\r') => self.pos += 1,
            _ => {
                self.unclear("a here-string with text after its opening");
                while self.peek().is_some_and(|c| !is_newline(c)) {
                    self.pos += 1;
                }
                return Ok(Element::Dynamic {
                    source: self.source(start),
                    block: false,
                });
            }
        }
        let body = self.pos;
        let mut end = None;
        let mut i = body;
        while i < self.chars.len() {
            let line_start = i == body || is_newline(self.chars[i - 1]);
            let closes = if double {
                is_double_quote(self.chars[i])
            } else {
                is_single_quote(self.chars[i])
            };
            if line_start && i > body && closes && self.chars.get(i + 1) == Some(&'@') {
                end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(close) = end else {
            self.unclear("a here-string that does not end");
            self.pos = self.chars.len();
            return Ok(Element::Dynamic {
                source: self.source(start),
                block: false,
            });
        };
        let mut content_end = close - 1;
        if content_end > body && self.chars[content_end - 1] == '\r' {
            content_end -= 1;
        }
        let element = if double {
            self.pos = body;
            let (value, dynamic) = self.expandable(Some(content_end))?;
            if dynamic {
                None
            } else {
                Some(Element::Text(value))
            }
        } else {
            Some(Element::Text(
                self.chars[body..content_end].iter().collect(),
            ))
        };
        self.pos = close + 2;
        Ok(element.unwrap_or_else(|| Element::Dynamic {
            source: self.source(start),
            block: false,
        }))
    }

    fn command(&mut self, close: Option<char>, top: bool, operator: Operator) -> Check<()> {
        let start = self.pos;
        // The commands inside its arguments are fed by pipes of their own.
        let fed = mem::take(&mut self.fed);
        let mut elements = Vec::new();
        // After `--` a dash starts no parameter.
        let mut positional = false;
        loop {
            self.skip_blanks();
            match self.peek() {
                None => break,
                Some(c)
                    if c == ';'
                        || is_newline(c)
                        || matches!(c, '|' | '&' | ')' | '}')
                        || Some(c) == close =>
                {
                    break;
                }
                Some('#' | '<') if self.comment() => {}
                Some(_) => {
                    let before = self.pos;
                    self.verbatim = elements.is_empty() && operator == Operator::Unknown;
                    self.invoked = elements.is_empty() && operator != Operator::Unknown;
                    // The name of the command is never a parameter: `-exec x` runs `-exec`.
                    let element = self.element(positional || elements.is_empty());
                    self.verbatim = false;
                    self.invoked = false;
                    if let Some(element) = element? {
                        positional |=
                            matches!(&element, Element::Parameter { text, .. } if text == "--");
                        elements.push(element);
                    }
                    self.step_past(before);
                }
            }
        }
        if !elements.is_empty() || operator != Operator::Unknown {
            self.found.push(Found {
                start,
                operator,
                elements,
                top,
                handed: false,
                fed,
            });
        }
        Ok(())
    }

    /// One argument of a command, a list `a,b` included; `None` for a redirection.
    fn element(&mut self, positional: bool) -> Check<Option<Element>> {
        let start = self.pos;
        let c = self.peek().unwrap_or(' ');
        let next = self.peek_at(1);
        if c == '>'
            || c == '<'
            || (c == '*' && next == Some('>'))
            || (c.is_ascii_digit() && next == Some('>'))
        {
            self.redirection()?;
            return Ok(None);
        }
        if self.at("--%") && self.peek_at(3).is_none_or(char::is_whitespace) {
            while self.peek().is_some_and(|c| !is_newline(c)) {
                self.pos += 1;
            }
            return Ok(Some(Element::StopParsing(self.source(start))));
        }
        let first = self.single_element(positional)?;
        let after = self.pos;
        self.skip_blanks();
        if self.peek() != Some(',') {
            self.pos = after;
            return Ok(Some(first));
        }
        while self.peek() == Some(',') {
            self.pos += 1;
            self.skip_blanks();
            match self.peek() {
                Some(c) if !ends_word(c) || matches!(c, '(' | '{') => {
                    self.single_element(false)?;
                }
                _ => {
                    self.unclear("a list that does not end");
                    break;
                }
            }
            let after = self.pos;
            self.skip_blanks();
            if self.peek() != Some(',') {
                self.pos = after;
            }
        }
        Ok(Some(Element::Dynamic {
            source: self.source(start),
            block: false,
        }))
    }

    fn single_element(&mut self, positional: bool) -> Check<Element> {
        let start = self.pos;
        let c = self.peek().unwrap_or(' ');
        let next = self.peek_at(1);
        let dynamic = |reader: &Self, block| Element::Dynamic {
            source: reader.source(start),
            block,
        };
        if is_single_quote(c) {
            return Ok(Element::Text(self.single_quoted()));
        }
        if is_double_quote(c) {
            let (value, expanded) = self.expandable(None)?;
            return Ok(if expanded {
                dynamic(self, false)
            } else {
                Element::Text(value)
            });
        }
        if c == '@' && next.is_some_and(|n| is_single_quote(n) || is_double_quote(n)) {
            return self.here_string();
        }
        if c == '@' && matches!(next, Some('(' | '{')) {
            self.pos += 2;
            if next == Some('(') {
                self.nested(')')?;
            } else {
                self.hashtable()?;
            }
            return Ok(dynamic(self, false));
        }
        if c == '@' && next.is_some_and(|n| n.is_alphanumeric() || n == '_') {
            self.pos += 1;
            while self
                .peek()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':')
            {
                self.pos += 1;
            }
            return Ok(dynamic(self, false));
        }
        if c == '$' && next != Some('(') && self.variable(false)? {
            // `$a$b` and `$a-b` go on as one word; `$a(1)` is two.
            if self.peek().is_some_and(|c| !ends_word(c)) {
                self.bareword()?;
            }
            return Ok(dynamic(self, false));
        }
        if c == '$' && next == Some('(') {
            self.variable(false)?;
            return Ok(dynamic(self, false));
        }
        if c == '(' {
            self.pos += 1;
            self.nested(')')?;
            return Ok(dynamic(self, false));
        }
        if c == '{' {
            // The command it is handed to decides when and how often it runs.
            self.deferred = true;
            let handed = !self.invoked;
            let first = self.found.len();
            self.pos += 1;
            self.nested('}')?;
            if handed {
                for found in &mut self.found[first..] {
                    found.handed = true;
                }
            }
            return Ok(dynamic(self, true));
        }
        if c == ']' {
            self.pos += 1;
            return Ok(Element::Text("]".into()));
        }
        if !positional
            && is_dash(c)
            && next.is_some_and(|n| n.is_alphabetic() || matches!(n, '_' | '?'))
        {
            return self.parameter();
        }
        if !positional && c == '-' && next == Some('-') && self.peek_at(2).is_none_or(ends_word) {
            self.pos += 2;
            return Ok(Element::Parameter {
                text: "--".into(),
                argument: false,
            });
        }
        self.bareword()
    }

    /// `-name` or `-name:value`. The name ends at `:`, `.` or `[`; a quote in it makes the
    /// whole a bare word, as `-a'b'` is the word `-ab`.
    fn parameter(&mut self) -> Check<Element> {
        let start = self.pos;
        self.pos += 1;
        while let Some(c) = self.peek() {
            if ends_word(c) || matches!(c, ':' | '.' | '[') {
                break;
            }
            if is_single_quote(c) || is_double_quote(c) {
                self.pos = start;
                return self.bareword();
            }
            self.pos += 1;
        }
        if self.peek() != Some(':') {
            return Ok(Element::Parameter {
                text: self.source(start),
                argument: false,
            });
        }
        self.pos += 1;
        self.skip_blanks();
        if self
            .peek()
            .is_some_and(|c| !ends_word(c) || matches!(c, '(' | '{'))
        {
            self.single_element(false)?;
        }
        Ok(Element::Parameter {
            text: self.source(start),
            argument: true,
        })
    }

    /// A bare word: it ends at a blank or at `; | & ( ) { } ,`. Quotes inside it join their
    /// text to it, a backtick escapes, and `$` expands only before a variable or `(`.
    fn bareword(&mut self) -> Check<Element> {
        let start = self.pos;
        let mut value = String::new();
        let mut dynamic = false;
        let mut plain = true;
        while let Some(c) = self.peek() {
            if ends_word(c) {
                break;
            }
            if c == '`' {
                // Inside a word a backtick escapes even a line end: ``a`<CR><LF>b`` is the
                // word `a<CR>` and then the command `b` (measured on Windows 10.0.22621).
                match self.peek_at(1) {
                    None => {
                        self.unclear("a backtick at the end");
                        value.push(c);
                        self.pos += 1;
                    }
                    Some(n) => {
                        self.version_escape(n);
                        value.push(escape(n));
                        self.pos += 2;
                        plain = false;
                    }
                }
            } else if is_single_quote(c) {
                value.push_str(&self.single_quoted());
                plain = false;
            } else if self.verbatim && is_double_quote(c) {
                value.push_str(&self.verbatim_quoted());
                plain = false;
            } else if self.verbatim && c == '$' {
                let start = self.pos;
                self.pos += 1;
                match self.peek() {
                    Some('(') => self.skip_balanced('(', ')'),
                    Some('{') => self.skip_balanced('{', '}'),
                    _ => {}
                }
                value.push_str(&self.source(start));
            } else if is_double_quote(c) {
                let (text, expanded) = self.expandable(None)?;
                value.push_str(&text);
                dynamic |= expanded;
                plain = false;
            } else if c == '$' && self.variable(true)? {
                dynamic = true;
            } else {
                value.push(c);
                self.pos += 1;
            }
        }
        if dynamic || (plain && is_number(&value)) {
            Ok(Element::Dynamic {
                source: self.source(start),
                block: false,
            })
        } else {
            Ok(Element::Text(value))
        }
    }

    /// `>`, `>>`, `2>`, `*>`, `2>&1` and the like, with the file they name. PowerShell has no
    /// `<`: an input with one does not run, and it reads as unclear.
    fn redirection(&mut self) -> Check<()> {
        if self.peek() == Some('<') {
            self.unclear("an input redirection");
            self.refused = true;
            self.pos += 1;
        } else {
            if self.peek() != Some('>') {
                self.pos += 1;
            }
            self.pos += 1;
            if self.peek() == Some('>') {
                self.pos += 1;
            }
            if self.peek() == Some('&') {
                self.pos += 1;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
                return Ok(());
            }
        }
        self.skip_blanks();
        if self
            .peek()
            .is_some_and(|c| !ends_word(c) || matches!(c, '(' | '{'))
        {
            let target = self.single_element(false)?;
            let git_files = match &target {
                Element::Text(path)
                | Element::Parameter {
                    text: path,
                    argument: _,
                } => commands::may_name_git_files(path),
                // `> $null` throws the output away.
                Element::Dynamic { source, .. } => !source.eq_ignore_ascii_case("$null"),
                Element::StopParsing(_) => true,
            };
            if git_files {
                self.writes.push(self.found.len());
            }
        }
        Ok(())
    }
}

/// The character a backtick makes of the next one in PowerShell 5.1.
fn escape(c: char) -> char {
    match c {
        '0' => '\0',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        other => other,
    }
}

/// The word a program receives for one element, as Windows PowerShell 5.1 passes it, or
/// `DYNAMIC` where the value is known only when it runs or arrives changed: 5.1 drops an empty
/// argument, splits `-name:value`, and loses a double quote inside an argument and the quote
/// after a final `\` in one with a blank, joining it with the next (measured on Windows
/// 10.0.22621).
fn word(element: &Element) -> String {
    match element {
        Element::Text(value)
            if !(value.is_empty()
                || value.contains('"')
                || (value.ends_with('\\') && value.contains(char::is_whitespace))) =>
        {
            value.clone()
        }
        Element::Parameter {
            text,
            argument: false,
        } => text.clone(),
        _ => DYNAMIC.into(),
    }
}

/// The folder a `cd` names, when the hook can follow it: not a wildcard, not `-` or `+` of the
/// location history, not a drive other than one written with its root, nor a provider such
/// as `env:`, and not `~`, which PowerShell takes from its own home.
fn folder(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let usable = !path.is_empty()
        && !matches!(path, "-" | "+")
        && !path.starts_with('~')
        && !path.contains(['*', '?', '[', ']', '$', '`'])
        && (!path.contains(':') || (drive && !path[2..].contains(':')));
    usable.then(|| {
        if cfg!(windows) {
            path.to_owned()
        } else {
            path.replace('\\', "/")
        }
    })
}

/// Reads PowerShell text into `parsed`, its commands in `scope`. `filled`: a program fills in
/// what it runs (`shell::Command::filled`).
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
    let reading = read(text, deadline)?;
    if let Some(reason) = reading.unclear {
        parsed.unclear(reason);
    }
    // `$env:GIT_DIR = …`, `Set-Item Env:\GIT_DIR …`, `New-Item -Path Env: -Name GIT_DIR`: the
    // commands after it run in another repository or with other settings, which a POSIX prefix
    // `GIT_DIR=…` would show. Every variable of Git's own starts with `GIT_`.
    let plain: String = text
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | '`'))
        .flat_map(char::to_lowercase)
        .collect();
    if plain.contains("env:") && plain.contains("git_") {
        parsed.unclear("a Git variable set from PowerShell");
    }
    // `New-Item alias:g -Value git` makes an alias as `Set-Alias` does.
    if plain.contains("alias:") || plain.contains("function:") {
        parsed.unclear("an alias or a function made through its drive");
    }
    parsed.total += reading.found.len();
    let first = parsed.commands.len();
    let unread = parsed.unread;
    let mut writes = reading.writes.iter().peekable();
    let mut waits = false;
    for (i, found) in reading.found.iter().enumerate() {
        // A redirection that may write Git's own files runs after the commands before it.
        while writes.next_if(|&&before| before <= i).is_some() {
            parsed.unread += 1;
        }
        #[cfg(any(test, feature = "paid-checks"))]
        let before = parsed.paid;
        apply(found, parsed, scope, depth, exact, filled, deadline)?;
        #[cfg(any(test, feature = "paid-checks"))]
        if parsed.paid == before {
            check_launcher(found, parsed);
        }
        waits |= mem::take(&mut parsed.waits) && !found.fed;
    }
    parsed.waits |= waits && !reading.refused;
    parsed.unread += writes.count();
    // A push listed before a checkout in a loop or a function may run after it.
    if reading.deferred
        && parsed.commands[first..]
            .iter()
            .any(|c| switches_branch(&c.words))
    {
        parsed.unclear("a branch change in a block that runs later or more than once");
    }
    // So may a push listed before a command the policy does not read.
    if reading.deferred && parsed.unread > unread {
        for command in &mut parsed.commands[first..] {
            command.after_unread = true;
        }
    }
    Ok(())
}

fn switches_branch(words: &[String]) -> bool {
    let i = commands::command_index(words);
    words.get(i).is_some_and(|w| commands::program(w) == "git") && {
        let args = &words[i + 1..];
        args.get(git_subcommand(args))
            .is_some_and(|s| matches!(s.as_str(), "checkout" | "switch"))
    }
}

/// Cmdlets that read, print or wait, beside the programs `commands::harmless` names: none runs
/// a program or a script block, or writes a file.
pub(super) const READS: [&str; 18] = [
    "write-host",
    "write-output",
    "write-verbose",
    "write-warning",
    "write-information",
    "get-content",
    "gc",
    "get-childitem",
    "gci",
    "dir",
    "get-item",
    "get-location",
    "get-date",
    "test-path",
    "select-string",
    "start-sleep",
    "out-null",
    "out-host",
];

// Launchers and named parameters the Git reader cannot resolve.
#[cfg(any(test, feature = "paid-checks"))]
fn check_launcher(found: &Found, parsed: &mut Parsed) {
    match found.elements.first() {
        Some(Element::Dynamic {
            source,
            block: false,
        }) => {
            let mut words: Vec<_> = found.elements.iter().map(word).collect();
            words[0].clone_from(source);
            super::paid::observe(parsed, &words);
        }
        Some(Element::Text(name))
            if matches!(
                commands::program(name).as_str(),
                "start-process" | "saps" | "start"
            ) =>
        {
            let words: Vec<_> = found.elements.iter().map(word).collect();
            let i = words
                .iter()
                .position(|w| w.eq_ignore_ascii_case("-FilePath"))
                .map_or(1, |i| i + 1);
            super::paid::observe(parsed, &words[i..]);
        }
        Some(Element::Text(name))
            if matches!(
                commands::program(name).as_str(),
                "paid-check.ps1" | "powershell" | "pwsh"
            ) =>
        {
            // The Git reader replaces -Name:value with a placeholder; here the name matters.
            let words: Vec<_> = found
                .elements
                .iter()
                .map(|e| match e {
                    Element::Parameter { text, .. } => text.clone(),
                    _ => word(e),
                })
                .collect();
            super::paid::observe(parsed, &words);
        }
        _ => {}
    }
}

fn apply(
    found: &Found,
    parsed: &mut Parsed,
    scope: usize,
    depth: usize,
    exact: bool,
    filled: bool,
    deadline: Instant,
) -> Check<()> {
    let filled = filled || found.handed;
    let name = match found.elements.first() {
        Some(Element::Text(name)) => name.clone(),
        // `& { … }`: the block's own commands are read where they stand.
        Some(Element::Dynamic { block: true, .. }) if found.operator != Operator::Unknown => {
            return Ok(());
        }
        _ => {
            parsed.unclear("a program named only when it runs");
            return Ok(());
        }
    };
    let words: Vec<String> = found.elements.iter().map(word).collect();
    if found
        .elements
        .iter()
        .any(|e| matches!(e, Element::StopParsing(_)))
    {
        parsed.unclear("`--%`, after which PowerShell hands the line on unread");
    }
    // `Microsoft.PowerShell.Utility\Invoke-Expression` is `Invoke-Expression`.
    let short = name.rsplit('\\').next().unwrap_or(&name).to_lowercase();
    match short.as_str() {
        "cd" | "chdir" | "sl" | "set-location" | "pushd" | "push-location" => {
            location(found, parsed, scope, &short, filled);
            return Ok(());
        }
        // Functions PowerShell defines: `cd..`, `cd\` and one per drive letter, `D:`.
        "cd.." | "" => {
            parsed.unclear("a folder change the hook cannot follow");
            return Ok(());
        }
        drive
            if drive.len() == 2
                && drive.ends_with(':')
                && drive.as_bytes()[0].is_ascii_alphabetic() =>
        {
            parsed.unclear("a folder change the hook cannot follow");
            return Ok(());
        }
        "popd" | "pop-location" => {
            parsed.unclear("a return to an earlier folder");
            return Ok(());
        }
        "invoke-expression" | "iex" => {
            match found.elements.get(1..) {
                Some([Element::Text(script)]) => {
                    read_into(
                        script,
                        parsed,
                        scope,
                        depth + 1,
                        exact && found.top,
                        filled,
                        deadline,
                    )?;
                    // A folder it changes is the caller's: its statements are not the input's own.
                    if parsed.commands.iter().any(|c| c.scope == scope && moved(c)) {
                        parsed.unclear("a folder change inside Invoke-Expression");
                    }
                }
                _ => parsed.unclear("Invoke-Expression with text known only when it runs"),
            }
            return Ok(());
        }
        "start-process" | "saps" | "start" => {
            parsed.unclear("Start-Process");
            return Ok(());
        }
        "set-alias" | "new-alias" | "sal" | "nal" => {
            parsed.unclear("an alias");
            return Ok(());
        }
        _ => {}
    }
    let program = commands::program(&name);
    if program == "wsl" {
        parsed.unclear("a command run in WSL");
        parsed.waits |= commands::waits(&words);
        return Ok(());
    }
    if program == "git" {
        let args = &words[1..];
        let pos = git_subcommand(args);
        if args[..(pos + 1).min(args.len())]
            .iter()
            .any(|w| w == DYNAMIC)
        {
            parsed.unclear("a Git command whose subcommand is known only when it runs");
        }
    }
    let exact = exact && found.top && found.operator != Operator::Dot;
    let harmless = commands::harmless(&words) || READS.contains(&short.as_str());
    match shell::launched(words, parsed, scope, depth, exact, filled, deadline)? {
        Some(command) if moved(&command) => {
            parsed.unclear("a folder change through another program");
        }
        Some(command) => parsed.commands.push(command),
        // It may have switched the branch a later push goes from.
        None if !harmless => parsed.unread += 1,
        None => {}
    }
    Ok(())
}

fn moved(command: &Command) -> bool {
    commands::moves_folder(&command.words)
}

/// `cd`, `Set-Location` or `Push-Location` with one folder, positional or after `-Path` or
/// `-LiteralPath`, as a statement of its own.
fn location(found: &Found, parsed: &mut Parsed, scope: usize, name: &str, filled: bool) {
    if !found.top {
        parsed.unclear("a folder change inside a block or an expression");
        return;
    }
    let path = match &found.elements[1..] {
        [Element::Text(path)] => Some(path),
        [
            Element::Parameter {
                text,
                argument: false,
            },
            Element::Text(path),
        ] => {
            let name =
                text[text.char_indices().nth(1).map_or(text.len(), |(i, _)| i)..].to_lowercase();
            let names = ["path", "literalpath", "pspath", "lp"];
            (name.len() >= 3 && names.iter().any(|n| n.starts_with(&name)) || name == "lp")
                .then_some(path)
        }
        _ => None,
    };
    match path.and_then(|p| folder(p)) {
        Some(path) => parsed.commands.push(Command {
            scope,
            words: vec![if name == "pushd" { "pushd" } else { "cd" }.into(), path],
            exact: true,
            drive_paths: false,
            filled,
            after_unread: parsed.unread > 0,
        }),
        None => parsed.unclear("a folder change the hook cannot follow"),
    }
}

/// The commands `pwsh` or `powershell` runs, from its arguments: `None` when it runs a file, an
/// error when they cannot be read — from its input, from an option it does not know, or
/// encoded so that they do not decode. Windows PowerShell takes a first argument that is no
/// option as `-Command`, an unknown `-word` included; PowerShell 7 takes it as `-File`, and
/// reading a file name as commands finds nothing in it.
pub(super) fn launched_script(args: &[String]) -> Option<Result<String, &'static str>> {
    // The script too: `pwsh -c $s` runs whatever `$s` holds. A `$` written for the started
    // PowerShell to expand makes the script unclear as well.
    if args.iter().any(|arg| arg.contains('$')) {
        return Some(Err(
            "PowerShell started with an argument known only when it runs",
        ));
    }
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        let lower = arg.to_lowercase();
        let Some(name) = lower
            .strip_prefix(is_dash)
            .or_else(|| lower.strip_prefix('/'))
        else {
            return Some(Ok(args[i..].join(" ")));
        };
        let prefix = |full: &str, shortest: usize| name.len() >= shortest && full.starts_with(name);
        if name.is_empty() {
            return Some(Err(FROM_INPUT));
        }
        if name == "c" || prefix("command", 3) {
            let script = args[i + 1..].join(" ");
            return Some(if matches!(script.trim(), "" | "-") {
                Err(FROM_INPUT)
            } else {
                Ok(script)
            });
        }
        if name == "cwa" || prefix("commandwithargs", 8) {
            return args.get(i + 1).map(|script| Ok(script.clone()));
        }
        if matches!(name, "e" | "ec") || prefix("encodedcommand", 2) {
            return Some(
                args.get(i + 1)
                    .and_then(|encoded| decode(encoded))
                    .ok_or("an encoded command that does not decode"),
            );
        }
        if prefix("file", 1) {
            return match args.get(i + 1).map(String::as_str) {
                None | Some("-") => Some(Err(FROM_INPUT)),
                Some(_) => None,
            };
        }
        if name == "wd" || prefix("workingdirectory", 2) {
            return Some(Err("PowerShell started in another folder"));
        }
        let valued = [
            "executionpolicy",
            "ep",
            "ex",
            "windowstyle",
            "w",
            "outputformat",
            "o",
            "of",
            "inputformat",
            "i",
            "if",
            "configurationname",
            "config",
            "psconsolefile",
            "version",
            "v",
            "custompipename",
            "settingsfile",
            "encodedarguments",
            "ea",
        ];
        let switches = [
            "noprofile",
            "nologo",
            "noexit",
            "noninteractive",
            "sta",
            "mta",
            "login",
            "l",
            "interactive",
            "noprofileloadtime",
        ];
        let known = |list: &[&str]| {
            list.iter()
                .any(|v| *v == name || (name.len() >= 3 && v.starts_with(name)))
        };
        if known(&valued) {
            i += 2;
        } else if known(&switches) {
            i += 1;
        } else {
            // Windows PowerShell runs `-x;git push` as commands (measured on Windows 10.0.22621).
            return Some(Err(
                "PowerShell started with an option the hook does not know",
            ));
        }
    }
    // With no commands and no file, PowerShell reads them from its input.
    Some(Err(FROM_INPUT))
}

const FROM_INPUT: &str = "PowerShell reading its commands from its input";

/// Whether `-NoExit` keeps PowerShell open for more commands after the ones it is given
/// (ADR-0070).
pub(super) fn stays_open(args: &[String]) -> bool {
    args.iter()
        .filter_map(|arg| {
            let lower = arg.to_lowercase();
            lower
                .strip_prefix(is_dash)
                .or_else(|| lower.strip_prefix('/'))
                .map(str::to_owned)
        })
        // What follows these is the script and its arguments.
        .take_while(|name| {
            !["command", "file", "encodedcommand"]
                .iter()
                .any(|option| option.starts_with(name.as_str()))
        })
        .any(|name| name.len() >= 3 && "noexit".starts_with(name.as_str()))
}

/// `-EncodedCommand`: Base64 of the script in UTF-16LE.
fn decode(encoded: &str) -> Option<String> {
    let mut bits = 0u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    // As .NET reads it: blanks are skipped, a byte left over and a lone surrogate do not stop
    // the script from running.
    for b in encoded.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if b == b'=' {
            break;
        }
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).ok()?);
        }
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests;
