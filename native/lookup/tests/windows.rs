//! The questions put to Windows, asked of this test's own process, which certainly exists. The
//! answers are compared with what the process knows of itself.
#![cfg(windows)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_watch_lookup::{ancestors, command_arguments, parent, start_time};

/// A number no process holds: Windows hands out multiples of four and rounds any other down, so
/// the largest multiple of four is the one to ask.
const NOBODY: i32 = i32::MAX - 3;

fn own_id() -> i32 {
    i32::try_from(std::process::id()).expect("a process number")
}

/// The command line is read whole, and the core splits it as Rust splits its own.
#[test]
fn a_processes_own_arguments_are_read_whole_and_nobodys_are_none() {
    let mine = command_arguments(own_id()).expect("arguments");
    let expected: Vec<String> = std::env::args().collect();
    assert_eq!(mine.get(1..), expected.get(1..));
    assert!(mine.first().is_some_and(|program| {
        std::path::Path::new(program)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    }));
    assert_eq!(command_arguments(NOBODY), None);
}

#[test]
fn a_processes_start_is_read_for_itself_and_not_for_nobody() {
    let started = start_time(own_id()).expect("a start");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    let started =
        Duration::from_nanos(u64::try_from(started.unix_nanoseconds()).expect("after 1970"));
    let age = now.checked_sub(started).expect("started before now");
    assert!(
        age < Duration::from_secs(600),
        "started {started:?}, now {now:?}"
    );
    assert_eq!(start_time(NOBODY), None);
}

/// The test runs under Cargo: the walk reaches it, names programs without `.exe`, and every
/// process is older than the one below it.
#[test]
fn the_walk_reaches_the_processes_above_and_each_is_older() {
    let chain = ancestors();
    assert!(!chain.is_empty());
    assert!(
        chain
            .iter()
            .any(|process| process.executable_name == "cargo"),
        "{chain:?}"
    );
    let starts: Vec<_> = std::iter::once(own_id())
        .chain(chain.iter().map(|process| process.process_id))
        .map(|process_id| start_time(process_id).expect("a start"))
        .collect();
    for pair in starts.windows(2) {
        assert!(pair[1] <= pair[0], "{starts:?}");
    }
    assert!(
        chain
            .iter()
            .all(|process| process.executable_path.is_some())
    );
}

/// The parent of any process is the one the walk from that process takes first.
#[test]
fn a_processes_parent_is_the_first_step_of_the_walk() {
    let chain = ancestors();
    let first = chain.first().expect("a parent").process_id;
    assert_eq!(parent(own_id()), Some(first));
    if let Some(second) = chain.get(1) {
        assert_eq!(parent(first), Some(second.process_id));
    }
    assert_eq!(parent(NOBODY), None);
    assert_eq!(parent(-1), None);
}
