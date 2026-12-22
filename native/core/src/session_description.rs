//! What a session says about itself in its own files, as the hook sender reads it: the twin of
//! `SessionDescriptionResolver` in Swift.
//!
//! The hook process holds the raw `session_id`, `cwd` and `transcript_path`; all three are
//! redacted before anything reaches the app, so only what is read out of them travels, and of
//! the working directory only its last component (ADR-0001).
//!
//! This crate opens no file: the caller hands in `TitleFiles`, which reads the end or the start
//! of a file by its path. Every step is fail-open. The shapes read here are undocumented internals
//! of Claude Code and Codex, so a missing file or an unfamiliar layout is "not known", never an
//! error.

use std::collections::BTreeMap;

use crate::capture::label_for_raw_identifier;
use crate::json::JsonValue;
use crate::process::PathSpelling;
use crate::text::trimmed;
use crate::wire::{AgentSource, SessionDescription};

/// How much of the end of a Claude transcript is read for its name and branch. Claude rewrites
/// these records on most turns; measured across eight transcripts, the last title sat between
/// 0.5 KB and 30 KB from the end, and a window of 64 KB would have lost it behind one large tool
/// result.
pub const TRANSCRIPT_TAIL_BYTE_COUNT: usize = 256 * 1024;

/// The whole of Codex's thread index: membership in it admits a session, so an old record that
/// a shorter read overlooked would hide a session a person has.
pub const CODEX_INDEX_BYTE_COUNT: usize = usize::MAX;

/// How much of the start of a Codex transcript is read for its first record. Measured on Codex
/// 0.162.0-alpha.2: `session_meta` carries the instructions the thread started with, 23 KB on
/// the machine measured, and a window that ends before its line break reads as a record not yet
/// written.
pub const CODEX_SESSION_META_BYTE_COUNT: usize = 64 * 1024;

/// The file reads the rules need: at most so many bytes from the end of a file, or from its
/// start, by its path. `None` when the file cannot be read.
pub struct TitleFiles<'a> {
    pub read_tail: &'a dyn Fn(&str, usize) -> Option<Vec<u8>>,
    pub read_head: &'a dyn Fn(&str, usize) -> Option<Vec<u8>>,
}

/// Whether a Codex hook is about a thread a person started, and what it is called. The name is
/// separate because a thread can be admitted before it is named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexSessionResolution {
    pub is_admitted: bool,
    /// A `codex exec` run: its row is `SessionClientKind::Headless`.
    pub is_headless_run: bool,
    pub description: Option<SessionDescription>,
}

/// Who started a Codex thread a person is behind, as its transcript's first record says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexThreadStarter {
    /// In a window: the terminal or the desktop application.
    Person,
    /// `codex exec`, measured on Codex 0.153.4 to say `source: "exec"` and
    /// `originator: "codex_exec"` with `thread_source` still `user`. None of these enters the
    /// index.
    HeadlessRun,
}

/// What the session is called, which project it works in and on which branch, or `None` when
/// nothing is known. `spelling` is how the system writes the working directory's path.
pub fn resolve(
    source: AgentSource,
    payload: &JsonValue,
    codex_index_path: &str,
    files: &TitleFiles,
    spelling: PathSpelling,
) -> Option<SessionDescription> {
    let described = match source {
        AgentSource::Claude => claude_description(payload, files),
        AgentSource::Codex => {
            resolve_codex_session(payload, codex_index_path, files, spelling).description
        }
    };
    let description = SessionDescription {
        // The working directory is in the payload of both agents: its name costs no read.
        project_name: string("cwd", payload).and_then(|path| project_name(path, spelling)),
        ..described.unwrap_or_default()
    };
    (!description.is_empty()).then_some(description)
}

/// The Codex reads behind both facts the sender needs: a name when there is one, and whether a
/// person started the thread at all.
///
/// The latter is not the same as being in `session_index.jsonl`. Measured on Codex
/// 0.162.0-alpha.2: ChatGPT.app writes a thread there only once it is named, seconds into its
/// first turn, after that turn's first hooks. Its transcript opens with a record saying who
/// started it, so a thread the index does not name is admitted when that record says a person
/// did. The session ChatGPT.app runs to name a thread has no transcript and never enters the
/// index, so it stays out. A `codex exec` run is admitted as a headless one.
pub fn resolve_codex_session(
    payload: &JsonValue,
    index_path: &str,
    files: &TitleFiles,
    spelling: PathSpelling,
) -> CodexSessionResolution {
    let Some(session_id) = string("session_id", payload) else {
        return CodexSessionResolution::default();
    };
    let project_name = string("cwd", payload).and_then(|path| project_name(path, spelling));

    if let Some(index) = (files.read_tail)(index_path, CODEX_INDEX_BYTE_COUNT)
        && let Some(entry) = codex_index_entry(session_id, &index)
    {
        return CodexSessionResolution {
            is_admitted: true,
            is_headless_run: false,
            description: Some(SessionDescription {
                title: entry.thread_name,
                project_name,
                git_branch: None,
            }),
        };
    }
    let Some(starter) = string("transcript_path", payload)
        .and_then(|transcript| codex_thread_starter(transcript, files))
    else {
        return CodexSessionResolution::default();
    };
    CodexSessionResolution {
        is_admitted: true,
        is_headless_run: starter == CodexThreadStarter::HeadlessRun,
        description: Some(SessionDescription {
            title: None,
            project_name,
            git_branch: None,
        }),
    }
}

