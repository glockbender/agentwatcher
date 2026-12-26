//! What Agent Watch writes into each agent's configuration, and what it reads back out of it.
//!
//! Which hooks each agent is asked for, the command each one runs, the plugin Claude Code loads
//! them from, how the app's own entries are added to or taken out of somebody else's
//! `hooks.json` without moving anything that is not ours, what a configuration read back means
//! and the few steps of the setup guide. Every rule here works on bytes and parsed JSON and
//! opens no file: where a configuration lives, the lock on it, copying it before a write and
//! replacing it are the caller's (ADR-0030). `docs/agent-install.md` says why each rule is so.
//!
//! How a hook command names the sender depends on the shell the agent runs it in, which the caller
//! states as a `HookCommandForm`: one POSIX shell word for both agents on macOS, the sender and
//! its words apart for Claude Code on Windows, a PowerShell call for Codex there. An entry of any
//! form is recognised as ours, whatever form is being written.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use serde::Serialize;

use crate::hook_event::HookEventName;
use crate::json::{JsonValue, without_byte_order_mark};
use crate::time::Moment;
use crate::wire::AgentSource;

/// The hooks Agent Watch asks each agent for. Every one of them reports something nothing else
/// can, so there is no optional hook. `PostToolUse` is not asked for from either agent: it
/// costs a process launch per tool call to close what the transcript and the end of the turn
/// already close.
pub fn hook_events(source: AgentSource) -> &'static [HookEventName] {
    use HookEventName as Event;
    match source {
        AgentSource::Claude => &[
            Event::SessionStart,
            Event::SessionEnd,
            Event::UserPromptSubmit,
            Event::Stop,
            Event::StopFailure,
            Event::PermissionRequest,
            Event::PermissionDenied,
            Event::PreToolUse,
            Event::PostToolUseFailure,
            Event::PreCompact,
            Event::PostCompact,
            Event::SubagentStart,
            Event::SubagentStop,
            // Without them a session whose MCP server is asking the person reads as working.
            Event::Elicitation,
            Event::ElicitationResult,
        ],
        AgentSource::Codex => &[
            Event::SessionStart,
            Event::SessionEnd,
            Event::UserPromptSubmit,
            Event::Stop,
            // Only Codex reports a turn a person stopped.
            Event::Interrupt,
            Event::PermissionRequest,
            Event::PreToolUse,
            Event::PreCompact,
            Event::PostCompact,
            Event::SubagentStart,
            Event::SubagentStop,
        ],
    }
}

/// The names of `hook_events`, as they are written into a configuration.
pub fn hooks(source: AgentSource) -> Vec<&'static str> {
    hook_events(source)
        .iter()
        .map(|event| event.name())
        .collect()
}

/// How long an agent waits for one hook. Generous because the cost of a hook is starting a
/// process: measured at 0.78 s on a machine whose security agent authorises every launch, and
/// past 3 s nine times in a day on a loaded one.
///
/// Codex keeps 3: it trusts an entry by its content, so another number would ask every person to
/// confirm the hooks again, and it cuts `SessionEnd` to 3 s with a warning. Measured on Codex
/// 0.161.0.
const fn hook_timeout_seconds(source: AgentSource) -> u32 {
    match source {
        AgentSource::Claude => 10,
        AgentSource::Codex => 3,
    }
}

/// A value as one POSIX shell word: in single quotes, with a single quote closed, escaped and
/// reopened. Both agents run a hook through a shell, and the sender's folder has a space in it.
pub fn shell_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The value a shell reads from one word written by `shell_quoted`. A word without quotes is
/// returned as it stands, which keeps entries written by an earlier version recognisable.
pub fn shell_unquoted(word: &str) -> String {
    match word
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        Some(inner) => inner.replace(r"'\''", "'"),
        None => word.to_owned(),
    }
}

