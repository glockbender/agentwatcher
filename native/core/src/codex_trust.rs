//! Having Codex trust Agent Watch's own hooks, after a person said so (ADR-0067).
//!
//! Codex runs a hook only once it is trusted, and keeps that trust in its own configuration.
//! Nothing here writes that file or works out a hash: Codex's `app-server` lists the hooks with
//! the hash it gave each of them, and writes the trust itself when asked to, as its own `/hooks`
//! screen does. This module holds what is said to that server, which of the listed hooks are
//! ours, and the words around the question. Starting the program, its time limit and comparing
//! two paths are the caller's.
//!
//! The server speaks one JSON object a line.
//! Measured on Codex 0.180.0-alpha.5, 0.174.0-alpha.17: `hooks/list` answers with every hook that applies in a folder,
//! `config/batchWrite` with `upsert` adds to the table and leaves its other entries, and the
//! rest of the file with its comments, as they were.

use serde_json::{Value, json};

use crate::agent_install::{HookCommandForm, hook_command, hook_events};
use crate::foreign_json;
use crate::git_hook_profile::codex_windows_hook_command;
use crate::wire::AgentSource;

/// The words Codex is started with to be asked.
pub const ARGUMENTS: [&str; 1] = ["app-server"];

/// The press on the Tooling and Git Protection pages, and what it says it does.
pub const TRUST_TITLE: &str = "Trust in Codex\u{2026}";
pub const TRUST_HINT: &str =
    "Codex skips a new hook until it is trusted. Lists the hooks first and asks you.";
pub const QUESTION: &str = "Let Codex run Agent Watch\u{2019}s hooks?";
pub const CONFIRM: &str = "Trust Hooks";
/// What a row says once Codex answered that it trusts them.
pub const TRUSTED: &str = "Codex trusts these hooks. Start a new Codex session so that they run.";
/// What stays possible when asking Codex failed.
const BY_HAND: &str = "You can trust the hooks in Codex itself: Settings \u{2192} Hooks or /hooks.";

/// What a hook of ours is for, in the words of the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    Reporting,
    GitProtection,
}

/// A hook this copy of the app writes into Codex's file, letter for letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnHook {
    pub event: &'static str,
    pub command: String,
    pub purpose: Purpose,
}

/// Every hook that reports a session, as the installer writes it for `sender_path`.
pub fn reporting_hooks(sender_path: &str, form: HookCommandForm) -> Vec<OwnHook> {
    hook_events(AgentSource::Codex)
        .iter()
        .map(|event| OwnHook {
            event: event.name(),
            command: hook_command(AgentSource::Codex, sender_path, event.name(), form),
            purpose: Purpose::Reporting,
        })
        .collect()
}

/// Git protection's hook, by the whole command its writer puts into the profile.
pub const fn git_hook(command: String) -> OwnHook {
    OwnHook {
        event: "PreToolUse",
        command,
        purpose: Purpose::GitProtection,
    }
}

/// Git protection's hook on Windows, as its writer writes it for `executor_path`.
pub fn windows_git_hook(executor_path: &str) -> OwnHook {
    git_hook(codex_windows_hook_command(executor_path))
}

/// A hook of ours as Codex lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedHook {
    /// Codex's own name for the hook: its file, event, group and place in the group.
    pub key: String,
    /// The hash Codex gave what stands there now, and trusts when told to.
    pub hash: String,
    pub event: &'static str,
    pub command: String,
    pub purpose: Purpose,
    pub is_trusted: bool,
    /// Off when a person turned the hook off in Codex. Trust does not turn it on, so it is
    /// neither asked about nor waited for.
    pub is_enabled: bool,
}

impl ListedHook {
    const fn wants_trust(&self) -> bool {
        self.is_enabled && !self.is_trusted
    }
}

/// Why Codex could not be asked, or did not do as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustProblem {
    NoProgram,
    DidNotStart(String),
    NoAnswer,
    Refused(String),
    UnknownAnswer,
    NoneListed,
    /// The hooks are not the ones the person was shown. Nothing was trusted.
    Changed,
    StillNotTrusted(Vec<String>),
    /// A person turned these off in Codex. Trust does not turn a hook on.
    TurnedOff(Vec<String>),
}

impl TrustProblem {
    pub fn text(&self) -> String {
        let what = match self {
            Self::NoProgram => "Codex was not found on this computer.".to_owned(),
            Self::DidNotStart(error) => format!("Codex did not start: {error}."),
            Self::NoAnswer => "Codex did not answer.".to_owned(),
            Self::Refused(error) => format!("Codex refused: {error}."),
            Self::UnknownAnswer => {
                "This version of Codex answers in a way Agent Watch does not know.".to_owned()
            }
            Self::NoneListed => {
                "Codex lists no such hooks of this copy of Agent Watch in this folder. Remove \
                 them and install them again."
                    .to_owned()
            }
            Self::Changed => {
                "The hooks changed since they were shown, so nothing was trusted. Try again."
                    .to_owned()
            }
            Self::StillNotTrusted(events) => {
                format!("Codex still does not trust: {}.", events.join(", "))
            }
            Self::TurnedOff(events) => {
                return format!(
                    "These hooks are turned off in Codex, so it does not run them: {}. Turn them \
                     on in Codex: Settings \u{2192} Hooks or /hooks.",
                    events.join(", ")
                );
            }
        };
        format!("{what} {BY_HAND}")
    }
}

