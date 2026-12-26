//! Where Git protection's hook goes in an agent's profile, and what a profile already says.
//!
//! Git protection is one `PreToolUse` group in Claude Code's `settings.json` and in Codex's
//! `hooks.json`: a `Bash` matcher and one command, written for the agent's system
//! (`GitHookCommand`). On Windows Codex also needs a rule in its profile's `rules/` folder to run
//! the executor outside its sandbox; its bytes are here too. This is the decision over a profile's
//! bytes — whether the hook is there, missing or needs repair, and what installing or removing
//! it leaves — with every other group and every other key left as it was. The command itself is
//! the caller's, and so is telling it apart: it names where the hook is installed, which only
//! the system knows. Reading, the lock on the folder, checking that nobody wrote the file in
//! between and the write itself are the caller's too (ADR-0030).
//!
//! The profile is somebody else's file, so it is held as `serde_json::Value`: a whole number
//! keeps every digit, as the Swift app's parser keeps it.

use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{Map, Value};

use crate::agent_install::{
    CODEX_HOOKS_FILE, SwiftWriter, powershell_quoted, powershell_unquoted, swift_pretty,
};
use crate::foreign_json;
use crate::wire::AgentSource;

/// How long an agent waits for the hook, in seconds.
pub const GIT_HOOK_TIMEOUT_SECONDS: u64 = 10;

/// The profile file the hook is written into.
pub const fn profile_file_name(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => "settings.json",
        AgentSource::Codex => CODEX_HOOKS_FILE,
    }
}

/// What is asked of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHookAction {
    Status,
    Install,
    Remove,
}

/// Where the hook stands in a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHookState {
    Absent,
    Registered,
    /// Ours is there but not as it would be written now: another command, a second copy, or
    /// a group somebody changed.
    NeedsRepair,
}

/// Why a profile is not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHookRefusal {
    /// Not in a shape the app can edit without guessing: not an object, or hooks that are not
    /// lists of objects.
    Invalid,
    /// Our command sits in a group somebody has added to. Editing it would lose their change.
    Customized,
}

impl GitHookRefusal {
    /// What the Swift app says, naming the file.
    pub fn text(self, file: &str) -> String {
        match self {
            Self::Invalid => format!("Cannot safely edit the hooks in {file}."),
            Self::Customized => format!(
                "A Git hook was customized in {file}. Put it in its own Bash group before editing it here."
            ),
        }
    }
}

/// What to do with a profile.
#[derive(Debug, Clone, PartialEq)]
pub enum GitHookEdit {
    /// Nothing is written; this is where the hook stands.
    Leave(GitHookState),
    /// Write this document. Afterwards the hook stands as `state` says.
    Write {
        document: Value,
        state: GitHookState,
    },
}

/// The bytes of a profile as the Swift app writes them: `JSONSerialization` with
/// `.prettyPrinted`, `.sortedKeys` and `.withoutEscapingSlashes`, byte for byte the files of
/// `Fixtures/GitHook`. `None` only when the document cannot be written.
pub fn profile_bytes(document: &Value) -> Option<Vec<u8>> {
    swift_pretty(&Collated(document), SwiftWriter::Serialization)
}

/// A document whose object keys serialize in the order `.sortedKeys` of `JSONSerialization`
/// gives them, which is not the order of their bytes (`Fixtures/GitHook/writer`).
struct Collated<'a>(&'a Value);

impl Serialize for Collated<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Object(fields) => {
                let mut entries: Vec<_> = fields
                    .iter()
                    .map(|(key, value)| (collation_key(key), key, value))
                    .collect();
                entries.sort_by(|one, other| one.0.cmp(&other.0));
                let mut object = serializer.serialize_map(Some(entries.len()))?;
                for (_, key, value) in entries {
                    object.serialize_entry(key, &Collated(value))?;
                }
                object.end()
            }
            Value::Array(items) => {
                let mut list = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    list.serialize_element(&Collated(item))?;
                }
                list.end()
            }
            other => other.serialize(serializer),
        }
    }
}

/// The space and every ASCII symbol in the order `JSONSerialization`'s `.sortedKeys` puts them,
/// before any digit or letter: the order of Unicode's root collation (Measured on macOS 27.2).
/// `JSONEncoder`'s sorts by Unicode scalar instead. A symbol missing from here comes after all of
/// these, by its code point.
const PUNCTUATION: &str = r#" _-,;:!?.'"()[]{}@*/\&#%`^+<=>|~$"#;