/// How a hook command is written, by the shell the agent runs it in. The caller, which knows the
/// system, chooses; `docs/agent-install.md` says which agent takes which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookCommandForm {
    /// One string a POSIX shell reads, the sender as one word in single quotes.
    PosixShell,
    /// The sender alone in `command` and its words in `args`, which Claude Code runs with no
    /// shell: in Git Bash a path through `\` loses its separators.
    ProgramAndArguments,
    /// One string Windows PowerShell reads: the call operator and the sender in single quotes,
    /// then its words.
    PowerShellCall,
}

/// The characters PowerShell reads as a single quote: the ASCII one and four typographic ones.
const POWERSHELL_SINGLE_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];

/// A value as one PowerShell word: in single quotes, every character PowerShell reads as a single
/// quote doubled, as its own `'` is.
pub fn powershell_quoted(value: &str) -> String {
    let mut word = String::with_capacity(value.len() + 2);
    word.push('\'');
    for character in value.chars() {
        if POWERSHELL_SINGLE_QUOTES.contains(&character) {
            word.push(character);
        }
        word.push(character);
    }
    word.push('\'');
    word
}

/// The value PowerShell reads from one word written by `powershell_quoted`, or `None` when the
/// word is not one.
pub fn powershell_unquoted(word: &str) -> Option<String> {
    let inner = word.strip_prefix('\'')?.strip_suffix('\'')?;
    let mut value = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if POWERSHELL_SINGLE_QUOTES.contains(&character) && characters.next() != Some(character) {
            return None;
        }
        value.push(character);
    }
    Some(value)
}

/// The plugin folder's name under Claude Code's `skills/`, and the plugin's own name.
pub const CLAUDE_PLUGIN_NAME: &str = "agent-watch";

/// Where the plugin lies in a folder of Claude's, name by name: Claude Code loads a personal plugin
/// from `skills/` in whichever folder it was started with.
pub const CLAUDE_PLUGIN_FOLDER: [&str; 2] = ["skills", CLAUDE_PLUGIN_NAME];
/// The plugin's manifest and its hooks, inside the plugin's folder.
pub const CLAUDE_PLUGIN_MANIFEST: [&str; 2] = [".claude-plugin", "plugin.json"];
pub const CLAUDE_PLUGIN_HOOKS: [&str; 2] = ["hooks", "hooks.json"];

/// Codex's hooks, in whichever folder it was started with.
pub const CODEX_HOOKS_FILE: &str = "hooks.json";

/// The plugin's `.claude-plugin/plugin.json`, which makes the folder a plugin.
pub fn claude_plugin_manifest() -> JsonValue {
    JsonValue::object([
        ("name", JsonValue::string(CLAUDE_PLUGIN_NAME)),
        (
            "description",
            JsonValue::string("Reports Claude Code session activity to the Agent Watch widget."),
        ),
    ])
}

/// Whether a manifest's bytes are the one the installer writes. Removing the plugin folder
/// trusts this, and installing refuses a folder of the same name without it: a person may have
/// a skill of their own called that.
pub fn is_our_plugin_manifest(bytes: &[u8]) -> bool {
    serde_json::from_slice::<JsonValue>(without_byte_order_mark(bytes)).is_ok_and(|manifest| {
        manifest
            .as_object()
            .and_then(|fields| fields.get("name"))
            .and_then(JsonValue::as_str)
            == Some(CLAUDE_PLUGIN_NAME)
    })
}

/// The plugin's `hooks/hooks.json`, its commands written for a POSIX shell.
pub fn claude_hooks_document(sender_path: &str, hooks: &[&str]) -> JsonValue {
    claude_hooks_document_written_as(sender_path, hooks, HookCommandForm::PosixShell)
}

/// The plugin's `hooks/hooks.json`, its commands written in the given form.
pub fn claude_hooks_document_written_as(
    sender_path: &str,
    hooks: &[&str],
    form: HookCommandForm,
) -> JsonValue {
    adding_our_hooks_written_as(
        &JsonValue::object([("hooks", JsonValue::Object(BTreeMap::new()))]),
        AgentSource::Claude,
        sender_path,
        hooks,
        form,
    )
}

