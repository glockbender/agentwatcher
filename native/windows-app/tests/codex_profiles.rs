//! The Codex quota of a folder, from invented transcripts in a folder of the test's own.
#![cfg(windows)]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_windows::codex_profiles::CodexTranscriptIndex;

static NEXT: AtomicU32 = AtomicU32::new(0);

const FIRST: &str = "b328413e-5219-4a09-a31d-fa7339d39d6e";
const SECOND: &str = "c328413e-5219-4a09-a31d-fa7339d39d6e";

/// A Codex folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "AgentWatchCodexProfileTests.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    /// The thread's transcript, last heard at `minute`, with `used` percent of five hours gone.
    fn transcript(&self, day: &str, thread: &str, minute: u8, used: u8) {
        let folder = self.0.join("sessions").join("2026").join("12").join(day);
        std::fs::create_dir_all(&folder).unwrap();
        let line = serde_json::json!({
            "timestamp": format!("2026-12-22T10:{minute:02}:00.000Z"), "type": "event_msg",
            "payload": {"type": "token_count", "rate_limits": {
                "primary": {"used_percent": used, "window_minutes": 300}}},
        });
        let name = format!("rollout-2026-12-{day}T10-00-00-{thread}.jsonl");
        std::fs::write(folder.join(name), format!("{line}\n")).unwrap();
    }

    fn used(&self, index: &mut CodexTranscriptIndex, threads: &[&str]) -> Option<f64> {
        let running = AtomicBool::new(false);
        let labels: BTreeSet<String> = threads
            .iter()
            .map(|thread| label_for_raw_identifier(thread))
            .collect();
        index.locate(&labels, &self.0, &running);
        let usage = index.latest_usage(&labels, &running)?;
        usage.limits.five_hour.map(|window| window.used_percentage)
    }
}

#[test]
fn the_newest_reading_of_the_observed_chats_is_the_folders() {
    let folder = Scratch::new();
    folder.transcript("21", FIRST, 30, 40);
    folder.transcript("22", SECOND, 10, 20);
    let used = |threads: &[&str]| folder.used(&mut CodexTranscriptIndex::default(), threads);
    assert_eq!(used(&[FIRST, SECOND]), Some(40.0));
    // A chat nobody observes gives nothing, however new its reading is.
    assert_eq!(used(&[SECOND]), Some(20.0));
    assert_eq!(used(&[]), None);
}

#[test]
fn a_chat_found_twice_names_no_transcript() {
    let folder = Scratch::new();
    folder.transcript("21", FIRST, 30, 40);
    folder.transcript("22", FIRST, 40, 50);
    assert_eq!(
        folder.used(&mut CodexTranscriptIndex::default(), &[FIRST]),
        None
    );
}

#[test]
fn a_chat_is_looked_for_once_until_the_index_is_replaced() {
    let folder = Scratch::new();
    folder.transcript("21", FIRST, 30, 40);
    let mut index = CodexTranscriptIndex::default();
    assert_eq!(folder.used(&mut index, &[FIRST, SECOND]), Some(40.0));
    folder.transcript("22", SECOND, 50, 60);
    assert_eq!(folder.used(&mut index, &[FIRST, SECOND]), Some(40.0));
    assert_eq!(
        folder.used(&mut CodexTranscriptIndex::default(), &[FIRST, SECOND]),
        Some(60.0)
    );
}

#[test]
fn a_cancelled_walk_counts_nothing_as_looked_for() {
    let folder = Scratch::new();
    folder.transcript("21", FIRST, 30, 40);
    let mut index = CodexTranscriptIndex::default();
    let labels = BTreeSet::from([label_for_raw_identifier(FIRST)]);
    index.locate(&labels, &folder.0, &AtomicBool::new(true));
    assert_eq!(index, CodexTranscriptIndex::default());
    assert_eq!(folder.used(&mut index, &[FIRST]), Some(40.0));
}
