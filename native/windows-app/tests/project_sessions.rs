//! Locations of desktop chats, read from invented records in a folder of the test's own. No case
//! reads the real `~/.claude`.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_core::desktop_session_link::claude;
use agent_watch_core::process::{ClaudeSessionState, ClaudeSessionStatus};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::time::Moment;
use agent_watch_core::wire::{AgentSource, SessionClientKind};
use agent_watch_windows::project_sessions::{
    ChatFolders, ProjectSessionLocation, codex_link, locations, record_of_live_process,
    status_of_process,
};
use agent_watch_windows::transcript_files::find_with_archive;

static NEXT: AtomicU32 = AtomicU32::new(0);

const THREAD: &str = "b328413e-5219-4a09-a31d-fa7339d39d6e";

/// A Claude folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn folder() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchProjectSessionTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    Scratch(root)
}

/// The record Claude Desktop's Claude Code keeps for process 357, in that process's file.
fn record(folder: &Scratch, file_process: i32, session: &str, started_seconds: i64) {
    let record = serde_json::json!({
        "pid": 357, "startedAt": started_seconds * 1_000, "entrypoint": "claude-desktop",
        "sessionId": session, "hostSessionId": "local_example", "cwd": r"C:\Work\app",
    });
    std::fs::write(
        folder
            .0
            .join("sessions")
            .join(format!("{file_process}.json")),
        record.to_string(),
    )
    .unwrap();
}

/// A Codex transcript named after `named` whose record is of thread `recorded`.
fn transcript(folder: &Scratch, below: &str, named: &str, recorded: &str) -> PathBuf {
    let place = below
        .split('/')
        .fold(folder.0.clone(), |path, part| path.join(part));
    std::fs::create_dir_all(&place).unwrap();
    let file = place.join(format!("rollout-2026-12-22T23-10-09-{named}.jsonl"));
    let record = serde_json::json!({
        "type": "session_meta", "payload": {"id": recorded, "cwd": r"C:\Work\app"},
    });
    std::fs::write(&file, format!("{record}\n")).unwrap();
    file
}

/// The locations found with transcripts read.
fn located(
    rows: &[SessionSnapshot],
    claude: &[PathBuf],
    codex: &[PathBuf],
) -> BTreeMap<String, ProjectSessionLocation> {
    let folders = ChatFolders {
        claude,
        codex,
        reads_transcripts: true,
    };
    locations(rows, folders, &started(), &AtomicBool::new(false))
}

fn session(source: AgentSource) -> SessionSnapshot {
    let id = SessionSnapshot::id_for(source, &label_for_raw_identifier(THREAD));
    let mut session = SessionSnapshot::new(&id, source, 0, Moment::from_unix_seconds(0));
    session.agent_process_id = Some(357);
    session.client_kind = Some(SessionClientKind::Desktop);
    session
}

/// The system's answer: every process started at second 1000.
fn started() -> impl Fn(i32) -> Option<Moment> {
    |_| Some(Moment::from_unix_seconds(1_000))
}

#[test]
fn claude_requires_matching_session_and_live_process() {
    let folder = folder();
    let folders = [folder.0.clone()];
    let row = session(AgentSource::Claude);

    record(&folder, 357, THREAD, 1_000);
    let found = located(std::slice::from_ref(&row), &folders, &[]);
    let location = found.get(row.id()).unwrap();
    assert_eq!(Some(location.link.clone()), claude("local_example"));
    // Windows does not give another process's folder (ADR-0040): the record's `cwd` names it.
    assert_eq!(location.directory, Some(PathBuf::from(r"C:\Work\app")));

    record(&folder, 357, "other-session", 1_000);
    assert!(located(std::slice::from_ref(&row), &folders, &[]).is_empty());
    record(&folder, 357, THREAD, 50);
    assert!(located(std::slice::from_ref(&row), &folders, &[]).is_empty());
}

/// Only the process's own file is read: a record for 357 under another number is not its record,
/// and the folder is never listed to find one.
#[test]
fn a_record_is_read_only_from_its_own_processs_file() {
    let folder = folder();
    let folders = [folder.0.clone()];
    record(&folder, 358, THREAD, 1_000);
    assert_eq!(record_of_live_process(&folders, 357, &started()), None);
    record(&folder, 357, THREAD, 1_000);
    assert!(record_of_live_process(&folders, 357, &started()).is_some());
}

/// A record found in a later folder counts as in Swift, which reads one folder per Claude
/// folder it was told about; a process the system knows no start of has no record.
#[test]
fn every_claude_folder_is_asked_and_the_system_must_know_the_start() {
    let empty = folder();
    let holding = folder();
    record(&holding, 357, THREAD, 1_000);
    let folders = [empty.0.clone(), holding.0.clone()];
    assert!(record_of_live_process(&folders, 357, &started()).is_some());
    assert_eq!(record_of_live_process(&folders, 357, &|_| None), None);
}