/// The sender each event is registered against, for the entries Agent Watch would have
/// written. Anything else in the document is somebody else's: not counted and never removed.
/// An entry is recognised by the shape of the command the app writes.
pub fn sender_paths(document: &JsonValue, source: AgentSource) -> BTreeMap<String, String> {
    let mut paths = BTreeMap::new();
    let Some(events) = hooks_object(document) else {
        return paths;
    };
    for (event, groups) in events {
        let JsonValue::Array(groups) = groups else {
            continue;
        };
        for entries in groups.iter().filter_map(group_entries) {
            for entry in entries {
                if let Some(path) = sender_in_entry(entry, source, event) {
                    paths.insert(event.clone(), path);
                }
            }
        }
    }
    paths
}

/// The same document with Agent Watch's own entries in it, their commands written for a POSIX
/// shell.
pub fn adding_our_hooks(
    document: &JsonValue,
    source: AgentSource,
    sender_path: &str,
    hooks: &[&str],
) -> JsonValue {
    adding_our_hooks_written_as(
        document,
        source,
        sender_path,
        hooks,
        HookCommandForm::PosixShell,
    )
}

/// The same document with Agent Watch's own entries in it, their commands written in the given
/// form. Running it again changes nothing: ours come out first, in any form, so a second run
/// replaces rather than repeats, and a sender that moved is rewritten instead of joined by a
/// second entry.
///
/// A group of ours is written again where it stands, and one that is new goes after anything
/// already there. For Codex it first takes the place of a group left empty: our own removal leaves
/// one, and Codex remembers its trust by the place, so a hook removed and installed again there is
/// still trusted. An empty group of somebody else's did nothing, and filling it moves no other.
/// With several of them the first is taken: which one was ours is written nowhere, and a wrong one
/// costs one more approval.
pub fn adding_our_hooks_written_as(
    document: &JsonValue,
    source: AgentSource,
    sender_path: &str,
    hooks: &[&str],
    form: HookCommandForm,
) -> JsonValue {
    let ours = |event: &str| {
        JsonValue::object([(
            "hooks",
            JsonValue::Array(vec![hook_entry(source, sender_path, event, form)]),
        )])
    };
    let again = |event: &str| hooks.contains(&event).then(|| ours(event));
    let JsonValue::Object(mut root) = replacing_our_hooks(document, source, &again) else {
        return document.clone();
    };
    let mut events = match root.remove("hooks") {
        Some(JsonValue::Object(events)) => events,
        _ => BTreeMap::new(),
    };
    for event in hooks {
        let Some(JsonValue::Array(groups)) = events.get_mut(*event) else {
            events.insert((*event).to_owned(), JsonValue::Array(vec![ours(event)]));
            continue;
        };
        if groups
            .iter()
            .any(|group| is_plainly_ours(group, source, event))
        {
            continue;
        }
        let emptied = groups
            .iter_mut()
            .find(|group| source == AgentSource::Codex && is_empty_group(group));
        match emptied {
            Some(place) => *place = ours(event),
            None => groups.push(ours(event)),
        }
    }
    root.insert("hooks".to_owned(), JsonValue::Object(events));
    JsonValue::Object(root)
}

/// The same document with Agent Watch's own entries taken out, and nothing else moved.
///
/// A group left with no entries goes, and an event left with no groups goes with it. Codex
/// records the trust of a hook by its place (`path:event:group:hook`), so for Codex a group
/// of ours that has a group of somebody else's after it stays, emptied, and theirs keeps its
/// index: moved, it would have to be approved again (Measured on Codex 0.140). A group that
/// was empty before stays too.
pub fn removing_our_hooks(document: &JsonValue, source: AgentSource) -> JsonValue {
    replacing_our_hooks(document, source, &|_| None)
}