/// What the server answered to one request, for `our_hooks` to read.
pub type Answer = Value;

fn line(message: &Value) -> Vec<u8> {
    let mut bytes = message.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}

/// The first request, which Codex needs before it answers anything else.
pub fn initialize_request(id: u32) -> Vec<u8> {
    line(&json!({
        "id": id,
        "method": "initialize",
        "params": { "clientInfo": { "name": "agent-watch", "version": "1" } },
    }))
}

/// What follows its answer; nothing answers this one.
pub fn initialized_notice() -> Vec<u8> {
    line(&json!({ "method": "initialized" }))
}

/// Asks for every hook that applies in `folder`.
pub fn list_request(id: u32, folder: &str) -> Vec<u8> {
    line(&json!({ "id": id, "method": "hooks/list", "params": { "cwds": [folder] } }))
}

/// Asks Codex to write into its configuration that it trusts these hooks as they stand.
pub fn trust_request(id: u32, hooks: &[ListedHook]) -> Vec<u8> {
    let value: serde_json::Map<String, Value> = hooks
        .iter()
        .map(|hook| (hook.key.clone(), json!({ "trusted_hash": hook.hash })))
        .collect();
    line(&json!({
        "id": id,
        "method": "config/batchWrite",
        "params": {
            "edits": [{ "keyPath": "hooks.state", "value": value, "mergeStrategy": "upsert" }],
            "reloadUserConfig": true,
        },
    }))
}

/// What a line of the server's says to the request `id`: `None` for a notice, an answer to
/// another request and a line that is not JSON.
pub fn answer(line: &[u8], id: u32) -> Option<Result<Answer, TrustProblem>> {
    let message = foreign_json::object(line)?;
    if message.get("id")?.as_u64()? != u64::from(id) {
        return None;
    }
    if let Some(error) = message.get("error") {
        let said = foreign_json::as_str(error.get("message"))
            .map_or_else(|| error.to_string(), str::to_owned);
        return Some(Err(TrustProblem::Refused(said)));
    }
    Some(Ok(message.get("result").cloned().unwrap_or(Value::Null)))
}