/// A Codex thread is found by its transcript's name, and works in the folder the transcript's
/// first line names. Measured on Codex Desktop 26.1218.5643.0: `sessions` of `~/.codex`, by day.
#[test]
fn codex_uses_its_own_transcript() {
    let folder = folder();
    let codex = [folder.0.clone()];
    let row = session(AgentSource::Codex);
    let rows = std::slice::from_ref(&row);
    assert!(located(rows, &[], &codex).is_empty(), "no transcript yet");

    let file = transcript(&folder, "sessions/2026/12/22", THREAD, THREAD);
    let found = located(rows, &[], &codex);
    let location = found.get(row.id()).unwrap();
    assert_eq!(location.link, format!("codex://threads/{THREAD}"));
    assert_eq!(location.directory, Some(PathBuf::from(r"C:\Work\app")));

    // With transcripts switched off the name alone is used.
    let closed = ChatFolders {
        claude: &[],
        codex: &codex,
        reads_transcripts: false,
    };
    let found = locations(rows, closed, &started(), &AtomicBool::new(false));
    assert_eq!(found.get(row.id()).unwrap().directory, None);
    assert!(found.contains_key(row.id()));

    // A record of another thread names no folder of this one's.
    std::fs::remove_file(&file).unwrap();
    transcript(&folder, "sessions/2026/12/22", THREAD, "other");
    let found = located(rows, &[], &codex);
    assert_eq!(found.get(row.id()).unwrap().directory, None);
}

/// An archived thread cannot be opened from the overview, while a click on its row still finds
/// where its transcript went.
#[test]
fn an_archived_codex_thread_has_no_location_but_its_file_is_found() {
    let folder = folder();
    let row = session(AgentSource::Codex);
    let file = transcript(&folder, "archived_sessions", THREAD, THREAD);
    let codex = [folder.0.clone()];
    assert!(located(std::slice::from_ref(&row), &[], &codex).is_empty());

    let roots = [folder.0.join("sessions")];
    let found = find_with_archive(row.transcript_label(), AgentSource::Codex, &roots);
    assert_eq!(found, Some(file.clone()));
    assert_eq!(
        codex_link(&row, &file),
        Some(format!("codex://threads/{THREAD}"))
    );
}

/// A row that is not a desktop chat has no location; the Claude row beside it is the control.
#[test]
fn rows_outside_a_desktop_client_have_no_location() {
    let folder = folder();
    let folders = [folder.0.clone()];
    record(&folder, 357, THREAD, 1_000);
    let claude_row = session(AgentSource::Claude);
    let found = located(std::slice::from_ref(&claude_row), &folders, &[]);
    assert_eq!(found.keys().collect::<Vec<_>>(), [claude_row.id()]);

    let mut terminal_row = claude_row;
    terminal_row.client_kind = Some(SessionClientKind::Cli);
    assert!(located(&[terminal_row], &folders, &[]).is_empty());
}

/// The one thing no hook tells: what the session does now, read from the process's own file in
/// the first folder that has it. A record that says no known word teaches nothing.
#[test]
fn a_process_says_what_its_session_does_in_its_own_record() {
    let (default, listed) = (folder(), folder());
    let folders = [default.0.clone(), listed.0.clone()];
    assert_eq!(status_of_process(&folders, 357, &started()), None);

    let write = |status: &str| {
        let record = serde_json::json!({
            "pid": 357, "status": status, "statusUpdatedAt": 1_800_000_000_000_i64,
        });
        std::fs::write(
            listed.0.join("sessions").join("357.json"),
            record.to_string(),
        )
        .unwrap();
        status_of_process(&folders, 357, &started())
    };
    let at = Moment::from_unix_seconds(1_800_000_000);
    for (word, state) in [
        ("waiting", ClaudeSessionState::Waiting),
        ("busy", ClaudeSessionState::Busy),
    ] {
        assert_eq!(
            write(word),
            Some(ClaudeSessionStatus {
                state,
                updated_at: at
            })
        );
    }
    assert_eq!(write("dreaming"), None);
    assert_eq!(status_of_process(&folders, 358, &started()), None);
}

/// A process that died leaves its file, and its number goes to another one: the file it left in
/// the default folder does not stand before the live process's in a listed folder.
#[test]
fn a_dead_processs_file_does_not_hide_the_live_ones() {
    let (default, listed) = (folder(), folder());
    let folders = [default.0.clone(), listed.0.clone()];
    let write = |folder: &Scratch, status: &str, started_seconds: i64| {
        let record = serde_json::json!({
            "pid": 357, "status": status, "startedAt": started_seconds * 1_000,
            "statusUpdatedAt": 1_800_000_000_000_i64,
        });
        let file = folder.0.join("sessions").join("357.json");
        std::fs::write(file, record.to_string()).unwrap();
    };
    let state = || status_of_process(&folders, 357, &started()).map(|status| status.state);
    write(&default, "waiting", 50);
    assert_eq!(state(), Some(ClaudeSessionState::Waiting), "one file alone");
    write(&listed, "busy", 1_000);
    assert_eq!(state(), Some(ClaudeSessionState::Busy));
    write(&default, "waiting", 1_000);
    write(&listed, "busy", 50);
    assert_eq!(state(), Some(ClaudeSessionState::Waiting));
}