/// A group that holds one entry of ours and says nothing else, as the app writes it.
fn is_plainly_ours(group: &JsonValue, source: AgentSource, event: &str) -> bool {
    let is_bare = group.as_object().is_some_and(|fields| fields.len() == 1);
    match group_entries(group) {
        Some([entry]) => is_bare && sender_in_entry(entry, source, event).is_some(),
        _ => false,
    }
}

fn is_empty_group(group: &JsonValue) -> bool {
    group.as_object().is_some_and(|fields| fields.len() == 1)
        && group_entries(group).is_some_and(<[JsonValue]>::is_empty)
}

/// `removing_our_hooks`, but the first plain group of ours in an event gives way to the group
/// `again` names for that event, in the same place.
fn replacing_our_hooks(
    document: &JsonValue,
    source: AgentSource,
    again: &dyn Fn(&str) -> Option<JsonValue>,
) -> JsonValue {
    let JsonValue::Object(root) = document else {
        return document.clone();
    };
    let Some(JsonValue::Object(events)) = root.get("hooks") else {
        return document.clone();
    };
    let mut remaining = BTreeMap::new();
    for (event, groups) in events {
        let JsonValue::Array(groups) = groups else {
            remaining.insert(event.clone(), groups.clone());
            continue;
        };
        let mut kept_groups: Vec<JsonValue> = Vec::new();
        let place = groups
            .iter()
            .position(|group| is_plainly_ours(group, source, event));
        // From the right, so that whether a later group survives is known.
        for (index, group) in groups.iter().enumerate().rev() {
            if place == Some(index)
                && let Some(ours) = again(event)
            {
                kept_groups.push(ours);
                continue;
            }
            let (JsonValue::Object(fields), Some(entries)) = (group, group_entries(group)) else {
                kept_groups.push(group.clone());
                continue;
            };
            let kept: Vec<JsonValue> = entries
                .iter()
                .filter(|entry| sender_in_entry(entry, source, event).is_none())
                .cloned()
                .collect();
            if kept.is_empty()
                && (entries.is_empty() || source != AgentSource::Codex || kept_groups.is_empty())
            {
                if entries.is_empty() {
                    kept_groups.push(group.clone());
                }
                continue;
            }
            let mut fields = fields.clone();
            fields.insert("hooks".to_owned(), JsonValue::Array(kept));
            kept_groups.push(JsonValue::Object(fields));
        }
        kept_groups.reverse();
        if !kept_groups.is_empty() {
            remaining.insert(event.clone(), JsonValue::Array(kept_groups));
        }
    }
    let mut root = root.clone();
    if remaining.is_empty() {
        root.remove("hooks");
    } else {
        root.insert("hooks".to_owned(), JsonValue::Object(remaining));
    }
    JsonValue::Object(root)
}

fn hooks_object(document: &JsonValue) -> Option<&BTreeMap<String, JsonValue>> {
    document.as_object()?.get("hooks")?.as_object()
}

fn group_entries(group: &JsonValue) -> Option<&[JsonValue]> {
    match group.as_object()?.get("hooks")? {
        JsonValue::Array(entries) => Some(entries),
        _ => None,
    }
}

/// The words after the sender in every command Agent Watch writes.
fn sender_words(source: AgentSource, event: &str) -> [String; 4] {
    [
        "--source".to_owned(),
        source.name().to_owned(),
        "--event".to_owned(),
        event.to_owned(),
    ]
}

/// The `command` of an entry of ours, for one event, in the given form.
pub fn hook_command(
    source: AgentSource,
    sender_path: &str,
    event: &str,
    form: HookCommandForm,
) -> String {
    let words = sender_words(source, event).join(" ");
    match form {
        HookCommandForm::PosixShell => format!("{} {words}", shell_quoted(sender_path)),
        HookCommandForm::ProgramAndArguments => sender_path.to_owned(),
        HookCommandForm::PowerShellCall => format!("& {} {words}", powershell_quoted(sender_path)),
    }
}