/// What a key is sorted by: the characters as `.sortedKeys` weighs them first, then their
/// accents, then their case, and last the bytes, so that two keys are never equal.
///
/// Punctuation comes before a run of digits, which is weighed by its number; then come the
/// Latin letters, with or without an accent, and then every other letter. An accent weighs
/// more than case, a lowercase letter comes first, and `a2` comes before `a02`.
fn collation_key(key: &str) -> (Vec<u64>, Vec<u64>, Vec<u8>, &[u8]) {
    const SYMBOL: u64 = 1 << 32;
    const NUMBER: u64 = 2 << 32;
    const LATIN: u64 = 3 << 32;
    const LETTER: u64 = 4 << 32;
    let (mut primary, mut accents, mut cases) = (Vec::new(), Vec::new(), Vec::new());
    let mut characters = key.chars().peekable();
    while let Some(character) = characters.next() {
        if let Some(digit) = character.to_digit(10) {
            let mut digits = vec![digit];
            while let Some(next) = characters.peek().and_then(|next| next.to_digit(10)) {
                digits.push(next);
                characters.next();
            }
            let zeros = digits.iter().take_while(|&&digit| digit == 0).count();
            let significant = digits.get(zeros..).unwrap_or_default();
            primary.push(NUMBER | significant.len() as u64);
            primary.extend(significant.iter().map(|&digit| NUMBER | u64::from(digit)));
            accents.push(zeros as u64);
            cases.push(0);
            continue;
        }
        let lower = character.to_lowercase().next().unwrap_or(character);
        let (base, accented) = match unaccented(lower) {
            Some(base) => (base, true),
            None => (lower, false),
        };
        primary.push(if base.is_ascii_lowercase() {
            LATIN | u64::from(base)
        } else if base.is_alphabetic() {
            LETTER | u64::from(base)
        } else {
            let place = PUNCTUATION
                .find(base)
                .map_or(0x100 + u64::from(base), |at| at as u64);
            SYMBOL | place
        });
        accents.push(u64::from(accented));
        cases.push(u8::from(character != lower));
    }
    (primary, accents, cases, key.as_bytes())
}

/// The letter a Latin-1 letter with an accent is made of, as Unicode decomposes it.
fn unaccented(letter: char) -> Option<char> {
    Some(match letter {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => return None,
    })
}

