//! Where a chat in a desktop client can be opened from the projects overview: the twin of
//! `ProjectSessionLookup` in Swift, for Claude Desktop. Which rows are candidates and which link a
//! record gives are the core's (`working_copies::is_project_candidate`,
//! `desktop_session_link::claude_for_record`); this reads Claude Code's record of the process.
//!
//! Two differences from macOS, both because Windows does not answer:
//! - No chat has a working folder here. Swift asks the system for the folder of the chat's
//!   process; Windows gives another process's folder only from that process's memory, which
//!   ADR-0040 does not read. A cleanup that needs the folder stays undecided, as Swift has it
//!   for any folder it cannot learn.
//! - Codex Desktop has no location. Its rows are not recognised as desktop rows on Windows
//!   (`docs/windows-findings.md`), and where its transcripts lie there is not measured.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agent_watch_core::desktop_session_link::claude_for_record;
use agent_watch_core::process::ClaudeSessionRecord;
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::working_copies::is_project_candidate;

/// Evidence for a chat a desktop client can open now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSessionLocation {
    pub link: String,
    /// Always `None` on Windows, for now: see the module's opening.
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

fn record_in(
    folder: &Path,
    process_id: i32,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<ClaudeSessionRecord> {
    let file = folder.join("sessions").join(format!("{process_id}.json"));
    let record = ClaudeSessionRecord::from_bytes(&std::fs::read(file).ok()?)?;
    let system = start_time(process_id)?;
    (record.process_id == process_id
        && ClaudeSessionRecord::starts_match(record.started_at?, system))
    .then_some(record)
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
            Some(ProjectSessionLocation {
                link,
                directory: None,
            })
        }
        AgentSource::Codex => None,
    }
}