/// One entry of ours, for one event, in the given form.
fn hook_entry(
    source: AgentSource,
    sender_path: &str,
    event: &str,
    form: HookCommandForm,
) -> JsonValue {
    let command = hook_command(source, sender_path, event, form);
    let mut fields = BTreeMap::from([
        ("type".to_owned(), JsonValue::string("command")),
        ("command".to_owned(), JsonValue::String(command)),
        (
            "timeout".to_owned(),
            JsonValue::Number(f64::from(hook_timeout_seconds(source))),
        ),
    ]);
    if form == HookCommandForm::ProgramAndArguments {
        fields.insert(
            "args".to_owned(),
            JsonValue::Array(
                sender_words(source, event)
                    .into_iter()
                    .map(JsonValue::String)
                    .collect(),
            ),
        );
    }
    JsonValue::Object(fields)
}

/// The sender an entry names, if it is an entry Agent Watch writes for this event, in any form.
/// An entry with `args` is read only as the sender and its words apart: Claude Code runs it with
/// no shell, so its command is the sender as it stands.
fn sender_in_entry(entry: &JsonValue, source: AgentSource, event: &str) -> Option<String> {
    let fields = entry.as_object()?;
    let command = fields.get("command")?.as_str()?;
    if let Some(arguments) = fields.get("args") {
        let JsonValue::Array(arguments) = arguments else {
            return None;
        };
        let ours = arguments
            .iter()
            .map(JsonValue::as_str)
            .eq(sender_words(source, event)
                .iter()
                .map(|word| Some(word.as_str())));
        return (ours && !command.is_empty()).then(|| command.to_owned());
    }
    let suffix = format!(" {}", sender_words(source, event).join(" "));
    let sender = command.strip_suffix(&suffix)?;
    // No POSIX word the app has written begins with the call operator.
    match sender.strip_prefix("& ") {
        Some(word) => powershell_unquoted(word),
        None => Some(shell_unquoted(sender)),
    }
}

/// What is known about whether an agent's hooks have ever run. No configuration says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookDelivery {
    /// An event has arrived from this agent. Proof, and it does not expire.
    Arrived,
    /// The app installed these records itself and has heard nothing from the agent since.
    NothingSinceInstall,
    /// Nothing is known: the records predate the app keeping track.
    Unknown,
}

/// How much of Agent Watch is installed in one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallationState {
    Absent,
    /// Every hook registered against a sender that exists, and not shown silent.
    Installed,
    /// Complete, and not one event has arrived since the app installed it.
    Unheard,
    /// Hooks missing, named in the order they are asked for.
    Incomplete {
        missing: Vec<String>,
    },
    /// Registered against senders that are gone, each named once, in order.
    Stale {
        sender_paths: Vec<String>,
    },
    /// The file is there and cannot be read: never written over.
    Unreadable,
}

impl InstallationState {
    /// Whether the one thing a person can do is install rather than remove. Installing over a
    /// broken installation repairs it; a file nobody can read must not be written.
    pub fn wants_installing(&self) -> bool {
        matches!(
            self,
            Self::Absent | Self::Incomplete { .. } | Self::Stale { .. }
        )
    }
}

/// What a reading means. A sender that is gone comes first, because such an entry does not run
/// at all; missing hooks next; never having heard anything last, because writing the file
/// again cannot fix it.
pub fn installation_state(
    sender_paths: &BTreeMap<String, String>,
    hooks: &[&str],
    sender_exists: impl Fn(&str) -> bool,
    delivery: HookDelivery,
) -> InstallationState {
    if sender_paths.is_empty() {
        return InstallationState::Absent;
    }
    let gone: BTreeSet<&String> = sender_paths
        .values()
        .filter(|path| !sender_exists(path))
        .collect();
    if !gone.is_empty() {
        return InstallationState::Stale {
            sender_paths: gone.into_iter().cloned().collect(),
        };
    }
    let missing: Vec<String> = hooks
        .iter()
        .filter(|hook| !sender_paths.contains_key(**hook))
        .map(|hook| (*hook).to_owned())
        .collect();
    if !missing.is_empty() {
        return InstallationState::Incomplete { missing };
    }
    if delivery == HookDelivery::NothingSinceInstall {
        InstallationState::Unheard
    } else {
        InstallationState::Installed
    }
}

