//! Where a chat in a desktop client can be opened from the projects overview: the twin of
//! `ProjectSessionLookup` in Swift, for Claude Desktop. Which rows are candidates and which link a
//! record gives are the core's (`working_copies::is_project_candidate`,
//! `desktop_session_link::claude_for_record`); this reads Claude Code's record of the process.
//!
//! Two differences from macOS, both because Windows does not answer:
//! - A chat's working folder comes from Claude Code's record, its `cwd`
//!   (`ClaudeSessionRecord::desktop_folder`), by the owner's decision of 14 December 2026. Swift
//!   asks the system for the folder of the chat's process; Windows gives another process's folder
//!   only from that process's memory, which ADR-0040 does not read. A record with no absolute
//!   folder leaves a cleanup that needs it undecided, as Swift has it for any folder it cannot
//!   learn.
//! - Codex Desktop has no location. Its rows are not recognised as desktop rows on Windows
//!   (`docs/windows-findings.md`), and where its transcripts lie there is not measured.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agent_watch_core::desktop_session_link::claude_for_record;
use agent_watch_core::process::{ClaudeSessionRecord, ClaudeSessionStatus};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::working_copies::is_project_candidate;

/// Evidence for a chat a desktop client can open now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSessionLocation {
    pub link: String,
    /// The folder the chat works in, as its record names it: see the module's opening.
    pub directory: Option<PathBuf>,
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

/// The locations of the rows that may be open chats in a desktop client, by row identifier.
pub fn locations(
    sessions: &[SessionSnapshot],
    claude_folders: &[PathBuf],
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> BTreeMap<String, ProjectSessionLocation> {
    sessions
        .iter()
        .filter(|session| is_project_candidate(session))
        .filter_map(|session| {
            let location = location(session, claude_folders, start_time)?;
            Some((session.id().to_owned(), location))
        })
        .collect()
}

fn location(
    session: &SessionSnapshot,
    claude_folders: &[PathBuf],
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ProjectSessionLocation> {
    match session.source() {
        AgentSource::Claude => {
            let record =
                record_of_live_process(claude_folders, session.agent_process_id?, start_time)?;
            let link = claude_for_record(&record, session.transcript_label())?;
            let directory = record
                .desktop_folder(|path| Path::new(path).is_absolute())
                .map(PathBuf::from);
            Some(ProjectSessionLocation { link, directory })
        }
        AgentSource::Codex => None,
    }
}