/// How the transcript's `session_meta` says the thread started, when a person is behind it.
///
/// Anything short of that answers `None`: a file not there yet, a first record still being
/// written, an older Codex whose record has no `thread_source`. Each leaves the session to the
/// index alone, so a failure here can delay a row, never add one.
pub fn codex_thread_starter(
    transcript_path: &str,
    files: &TitleFiles,
) -> Option<CodexThreadStarter> {
    let head = (files.read_head)(transcript_path, CODEX_SESSION_META_BYTE_COUNT)?;
    let newline = head.iter().position(|byte| *byte == b'\n')?;
    let record = serde_json::from_slice::<JsonValue>(head.get(..newline)?).ok()?;
    let fields = record.as_object()?;
    if field_str(fields, "type") != Some("session_meta") {
        return None;
    }
    let meta = fields.get("payload")?.as_object()?;
    // Subagents say `subagent`, the reviewer of approval requests `guardian_review`.
    if field_str(meta, "thread_source") != Some("user") {
        return None;
    }
    Some(if field_str(meta, "source") == Some("exec") {
        CodexThreadStarter::HeadlessRun
    } else {
        CodexThreadStarter::Person
    })
}

/// The working directory's own name; the path that leads to it never leaves the hook process.
/// The root `/`, and an empty path, have none; a Windows drive's root is named by its drive.
pub fn project_name(path: &str, spelling: PathSpelling) -> Option<String> {
    let separates =
        |character: char| character == '/' || (spelling.backslash_separates && character == '\\');
    let name = path.trim_end_matches(separates).rsplit(separates).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name and branch Claude wrote into the end of its transcript.
fn claude_description(payload: &JsonValue, files: &TitleFiles) -> Option<SessionDescription> {
    let transcript = string("transcript_path", payload)?;
    let tail = (files.read_tail)(transcript, TRANSCRIPT_TAIL_BYTE_COUNT)?;
    Some(claude_description_in_transcript_tail(&tail))
}

/// The session's name and branch in the end of a Claude transcript. The name a person gave
/// outranks Claude's own; of each, the newest record counts. The backward pass stops once it
/// has both.
pub fn claude_description_in_transcript_tail(tail: &[u8]) -> SessionDescription {
    let text = String::from_utf8_lossy(tail);
    let lines = lines_newest_first(&text);
    let mut title = custom_title(&lines);
    let mut branch = None;

    for fields in lines.iter().filter_map(|line| object_in_line(line)) {
        if title.is_none()
            && field_str(&fields, "type") == Some("ai-title")
            && let Some(value) = field_str(&fields, "aiTitle")
        {
            title = Some(value.to_owned());
        }
        if branch.is_none()
            && let Some(value) = field_str(&fields, "gitBranch").filter(|value| !value.is_empty())
        {
            branch = Some(value.to_owned());
        }
        if title.is_some() && branch.is_some() {
            break;
        }
    }
    SessionDescription {
        title,
        project_name: None,
        git_branch: branch,
    }
}

/// The name a person gave the session with `/rename` or `claude --name`. Only the newest record
/// counts: an empty one is how a name is taken back. Lines are matched as text before any is
/// decoded, as Claude Code finds this record itself, so a session nobody named costs no decode.
fn custom_title(lines: &[&str]) -> Option<String> {
    let newest = lines
        .iter()
        .filter(|line| line.contains(r#""custom-title""#))
        .filter_map(|line| object_in_line(line))
        .find(|fields| field_str(fields, "type") == Some("custom-title"))?;
    let name = field_str(&newest, "customTitle")?;
    (!trimmed(name).is_empty()).then(|| name.to_owned())
}

/// A thread's line in Codex's index, which carries no branch: a thread not named yet has one.
struct CodexIndexEntry {
    thread_name: Option<String>,
}

/// The thread's entry in Codex's index, or `None` when the index has none. A later line
/// supersedes an earlier one.
fn codex_index_entry(session_id: &str, index: &[u8]) -> Option<CodexIndexEntry> {
    let text = String::from_utf8_lossy(index);
    lines_newest_first(&text)
        .iter()
        .filter_map(|line| object_in_line(line))
        .find(|fields| field_str(fields, "id") == Some(session_id))
        .map(|fields| CodexIndexEntry {
            thread_name: field_str(&fields, "thread_name").map(str::to_owned),
        })
}

/// The name a Codex thread goes by in `index`, the whole of `session_index.jsonl`, found by the
/// session's label. The app never holds a raw identifier, so every line's is put through the
/// label's hash and compared, as `transcript_locator` does with file names.
///
/// A thread is written again when it is renamed, and the name it started with stays in the file
/// above the real one: the last line that names it is the answer. A line that says no name takes
/// none away, and one that does not read is passed over.
pub fn codex_thread_name(session_label: &str, index: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(index);
    lines_newest_first(&text)
        .iter()
        .filter_map(|line| object_in_line(line))
        .filter(|fields| {
            field_str(fields, "id").is_some_and(|id| label_for_raw_identifier(id) == session_label)
        })
        .find_map(|fields| field_str(&fields, "thread_name").map(str::to_owned))
}

/// The lines of a JSON-lines text, newest first, the empty ones left out. A tail can begin in
/// the middle of a character or a line: the bytes are decoded leniently, and an unreadable line is
/// skipped rather than taken for the end.
fn lines_newest_first(text: &str) -> Vec<&str> {
    text.split('\n')
        .filter(|line| !line.is_empty())
        .rev()
        .collect()
}

fn object_in_line(line: &str) -> Option<BTreeMap<String, JsonValue>> {
    match serde_json::from_str::<JsonValue>(line).ok()? {
        JsonValue::Object(fields) => Some(fields),
        _ => None,
    }
}

fn field_str<'a>(fields: &'a BTreeMap<String, JsonValue>, key: &str) -> Option<&'a str> {
    fields.get(key).and_then(JsonValue::as_str)
}

fn string<'p>(key: &str, payload: &'p JsonValue) -> Option<&'p str> {
    payload
        .as_object()
        .and_then(|fields| field_str(fields, key))
}