/// A configuration file that exists and cannot be read. Nothing is written over it: what it
/// holds cannot be stated, so what a write would destroy cannot be either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// The document in a hooks file's bytes; `None` for bytes when there is no file.
///
/// # Errors
///
/// `Unreadable` when the bytes are not JSON.
pub fn read_hooks_file(bytes: Option<&[u8]>) -> Result<Option<JsonValue>, Unreadable> {
    bytes
        .map(|bytes| serde_json::from_slice(without_byte_order_mark(bytes)).map_err(|_| Unreadable))
        .transpose()
}

/// Codex's `hooks.json`, read as only a file Codex itself would read: an object, whose
/// `hooks` is an object, in which every event the app asks for is a list. Anything else is
/// somebody's configuration in a shape the app does not understand, and is not written to.
///
/// # Errors
///
/// `Unreadable` when the bytes are not JSON or not in that shape.
pub fn read_codex_hooks_file(bytes: Option<&[u8]>) -> Result<Option<JsonValue>, Unreadable> {
    let Some(document) = read_hooks_file(bytes)? else {
        return Ok(None);
    };
    let root = document.as_object().ok_or(Unreadable)?;
    if let Some(events) = root.get("hooks") {
        let events = events.as_object().ok_or(Unreadable)?;
        for event in hooks(AgentSource::Codex) {
            if events
                .get(event)
                .is_some_and(|groups| !matches!(groups, JsonValue::Array(_)))
            {
                return Err(Unreadable);
            }
        }
    }
    Ok(Some(document))
}

/// What to do to Codex's `hooks.json`.
#[derive(Debug, Clone, PartialEq)]
pub enum HooksFileChange {
    /// The file already says it: nothing is written and nothing is copied.
    Unchanged,
    /// Write this. `back_up` says the file exists and is saved first: it is not the app's.
    Write { document: JsonValue, back_up: bool },
}

/// What a change to Codex's `hooks.json` writes, given the file's bytes (`None` when there is
/// none). A file that cannot be read is refused before anything is decided.
///
/// # Errors
///
/// `Unreadable` when the file is there and `read_codex_hooks_file` cannot read it.
pub fn change_codex_hooks(
    bytes: Option<&[u8]>,
    change: impl FnOnce(&JsonValue) -> JsonValue,
) -> Result<HooksFileChange, Unreadable> {
    let existing = read_codex_hooks_file(bytes)?;
    let back_up = existing.is_some();
    let existing = existing.unwrap_or_else(|| JsonValue::Object(BTreeMap::new()));
    let document = change(&existing);
    Ok(if document == existing {
        HooksFileChange::Unchanged
    } else {
        HooksFileChange::Write { document, back_up }
    })
}

/// The bytes of a configuration file the app writes, in the form `JSONEncoder` with
/// `.prettyPrinted` and `.sortedKeys` gives it: keys sorted, indented by two spaces, `" : "`
/// between a key and its value, `/` escaped, an empty container opened and closed on lines of
/// its own with an empty line between, and no newline at the end (Measured on macOS 27.2).
/// `None` when the document holds a number that is not finite.
pub fn configuration_file(document: &JsonValue) -> Option<Vec<u8>> {
    swift_pretty(document, SwiftWriter::Encoder)
}

/// Which Swift writer a file's bytes come from. Both indent, sort and lay out alike.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SwiftWriter {
    /// `JSONEncoder`: `/` escaped, a fraction in its shortest form.
    #[default]
    Encoder,
    /// `JSONSerialization` with `.withoutEscapingSlashes`: `/` as it is, and a fraction with
    /// seventeen significant digits, so `0.1` is written `0.10000000000000001` (Measured on
    /// macOS 27.2).
    Serialization,
}