/// How the hook's command is written, which the caller chooses for the agent's system
/// (`docs/git-protection.md`, «Профиль на Windows»).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHookCommand<'a> {
    /// One string the agent's shell runs, the whole command the caller's, as the Swift app writes
    /// it on macOS.
    Shell(&'a str),
    /// The executor's path on Windows, where it is the hook itself. Claude Code runs it with the
    /// word `hook` beside it, with no shell, for both its `Bash` and `PowerShell` tools; Codex,
    /// which runs a hook in PowerShell, gets a call with `hook --host codex`. Both entries block
    /// the command when the hook fails: without `onFailure` a failed hook lets it run (Measured
    /// on Claude Code 2.1.335 and Codex 0.174.0-alpha.17).
    WindowsExecutor(&'a str),
}

/// The matcher of the group Claude Code on Windows gets: a command of either tool is checked.
const CLAUDE_WINDOWS_MATCHER: &str = "Bash|PowerShell";

/// The keys of an entry the app writes in each form; an entry with any other key was changed by
/// somebody.
const SHELL_KEYS: [&str; 3] = ["command", "type", "timeout"];
const WINDOWS_KEYS: [&str; 5] = ["command", "type", "timeout", "args", "onFailure"];

/// The group the app writes for a command.
pub fn owned_group(command: &str) -> Value {
    owned_group_written_as(AgentSource::Claude, GitHookCommand::Shell(command))
}

/// The group the app writes for this agent and this form of the command.
pub fn owned_group_written_as(source: AgentSource, command: GitHookCommand<'_>) -> Value {
    let mut entry = Map::new();
    entry.insert("type".to_owned(), Value::from("command"));
    let matcher = match command {
        GitHookCommand::Shell(command) => {
            entry.insert("command".to_owned(), Value::from(command));
            "Bash"
        }
        GitHookCommand::WindowsExecutor(path) => {
            let matcher = match source {
                AgentSource::Claude => {
                    entry.insert("command".to_owned(), Value::from(path));
                    entry.insert("args".to_owned(), Value::from(vec![Value::from("hook")]));
                    CLAUDE_WINDOWS_MATCHER
                }
                AgentSource::Codex => {
                    entry.insert(
                        "command".to_owned(),
                        Value::from(codex_windows_hook_command(path)),
                    );
                    "Bash"
                }
            };
            entry.insert("onFailure".to_owned(), Value::from("block"));
            matcher
        }
    };
    entry.insert("timeout".to_owned(), Value::from(GIT_HOOK_TIMEOUT_SECONDS));
    group(matcher, vec![Value::Object(entry)])
}

/// The PowerShell call Codex on Windows runs as the hook.
pub fn codex_windows_hook_command(executor_path: &str) -> String {
    format!("& {} hook --host codex", powershell_quoted(executor_path))
}

/// The executor's path in a hook command Codex on Windows runs, when the command is one the app
/// writes, so a caller can tell its own entry, from wherever the app was installed.
pub fn codex_windows_executor(command: &str) -> Option<String> {
    let quoted = command
        .strip_prefix("& ")?
        .strip_suffix(" hook --host codex")?;
    powershell_unquoted(quoted)
}

fn bash_group(hooks: Vec<Value>) -> Value {
    group("Bash", hooks)
}

fn group(matcher: &str, hooks: Vec<Value>) -> Value {
    let mut group = Map::new();
    group.insert("matcher".to_owned(), Value::from(matcher));
    group.insert("hooks".to_owned(), Value::Array(hooks));
    Value::Object(group)
}

/// The folder of Codex's profile its rules are read from, and the file of the app's own there.
pub const CODEX_RULES_FOLDER: &str = "rules";
pub const CODEX_RULES_FILE: &str = "agent-watch-git.rules";

/// The rules file that lets Codex on Windows run the executor's `push` outside its sandbox, as
/// the person, so the confirmation window can open (ADR-0038). The path is spelled letter for
/// letter as the hook prints it: Codex matches a rule only so. The file is the app's alone, so
/// it is written, compared and removed whole. `None` for a path with a control character, which
/// a Windows path never has.
pub fn codex_rules_bytes(executor_path: &str) -> Option<Vec<u8>> {
    let mut path = String::with_capacity(executor_path.len() + 2);
    path.push('"');
    for character in executor_path.chars() {
        if character.is_control() {
            return None;
        }
        if matches!(character, '\\' | '"') {
            path.push('\\');
        }
        path.push(character);
    }
    path.push('"');
    Some(
        format!(
            "# Agent Watch writes this file and removes it with Git protection's hook.\n\
             # It lets Codex run the confirmed push outside its sandbox, as you (ADR-0038).\n\
             prefix_rule(pattern = [{path}, \"push\"], decision = \"allow\")\n"
        )
        .into_bytes(),
    )
}

/// Where the app's rules file stands, given what the file holds now (`None` when there is none).
pub fn codex_rules_state(existing: Option<&[u8]>, executor_path: &str) -> GitHookState {
    match existing {
        None => GitHookState::Absent,
        Some(bytes) if codex_rules_bytes(executor_path).as_deref() == Some(bytes) => {
            GitHookState::Registered
        }
        Some(_) => GitHookState::NeedsRepair,
    }
}

/// What `action` does to a profile whose file holds `bytes` (`None` when there is no file).
/// `command` is the command the app writes now; `is_ours` says whether a command found in the
/// file is one the app wrote, here or from a copy of the app that has since moved.
///
/// Status answers even when our group was customized; install and remove refuse it.
///
/// # Errors
///
/// `Invalid` when the file is not an object, its `hooks` is not an object, its `PreToolUse` is
/// not a list of objects or any group in it has no list of objects under `hooks`. `Customized`
/// for install or remove when a group holding our command holds anything else.
pub fn edit_git_hook(
    bytes: Option<&[u8]>,
    action: GitHookAction,
    source: AgentSource,
    command: &str,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookEdit, GitHookRefusal> {
    edit_git_hook_written_as(
        bytes,
        action,
        source,
        GitHookCommand::Shell(command),
        is_ours,
    )
}

/// `edit_git_hook` with the command in the form `command` gives. A group of ours with the
/// matcher `Bash` or the one this form writes, and an entry with only the keys this form writes,
/// is the app's to rewrite.
///
/// # Errors
///
/// As `edit_git_hook`.
pub fn edit_git_hook_written_as(
    bytes: Option<&[u8]>,
    action: GitHookAction,
    source: AgentSource,
    command: GitHookCommand<'_>,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookEdit, GitHookRefusal> {
    let Profile {
        root,
        events,
        groups: old,
    } = Profile::read(bytes)?;
    let owned = owned_group_written_as(source, command);
    let keys: &[&str] = match command {
        GitHookCommand::Shell(_) => &SHELL_KEYS,
        GitHookCommand::WindowsExecutor(_) => &WINDOWS_KEYS,
    };

    let mut ours = Vec::new();
    for (index, group) in old.iter().enumerate() {
        let list = foreign_json::as_objects(group.get("hooks")).ok_or(GitHookRefusal::Invalid)?;
        if !list.iter().any(|entry| is_our_entry(entry, &is_ours)) {
            continue;
        }
        if !is_plain_group(group, &list, owned.get("matcher"), keys) {
            if action == GitHookAction::Status {
                return Ok(GitHookEdit::Leave(GitHookState::NeedsRepair));
            }
            return Err(GitHookRefusal::Customized);
        }
        ours.push(index);
    }

    let state = match ours.as_slice() {
        [] => GitHookState::Absent,
        [only] if old.get(*only).is_some_and(|group| same(group, &owned)) => {
            GitHookState::Registered
        }
        _ => GitHookState::NeedsRepair,
    };
    match (action, state) {
        (GitHookAction::Status, _)
        | (GitHookAction::Install, GitHookState::Registered)
        | (GitHookAction::Remove, GitHookState::Absent) => return Ok(GitHookEdit::Leave(state)),
        _ => {}
    }

    let mut groups = old;
    for &index in ours.iter().rev() {
        if action == GitHookAction::Install && ours.first() == Some(&index) {
            if let Some(slot) = groups.get_mut(index) {
                *slot = owned.clone();
            }
        } else if source == AgentSource::Codex && index + 1 != groups.len() {
            // Codex trusts a hook by its group's place in the list: a later group keeps its
            // place, and its trust, only while every group before it stays.
            if let Some(slot) = groups.get_mut(index) {
                *slot = bash_group(Vec::new());
            }
        } else if index < groups.len() {
            groups.remove(index);
        }
    }
    if action == GitHookAction::Install && ours.is_empty() {
        // The place a removal emptied: installed again there, the hook is still trusted.
        let emptied = bash_group(Vec::new());
        let place = groups
            .iter_mut()
            .find(|group| source == AgentSource::Codex && same(group, &emptied));
        match place {
            Some(place) => *place = owned,
            None => groups.push(owned),
        }
    }
    let profile = Profile {
        root,
        events,
        groups,
    };
    profile.written(if action == GitHookAction::Install {
        GitHookState::Registered
    } else {
        GitHookState::Absent
    })
}

/// Takes every hook of ours out of a profile, and nothing else, whatever a person changed about
/// it: the uninstaller's edit. `GitHookAction::Remove` leaves a customized group alone, but a hook
/// that outlives its program and blocks on failure refuses the agent every command. What somebody
/// put beside our hook stays in its group.
///
/// # Errors
///
/// `Invalid` as `edit_git_hook`.
pub fn take_out_git_hook(
    bytes: Option<&[u8]>,
    source: AgentSource,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookEdit, GitHookRefusal> {
    let mut profile = Profile::read(bytes)?;
    // Each group with whether taking ours out left it empty.
    let mut groups: Vec<(Value, bool)> = Vec::new();
    let mut found = false;
    for mut group in std::mem::take(&mut profile.groups) {
        let list = foreign_json::as_objects(group.get("hooks")).ok_or(GitHookRefusal::Invalid)?;
        let kept: Vec<Value> = list
            .iter()
            .filter(|entry| !is_our_entry(entry, &is_ours))
            .map(|entry| Value::Object((*entry).clone()))
            .collect();
        if kept.len() == list.len() {
            groups.push((group, false));
            continue;
        }
        found = true;
        let emptied = kept.is_empty();
        if emptied && source == AgentSource::Claude {
            continue;
        }
        if let Some(fields) = group.as_object_mut() {
            fields.insert("hooks".to_owned(), Value::Array(kept));
        }
        groups.push((group, emptied));
    }
    if !found {
        return Ok(GitHookEdit::Leave(GitHookState::Absent));
    }
    // Codex trusts a hook by its group's place, so only the last groups may go.
    while groups.last().is_some_and(|(_, emptied)| *emptied) {
        groups.pop();
    }
    profile.groups = groups.into_iter().map(|(group, _)| group).collect();
    profile.written(GitHookState::Absent)
}

/// A profile taken apart: the document, its `hooks` and their `PreToolUse` groups.
struct Profile {
    root: Map<String, Value>,
    events: Map<String, Value>,
    groups: Vec<Value>,
}

impl Profile {
    fn read(bytes: Option<&[u8]>) -> Result<Self, GitHookRefusal> {
        let root = match bytes {
            None => Map::new(),
            Some(bytes) => foreign_json::object(bytes).ok_or(GitHookRefusal::Invalid)?,
        };
        let events = match root.get("hooks") {
            None => Map::new(),
            Some(Value::Object(events)) => events.clone(),
            Some(_) => return Err(GitHookRefusal::Invalid),
        };
        let groups = match events.get("PreToolUse") {
            None => Vec::new(),
            // Read whole before any group is looked at, as the Swift cast reads it: a list with
            // anything but objects in it is refused even when a group before that would answer.
            Some(Value::Array(groups)) if groups.iter().all(Value::is_object) => groups.clone(),
            Some(_) => return Err(GitHookRefusal::Invalid),
        };
        Ok(Self {
            root,
            events,
            groups,
        })
    }

    /// The document put together again, with nothing left empty behind.
    fn written(self, state: GitHookState) -> Result<GitHookEdit, GitHookRefusal> {
        let Self {
            mut root,
            mut events,
            groups,
        } = self;
        if groups.is_empty() {
            events.remove("PreToolUse");
        } else {
            events.insert("PreToolUse".to_owned(), Value::Array(groups));
        }
        if events.is_empty() {
            root.remove("hooks");
        } else {
            root.insert("hooks".to_owned(), Value::Object(events));
        }
        if root.values().any(holds_a_number_that_would_change) {
            return Err(GitHookRefusal::Invalid);
        }
        Ok(GitHookEdit::Write {
            document: Value::Object(root),
            state,
        })
    }
}

/// Whether a value holds a whole number past every integer: read as a double, it would be
/// written in another form than the file has it (`123456789012345678901` as
/// `1.2345678901234568e+20`), where the Swift app keeps every digit. A profile is somebody
/// else's file and comes back with every number it had, or is not written.
pub(crate) fn holds_a_number_that_would_change(value: &Value) -> bool {
    /// 2⁶⁴: every whole number below it, down to −2⁶³, is read as an integer.
    const PAST_EVERY_INTEGER: f64 = 18_446_744_073_709_551_616.0;
    match value {
        Value::Number(number) => {
            number.is_f64()
                && number.as_f64().is_some_and(|number| {
                    number.fract() == 0.0
                        // −2⁶³ itself is read as an integer, so a double equal to it was a
                        // number below it that rounded up.
                        && (number >= PAST_EVERY_INTEGER || number <= -PAST_EVERY_INTEGER / 2.0)
                })
        }
        Value::Array(items) => items.iter().any(holds_a_number_that_would_change),
        Value::Object(fields) => fields.values().any(holds_a_number_that_would_change),
        _ => false,
    }
}

fn is_our_entry(entry: &Map<String, Value>, is_ours: impl Fn(&str) -> bool) -> bool {
    foreign_json::as_str(entry.get("type")) == Some("command")
        && foreign_json::as_str(entry.get("command")).is_some_and(is_ours)
}

/// A group of ours as the app writes one: the matcher `Bash` or `matcher`, one entry and no key
/// but `keys`.
fn is_plain_group(
    group: &Value,
    list: &[&Map<String, Value>],
    matcher: Option<&Value>,
    keys: &[&str],
) -> bool {
    let Some(fields) = group.as_object() else {
        return false;
    };
    let found = foreign_json::as_str(fields.get("matcher"));
    fields.len() == 2
        && (found == Some("Bash") || found == foreign_json::as_str(matcher))
        && list.len() == 1
        && list
            .first()
            .is_some_and(|entry| entry.keys().all(|key| keys.contains(&key.as_str())))
}

/// Equal as the Swift app compares two parsed values: numbers by value, so `10` and `10.0` are
/// one number, and a boolean as the number 1 or 0.
fn same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Object(one), Value::Object(other)) => {
            one.len() == other.len()
                && one
                    .iter()
                    .all(|(key, value)| other.get(key).is_some_and(|theirs| same(value, theirs)))
        }
        (Value::Array(one), Value::Array(other)) => {
            one.len() == other.len() && one.iter().zip(other).all(|(a, b)| same(a, b))
        }
        (Value::Number(a), Value::Number(b)) => {
            match (a.as_u64(), b.as_u64(), a.as_i64(), b.as_i64()) {
                (Some(a), Some(b), _, _) => a == b,
                (_, _, Some(a), Some(b)) => a == b,
                _ => numeric(one) == numeric(other),
            }
        }
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => {
            numeric(one) == numeric(other)
        }
        _ => one == other,
    }
}

fn numeric(value: &Value) -> Option<f64> {
    foreign_json::as_number(Some(value))
}
