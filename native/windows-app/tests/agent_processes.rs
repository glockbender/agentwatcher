//! Live Claude sessions found on the real machine: a stand-in program with the record Claude Code
//! would write for it. The rules themselves are the core's cases (`live_sessions`).
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use agent_watch_core::SessionClientKind;
use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_lookup::start_time;
use agent_watch_windows::agent_processes::live_agent_processes;

/// A program that waits, ended when the case is over.
struct StandIn(Child);

impl StandIn {
    fn start() -> Self {
        let child = Command::new("cmd.exe")
            .args(["/d", "/k", "rem"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("cmd.exe starts");
        Self(child)
    }

    fn id(&self) -> i32 {
        i32::try_from(self.0.id()).expect("a process number")
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("aw-live-{name}-{}", std::process::id()));
        fs::create_dir_all(path.join("sessions")).expect("a folder");
        Self(path)
    }

    /// The record of `process_id`, its start in hundreds of nanoseconds since 1601.
    fn record(&self, process_id: i32, late_by_seconds: i64) {
        let started = start_time(process_id).expect("a live process");
        let ticks = started.unix_nanoseconds() / 100
            + 116_444_736_000_000_000
            + late_by_seconds * 10_000_000;
        fs::write(
            self.0.join("sessions").join(format!("{process_id}.json")),
            format!(
                r#"{{"pid":{process_id},"procStart":"{ticks}","sessionId":"abc","entrypoint":"cli","cwd":"C:\\work\\orchard"}}"#
            ),
        )
        .expect("a record");
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_program_with_claudes_record_is_a_session_and_one_this_process_started_is_not() {
    let folder = Folder::new("found");
    let agent = StandIn::start();
    let stranger = StandIn::start();
    folder.record(agent.id(), 0);
    // A number handed out again: its record's start is another process's.
    folder.record(stranger.id(), 3_600);
    let folders = [folder.path().to_owned()];

    let before = Instant::now();
    let found = live_agent_processes(&folders, -1);
    println!("one search of the machine: {:?}", before.elapsed());

    let ours: Vec<_> = found
        .iter()
        .filter(|process| [agent.id(), stranger.id()].contains(&process.process_id))
        .collect();
    let [session] = ours.as_slice() else {
        panic!("one of the two is a session: {ours:?}");
    };
    assert_eq!(session.process_id, agent.id());
    assert_eq!(Some(session.started_at), start_time(agent.id()));
    assert_eq!(session.project_name.as_deref(), Some("orchard"));
    assert_eq!(
        session.known_session_label,
        Some(label_for_raw_identifier("abc"))
    );
    assert_eq!(session.client_kind, Some(SessionClientKind::Cli));

    let own = i32::try_from(std::process::id()).expect("a process number");
    assert!(
        live_agent_processes(&folders, own)
            .iter()
            .all(|process| process.process_id != agent.id()),
        "a Claude Code the app started itself is no session"
    );
}