pub(crate) fn swift_pretty(document: &impl Serialize, writer: SwiftWriter) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let formatter = SwiftPretty {
        writer,
        ..SwiftPretty::default()
    };
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    document.serialize(&mut serializer).ok()?;
    Some(bytes)
}

/// A fraction below `1e-4` as `JSONEncoder` writes it: the shortest digits that read back as the
/// same number, in exponent form with at least two digits, `1e-05`, `1.5e-07`, `5e-324`; serde
/// writes `0.00001` and `1e-7` (measured on macOS 27.2). Minus zero is `-0`, as Swift writes it.
fn small_fraction(value: f64) -> Option<String> {
    if value == 0.0 {
        return value.is_sign_negative().then(|| "-0".to_owned());
    }
    if value.abs() >= 1e-4 {
        return None;
    }
    let shortest = format!("{value:e}");
    let (mantissa, exponent) = shortest.split_once("e-")?;
    Some(format!("{mantissa}e-{exponent:0>2}"))
}

/// A fraction as C's `%.17g` writes it: seventeen significant digits without the trailing
/// zeros, in exponent form below `1e-4` and from `1e17` on.
fn seventeen_digits(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let scientific = format!("{value:.16e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..17).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!(
            "{}e{sign}{:02}",
            without_trailing_zeros(mantissa),
            exponent.unsigned_abs()
        );
    }
    let decimals = usize::try_from(16 - exponent).unwrap_or(0);
    without_trailing_zeros(&format!("{value:.decimals$}")).to_owned()
}

fn without_trailing_zeros(number: &str) -> &str {
    if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number
    }
}

/// The pretty form of the Swift writers.
#[derive(Default)]
struct SwiftPretty {
    depth: usize,
    has_value: bool,
    writer: SwiftWriter,
}

impl SwiftPretty {
    fn open<W: ?Sized + io::Write>(&mut self, writer: &mut W, bracket: &[u8]) -> io::Result<()> {
        self.depth += 1;
        self.has_value = false;
        writer.write_all(bracket)
    }

    fn close<W: ?Sized + io::Write>(&mut self, writer: &mut W, bracket: &[u8]) -> io::Result<()> {
        self.depth = self.depth.saturating_sub(1);
        writer.write_all(if self.has_value { b"\n" } else { b"\n\n" })?;
        self.indent(writer)?;
        writer.write_all(bracket)
    }

    fn next<W: ?Sized + io::Write>(&self, writer: &mut W, first: bool) -> io::Result<()> {
        writer.write_all(if first { b"\n" } else { b",\n" })?;
        self.indent(writer)
    }

    fn indent<W: ?Sized + io::Write>(&self, writer: &mut W) -> io::Result<()> {
        for _ in 0..self.depth {
            writer.write_all(b"  ")?;
        }
        Ok(())
    }
}

impl serde_json::ser::Formatter for SwiftPretty {
    fn begin_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.open(writer, b"[")
    }
    fn end_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.close(writer, b"]")
    }
    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.next(writer, first)
    }
    fn end_array_value<W: ?Sized + io::Write>(&mut self, _writer: &mut W) -> io::Result<()> {
        self.has_value = true;
        Ok(())
    }
    fn begin_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.open(writer, b"{")
    }
    fn end_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.close(writer, b"}")
    }
    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.next(writer, first)
    }
    fn begin_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b" : ")
    }
    fn end_object_value<W: ?Sized + io::Write>(&mut self, _writer: &mut W) -> io::Result<()> {
        self.has_value = true;
        Ok(())
    }
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        if self.writer == SwiftWriter::Serialization {
            return writer.write_all(seventeen_digits(value).as_bytes());
        }
        if let Some(small) = small_fraction(value) {
            return writer.write_all(small.as_bytes());
        }
        serde_json::ser::CompactFormatter.write_f64(writer, value)
    }
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        if self.writer == SwiftWriter::Serialization {
            return writer.write_all(fragment.as_bytes());
        }
        let mut pieces = fragment.split('/');
        if let Some(first) = pieces.next() {
            writer.write_all(first.as_bytes())?;
        }
        for piece in pieces {
            writer.write_all(br"\/")?;
            writer.write_all(piece.as_bytes())?;
        }
        Ok(())
    }
}

