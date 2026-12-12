//! Ending a headless run's process on Windows (ADR-0051), on a `ping` this test starts.
#![cfg(windows)]

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use agent_watch_core::Moment;
use agent_watch_windows::run_ending::{RunEnding, end_run};

fn a_run() -> Child {
    Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn pid(child: &Child) -> i32 {
    i32::try_from(child.id()).unwrap()
}

#[test]
fn a_run_heard_from_after_it_started_is_ended() {
    let mut run = a_run();
    let started = agent_watch_lookup::start_time(pid(&run)).unwrap();
    assert_eq!(end_run(pid(&run), started), RunEnding::Ended);
    let status = run.wait().unwrap();
    assert_eq!(status.code(), Some(1));
}

/// A number now held by a process younger than the run's last event is somebody else's.
#[test]
fn a_process_younger_than_the_run_is_left_alone() {
    let mut run = a_run();
    let started = agent_watch_lookup::start_time(pid(&run)).unwrap();
    let before = Moment::from_unix_nanoseconds(started.unix_nanoseconds() - 1_000_000_000);
    assert_eq!(end_run(pid(&run), before), RunEnding::Younger);
    std::thread::sleep(Duration::from_millis(200));
    assert!(run.try_wait().unwrap().is_none(), "the process was ended");
    run.kill().unwrap();
    run.wait().unwrap();
}

#[test]
fn neither_this_app_nor_a_group_number_is_reached() {
    let now = Moment::from_unix_nanoseconds(i64::MAX);
    let own = i32::try_from(std::process::id()).unwrap();
    assert_eq!(end_run(own, now), RunEnding::Refused);
    assert_eq!(end_run(0, now), RunEnding::Refused);
    assert_eq!(end_run(1, now), RunEnding::Refused);
    assert_eq!(end_run(-4, now), RunEnding::Refused);
}

#[test]
fn a_process_that_has_gone_is_not_found() {
    let mut run = a_run();
    let id = pid(&run);
    run.kill().unwrap();
    run.wait().unwrap();
    // Dropped, so its handle no longer keeps the number. It may be handed on at once: only a
    // number nobody holds says `Gone`.
    drop(run);
    let answer = end_run(id, Moment::from_unix_nanoseconds(0));
    assert!(
        matches!(answer, RunEnding::Gone | RunEnding::Younger),
        "{answer:?}"
    );
}
