//! The questions put to macOS, asked of this test's own process and the processes above it, and
//! checked against what the process knows of itself and what `ps` says.
#![cfg(target_os = "macos")]

use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_watch_lookup::{ancestors, command_arguments, start_time};

/// Above the largest number macOS hands out, so no process holds it.
const NOBODY: i32 = i32::MAX;

fn own_id() -> i32 {
    i32::try_from(std::process::id()).expect("a process number")
}

/// What `ps` says of one field of a process, or `None` when it names no such process.
fn ps(process_id: i32, field: &str) -> Option<String> {
    let output = Command::new("/bin/ps")
        .args(["-o", &format!("{field}="), "-p", &process_id.to_string()])
        .output()
        .expect("ps runs");
    let answer = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !answer.is_empty()).then_some(answer)
}

/// The kernel keeps the words as the process was started with them, the program first.
#[test]
fn a_processes_own_arguments_are_read_whole_and_nobodys_are_none() {
    let expected: Vec<String> = std::env::args().collect();
    assert_eq!(command_arguments(own_id()), Some(expected));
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

/// The test runs under Cargo: the walk reaches it, each process's parent is the one `ps` names,
/// and the walk goes on to the top or to its limit. A process of another account on the way —
/// `login` above a Terminal shell is root's — would stop it early.
#[test]
fn the_walk_reaches_the_processes_above_and_each_parent_is_the_kernels() {
    let chain = ancestors();
    assert!(
        chain
            .iter()
            .any(|process| process.executable_name == "cargo"),
        "{chain:?}"
    );
    let numbers: Vec<i32> = std::iter::once(own_id())
        .chain(chain.iter().map(|process| process.process_id))
        .collect();
    for pair in numbers.windows(2) {
        assert_eq!(
            ps(pair[0], "ppid").as_deref(),
            Some(pair[1].to_string().as_str()),
            "{chain:?}"
        );
    }
    let last = *numbers.last().expect("this process");
    assert!(
        chain.len() == 16 || ps(last, "ppid").as_deref() == Some("1"),
        "stopped below the top at {last}: {chain:?}"
    );
    assert!(
        chain
            .iter()
            .all(|process| !process.executable_name.is_empty())
    );
}
