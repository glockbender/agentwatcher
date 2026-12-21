//! The session memory's file on a real disk: a file the Swift store wrote reads here, what this
//! writes reads back, and a missing or broken file is no memory rather than a failure.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use agent_watch_core::memory_files::{read_session_memory, session_memory_file};
use agent_watch_windows::session_memory::{FILE_NAME, read, write};

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn scratch() -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "AgentWatchSessionMemoryTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Scratch(folder)
}

fn swift_file() -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../Fixtures/Memory/sessions-remembered-by-the-store.json"),
    )
    .unwrap()
}

#[test]
fn a_file_the_swift_store_wrote_is_read_as_the_core_reads_it() {
    let folder = scratch();
    std::fs::write(folder.0.join(FILE_NAME), swift_file()).unwrap();
    let memory = read(&folder.0);
    assert!(!memory.sessions.is_empty());
    assert_eq!(memory, read_session_memory(&swift_file()));
}

#[test]
fn what_is_written_reads_back_and_leaves_no_file_beside_it() {
    let folder = scratch();
    let remembered = read_session_memory(&swift_file());
    let bytes = session_memory_file(
        &remembered.sessions,
        &BTreeMap::new(),
        &remembered.agent_processes,
    )
    .unwrap();
    // Twice: the second write replaces the first whole.
    write(&folder.0, &bytes).unwrap();
    write(&folder.0, &bytes).unwrap();
    assert_eq!(read(&folder.0).sessions.len(), remembered.sessions.len());
    let names: Vec<_> = std::fs::read_dir(&folder.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [FILE_NAME]);
}

#[test]
fn no_file_or_a_broken_one_is_no_memory() {
    let folder = scratch();
    assert!(read(&folder.0).sessions.is_empty());
    std::fs::write(folder.0.join(FILE_NAME), b"{\"sessions\": [").unwrap();
    let memory = read(&folder.0);
    assert!(memory.sessions.is_empty() && memory.agent_processes.is_empty());
}