/// The files the hooks of an answer to `hooks/list` stand in, for a caller that says beforehand
/// which of them is the folder's own.
pub fn listed_files(listing: &Answer) -> Vec<String> {
    let mut files: Vec<String> = foreign_json::as_objects(listing.get("data"))
        .unwrap_or_default()
        .iter()
        .flat_map(|folder| foreign_json::as_objects(folder.get("hooks")).unwrap_or_default())
        .filter_map(|hook| foreign_json::as_str(hook.get("sourcePath")).map(str::to_owned))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// The hooks among an answer to `hooks/list` that are `own` and stand in the file
/// `is_the_file` names; nobody else's, whatever it is called.
///
/// A hook is ours only when its command is letter for letter one this copy writes for that
/// event: a command that merely looks like ours runs somebody else's program, and trusting it
/// would let that run without a question.
///
/// # Errors
///
/// `UnknownAnswer` when the answer has another shape, a hook of ours without a key or a hash
/// included, and `NoneListed` when none of the hooks is ours.
pub fn our_hooks(
    listing: &Answer,
    own: &[OwnHook],
    is_the_file: impl Fn(&str) -> bool,
) -> Result<Vec<ListedHook>, TrustProblem> {
    let folders =
        foreign_json::as_objects(listing.get("data")).ok_or(TrustProblem::UnknownAnswer)?;
    let mut found: Vec<ListedHook> = Vec::new();
    for folder in folders {
        let hooks =
            foreign_json::as_objects(folder.get("hooks")).ok_or(TrustProblem::UnknownAnswer)?;
        for hook in hooks {
            let text = |name: &str| foreign_json::as_str(hook.get(name));
            let Some(ours) = own.iter().find(|ours| {
                text("command") == Some(ours.command.as_str())
                    && text("eventName").is_some_and(|event| is_event(event, ours.event))
            }) else {
                continue;
            };
            if text("source") != Some("user") || !text("sourcePath").is_some_and(&is_the_file) {
                continue;
            }
            let (Some(key), Some(hash), Some(status)) =
                (text("key"), text("currentHash"), text("trustStatus"))
            else {
                return Err(TrustProblem::UnknownAnswer);
            };
            if found.iter().any(|known| known.key == key) {
                continue;
            }
            found.push(ListedHook {
                key: key.to_owned(),
                hash: hash.to_owned(),
                event: ours.event,
                command: ours.command.clone(),
                purpose: ours.purpose,
                is_trusted: status == "trusted",
                is_enabled: foreign_json::as_bool(hook.get("enabled")).unwrap_or(true),
            });
        }
    }
    if found.is_empty() {
        return Err(TrustProblem::NoneListed);
    }
    Ok(found)
}

/// Codex lists `preToolUse` where its file says `PreToolUse`.
fn is_event(listed: &str, written: &str) -> bool {
    let mut listed = listed.chars();
    let mut written = written.chars();
    let first = |letter: Option<char>| letter.map(|letter| letter.to_ascii_lowercase());
    first(listed.next()) == first(written.next()) && listed.eq(written)
}

/// The hooks a person is asked about: those Codex would run once it trusts them.
pub fn waiting_for_trust(hooks: &[ListedHook]) -> Vec<ListedHook> {
    hooks
        .iter()
        .filter(|hook| hook.wants_trust())
        .cloned()
        .collect()
}

/// What of a fresh listing may be trusted, given the hooks the person was shown.
///
/// # Errors
///
/// `Changed` when a hook that waits for trust now is not one of those shown, or its hash is
/// another: Codex would run something nobody saw.
pub fn still_the_shown_ones(
    now: &[ListedHook],
    shown: &[ListedHook],
) -> Result<Vec<ListedHook>, TrustProblem> {
    let waiting = waiting_for_trust(now);
    let all_seen = waiting.iter().all(|hook| {
        shown
            .iter()
            .any(|seen| seen.key == hook.key && seen.hash == hook.hash)
    });
    if all_seen {
        Ok(waiting)
    } else {
        Err(TrustProblem::Changed)
    }
}

/// Whether Codex trusts them all and runs them, from a listing taken when nothing waits for a
/// person's yes.
///
/// # Errors
///
/// `StillNotTrusted` with the events of those it does not trust, `TurnedOff` with those a person
/// turned off there.
pub fn check_trusted(after: &[ListedHook]) -> Result<(), TrustProblem> {
    let events = |which: fn(&ListedHook) -> bool| -> Vec<String> {
        let chosen = after.iter().filter(|hook| which(hook));
        chosen.map(|hook| hook.event.to_owned()).collect()
    };
    let left = events(ListedHook::wants_trust);
    if !left.is_empty() {
        return Err(TrustProblem::StillNotTrusted(left));
    }
    let off = events(|hook| !hook.is_enabled);
    if off.is_empty() {
        Ok(())
    } else {
        Err(TrustProblem::TurnedOff(off))
    }
}

/// What Codex's first answer comes to, for the row a person pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looked {
    /// These wait for a person's yes: they are shown before anything is trusted.
    Ask(Vec<ListedHook>),
    /// Codex trusts and runs all it listed; nothing is asked.
    Trusted,
    Failed(TrustProblem),
}

/// `listed` holds every hook of ours in the folder, while the row speaks only of those for
/// `purpose`: its own may be another copy's, or gone, and a yes to the rest is not about them.
pub fn looked(listed: &[ListedHook], purpose: Purpose) -> Looked {
    if listed.iter().all(|hook| hook.purpose != purpose) {
        return Looked::Failed(TrustProblem::NoneListed);
    }
    let waiting = waiting_for_trust(listed);
    if !waiting.is_empty() {
        return Looked::Ask(waiting);
    }
    match check_trusted(listed) {
        Ok(()) => Looked::Trusted,
        Err(problem) => Looked::Failed(problem),
    }
}

/// What the question says: which hooks, what they are for, which program they start, and in
/// which file they stand.
pub fn question_text(hooks: &[ListedHook], sender: &str, executor: &str, file: &str) -> String {
    let mut paragraphs = Vec::new();
    for (purpose, what, program) in [
        (
            Purpose::Reporting,
            "Report the session to the widget",
            sender,
        ),
        (Purpose::GitProtection, "Checks Git commands", executor),
    ] {
        let events: Vec<&str> = hooks
            .iter()
            .filter(|hook| hook.purpose == purpose)
            .map(|hook| hook.event)
            .collect();
        if !events.is_empty() {
            paragraphs.push(format!("{what}: {}.\n{program}", events.join(", ")));
        }
    }
    paragraphs.push(format!(
        "Codex marks them as trusted in its own settings, as its /hooks screen does, and then \
         runs them without asking. Other hooks in {file} stay as they are."
    ));
    paragraphs.join("\n\n")
}

/// Where asking Codex about one folder stands, for the row that offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustOffer {
    /// Codex can be asked.
    Ask,
    /// It is being asked now.
    Asking,
    /// It answered that it trusts them.
    Trusted,
    /// Its program was not found: the row keeps its words about trusting by hand.
    Unavailable,
}
