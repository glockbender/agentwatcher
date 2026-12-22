//! Where a chat in a desktop client can be opened from the projects overview: the twin of
//! `ProjectSessionLookup` in Swift, for Claude Desktop and Codex Desktop. Which rows are
//! candidates and which link a record or a transcript gives are the core's
//! (`working_copies::is_project_candidate`, `desktop_session_link`); this reads Claude Code's
//! record of the process and the head of the Codex thread's transcript.
//!
//! One difference from macOS, because Windows does not answer: a Claude chat's working folder
//! comes from Claude Code's record, its `cwd` (`ClaudeSessionRecord::desktop_folder`), by the
//! owner's decision of 14 December 2026. Swift asks the system for the folder of the chat's
//! process; Windows gives another process's folder only from that process's memory, which ADR-0040
//! does not read. A record with no absolute folder leaves a cleanup that needs it undecided, as
//! Swift has it for any folder it cannot learn.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use agent_watch_core::agent_folders::transcript_root_name;
use agent_watch_core::desktop_session_link::{self, claude_for_record};
use agent_watch_core::process::{ClaudeSessionRecord, ClaudeSessionStatus};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::session_description::CODEX_SESSION_META_BYTE_COUNT;
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::working_copies::{codex_working_directory, is_project_candidate};

use crate::transcript_files::{find_each, head, is_regular};

/// Evidence for a chat a desktop client can open now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSessionLocation {
    pub link: String,
    /// The folder the chat works in, as its record or its transcript names it.
    pub directory: Option<PathBuf>,
}

/// Where the desktop clients' chats are looked for: every folder of each agent, and whether the
/// settings let a transcript be opened. A thread's link needs only its transcript's name.
#[derive(Debug, Clone, Copy)]
pub struct ChatFolders<'a> {
    pub claude: &'a [PathBuf],
    pub codex: &'a [PathBuf],
    pub reads_transcripts: bool,
}

/// Claude Code's record of a live process, as `ClaudeSessionRegistry` reads it: the file named
/// after the process in a `sessions` folder of one of `claude_folders` — never a listing of the
/// folder — naming that process, with a start the system agrees with.
pub fn record_of_live_process(
    claude_folders: &[PathBuf],
    process_id: i32,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ClaudeSessionRecord> {
    claude_folders
        .iter()
        .find_map(|folder| record_in(folder, process_id, start_time))
}

/// What Claude Code's record of process `process_id` says the session is doing, by `record_among`;
/// nothing when it does not read. A record a dead process left alone is older than the dialog it
/// would answer for, and the engine passes it over (`SessionStateEngine::apply_status`).
pub fn status_of_process(
    claude_folders: &[PathBuf],
    process_id: i32,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ClaudeSessionStatus> {
    let (_, bytes) = record_among(claude_folders, process_id, start_time)?;
    ClaudeSessionStatus::from_session_record(&bytes)
}

/// The file of process `process_id` and the one of `claude_folders` it is in. A process that died
/// leaves its file, and Windows soon gives its number to another: where several folders have the
/// file, the live process's own is taken. One file alone is not checked against the system.
pub(crate) fn record_among<'a>(
    claude_folders: &'a [PathBuf],
    process_id: i32,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<(&'a PathBuf, Vec<u8>)> {
    let mut found: Vec<_> = claude_folders
        .iter()
        .filter_map(|folder| {
            let bytes = std::fs::read(record_file(folder, process_id)).ok()?;
            Some((folder, bytes))
        })
        .collect();
    let live = if found.len() > 1 {
        let started = start_time(process_id);
        found
            .iter()
            .position(|(_, bytes)| ClaudeSessionRecord::live(bytes, process_id, started).is_some())
    } else {
        None
    };
    (!found.is_empty()).then(|| found.swap_remove(live.unwrap_or(0)))
}

/// Where Claude Code keeps its record of a process in one of its folders.
fn record_file(folder: &Path, process_id: i32) -> PathBuf {
    folder
        .join(ClaudeSessionRecord::FOLDER)
        .join(ClaudeSessionRecord::file_name(process_id))
}

fn record_in(
    folder: &Path,
    process_id: i32,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ClaudeSessionRecord> {
    let bytes = std::fs::read(record_file(folder, process_id)).ok()?;
    ClaudeSessionRecord::live(&bytes, process_id, start_time(process_id))
}

/// The locations of the rows that may be open chats in a desktop client, by row identifier. An
/// archived thread has none: its transcript has left the folder searched here.
pub fn locations(
    sessions: &[SessionSnapshot],
    folders: ChatFolders<'_>,
    start_time: &impl Fn(i32) -> Option<Moment>,
    cancelled: &AtomicBool,
) -> BTreeMap<String, ProjectSessionLocation> {
    let candidates = || {
        sessions
            .iter()
            .filter(|session| is_project_candidate(session))
    };
    let threads: BTreeSet<String> = candidates()
        .filter(|session| session.source() == AgentSource::Codex)
        .map(|session| session.transcript_label().to_owned())
        .collect();
    let transcripts = if threads.is_empty() {
        BTreeMap::new()
    } else {
        let roots: Vec<PathBuf> = folders
            .codex
            .iter()
            .map(|folder| folder.join(transcript_root_name(AgentSource::Codex)))
            .collect();
        find_each(&threads, AgentSource::Codex, &roots, cancelled)
    };
    candidates()
        .filter_map(|session| {
            let location = match session.source() {
                AgentSource::Claude => claude_location(session, folders.claude, start_time),
                AgentSource::Codex => codex_location(
                    session,
                    transcripts.get(session.transcript_label())?,
                    folders.reads_transcripts,
                ),
            }?;
            Some((session.id().to_owned(), location))
        })
        .collect()
}

fn claude_location(
    session: &SessionSnapshot,
    claude_folders: &[PathBuf],
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ProjectSessionLocation> {
    let record = record_of_live_process(claude_folders, session.agent_process_id?, start_time)?;
    let link = claude_for_record(&record, session.transcript_label())?;
    let directory = record
        .desktop_folder(|path| Path::new(path).is_absolute())
        .map(PathBuf::from);
    Some(ProjectSessionLocation { link, directory })
}

fn codex_location(
    session: &SessionSnapshot,
    transcript: &Path,
    reads_transcripts: bool,
) -> Option<ProjectSessionLocation> {
    if !is_regular(transcript) {
        return None;
    }
    let link = codex_link(session, transcript)?;
    let directory = reads_transcripts
        .then(|| head(transcript, CODEX_SESSION_META_BYTE_COUNT))
        .flatten()
        .and_then(|head| {
            codex_working_directory(&head, session.transcript_label(), |path| {
                Path::new(path).is_absolute()
            })
        })
        .map(PathBuf::from);
    Some(ProjectSessionLocation { link, directory })
}

/// Codex Desktop's link to the thread `transcript` is named after, when that is this row's.
pub fn codex_link(session: &SessionSnapshot, transcript: &Path) -> Option<String> {
    desktop_session_link::codex(
        transcript.file_stem()?.to_str()?,
        session.transcript_label(),
    )
}