/// The name of the copy of a file the app is about to change and does not own:
/// `<name>.agentwatch-backup-<moment>`, the moment in UTC with `-` for `:`, and `-<attempt>`
/// from the second attempt on, for when a copy of that second exists. `None` for a moment
/// whose year has more than four digits.
pub fn backup_name(file_name: &str, at: Moment, attempt: u32) -> Option<String> {
    let stamp = utc_stamp(at)?;
    Some(if attempt <= 1 {
        format!("{file_name}.agentwatch-backup-{stamp}")
    } else {
        format!("{file_name}.agentwatch-backup-{stamp}-{attempt}")
    })
}

/// `2026-12-07T02-27-29Z`: the moment rounded to the nearest millisecond, a tie going up, and
/// then the whole second that falls in — which is what `ISO8601DateFormatter` writes, so
/// `…29.9995` is already `…30`.
pub(crate) fn utc_stamp(at: Moment) -> Option<String> {
    const DAY: i64 = 86_400;
    let milliseconds = at
        .unix_nanoseconds()
        .saturating_add(500_000)
        .div_euclid(1_000_000);
    let seconds = milliseconds.div_euclid(1000);
    let (days, second_of_day) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
    let (year, month, day) = crate::calendar::civil_from_days(days);
    (0..=9999).contains(&year).then(|| {
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}-{:02}-{:02}Z",
            second_of_day / 3600,
            second_of_day % 3600 / 60,
            second_of_day % 60
        )
    })
}

/// The steps of the setup guide. Navigation only: whether hooks are installed and whether an
/// event arrived are facts their owners hand in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetupStep {
    Choose,
    Connect,
    Verify,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupJourney {
    step: SetupStep,
    source: Option<AgentSource>,
}

impl Default for SetupJourney {
    fn default() -> Self {
        Self::new()
    }
}

impl SetupJourney {
    pub const fn new() -> Self {
        Self {
            step: SetupStep::Choose,
            source: None,
        }
    }

    /// A guide where a shell that asks through the bridge left it, or `None` for a step past
    /// choosing with no agent chosen, which no guide reaches.
    pub const fn at(step: SetupStep, source: Option<AgentSource>) -> Option<Self> {
        if source.is_none() && !matches!(step, SetupStep::Choose) {
            return None;
        }
        Some(Self { step, source })
    }

    pub const fn step(&self) -> SetupStep {
        self.step
    }

    pub const fn source(&self) -> Option<AgentSource> {
        self.source
    }

    pub fn choose(&mut self, source: AgentSource) {
        self.source = Some(source);
        self.step = SetupStep::Connect;
    }

    /// On to verification, only from connecting an agent whose hooks are all there.
    pub fn continue_to_verification(&mut self, hooks: &InstallationState) {
        if self.source.is_some()
            && self.step == SetupStep::Connect
            && matches!(
                hooks,
                InstallationState::Installed | InstallationState::Unheard
            )
        {
            self.step = SetupStep::Verify;
        }
    }

    /// Ready only while the hooks are whole and an event has arrived; back to verifying when
    /// either stops being so.
    pub fn observe(&mut self, hooks: &InstallationState, received_event: bool) {
        if matches!(self.step, SetupStep::Verify | SetupStep::Ready) {
            self.step = if *hooks == InstallationState::Installed && received_event {
                SetupStep::Ready
            } else {
                SetupStep::Verify
            };
        }
    }

    pub fn back(&mut self) {
        self.step = match self.step {
            SetupStep::Choose | SetupStep::Connect => SetupStep::Choose,
            SetupStep::Verify | SetupStep::Ready => SetupStep::Connect,
        };
    }
}
