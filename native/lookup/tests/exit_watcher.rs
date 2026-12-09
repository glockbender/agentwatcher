//! The exit watcher against real processes: `cmd.exe` children that wait for input and are ended
//! by the test. The Swift app has no tests for `SessionProcessExitWatcher`; these are Windows only.
#![cfg(windows)]

use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};

const TOLD: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(400);

/// A process that lives until it is killed.
fn waiting_child() -> Child {
    Command::new("cmd.exe")
        .args(["/d", "/c", "set /p line="])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn pid(child: &Child) -> i32 {
    i32::try_from(child.id()).unwrap()
}

fn end(child: &mut Child) {
    child.kill().unwrap();
    child.wait().unwrap();
}

fn watcher() -> (ExitWatcher, Receiver<String>) {
    let (told, ends) = channel();
    let watcher = ExitWatcher::new(move |session| {
        let _ = told.send(session.to_owned());
    });
    (watcher, ends)
}

fn assert_quiet(ends: &Receiver<String>) {
    assert_eq!(ends.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
}

#[test]
fn an_end_is_told_once_by_session() {
    let (watcher, ends) = watcher();
    let mut child = waiting_child();
    assert_eq!(watcher.watch("one", pid(&child)), Watch::Watching);
    assert_eq!(watcher.watched_process("one"), Some(pid(&child)));
    end(&mut child);
    assert_eq!(ends.recv_timeout(TOLD).unwrap(), "one");
    assert_quiet(&ends);
    assert_eq!(watcher.watched_process("one"), None);
}

#[test]
fn an_unwatched_end_is_not_told() {
    let (watcher, ends) = watcher();
    let mut child = waiting_child();
    assert_eq!(watcher.watch("one", pid(&child)), Watch::Watching);
    watcher.unwatch("one");
    end(&mut child);
    assert_quiet(&ends);
}

#[test]
fn watching_a_session_again_silences_its_old_process() {
    let (watcher, ends) = watcher();
    let (mut old, mut new) = (waiting_child(), waiting_child());
    assert_eq!(watcher.watch("one", pid(&old)), Watch::Watching);
    assert_eq!(watcher.watch("one", pid(&new)), Watch::Watching);
    end(&mut old);
    assert_quiet(&ends);
    end(&mut new);
    assert_eq!(ends.recv_timeout(TOLD).unwrap(), "one");
}

/// A process that has ended while something still holds it — here the test's own `Child` — is
/// opened, and its end is told at once.
#[test]
fn a_process_ended_before_the_watch_is_told_at_once() {
    let (watcher, ends) = watcher();
    let mut child = waiting_child();
    end(&mut child);
    assert_eq!(watcher.watch("one", pid(&child)), Watch::Watching);
    assert_eq!(ends.recv_timeout(TOLD).unwrap(), "one");
}

/// A number no process has is an end; a process the system will not open is not.
#[test]
fn only_a_missing_process_is_gone_and_a_refusal_is_unknown() {
    let (watcher, ends) = watcher();
    // Not the number of a child just ended: its console host holds it a moment longer, and it is
    // then opened and told at once (above). This number no process here has had.
    assert_eq!(watcher.watch("gone", 99_999_996), Watch::Gone);
    // 0 is the idle process, which answers as a missing one does.
    for refused in [0, -1] {
        assert_eq!(watcher.watch("refused", refused), Watch::Unknown);
    }
    // The System process (4) refuses even `PROCESS_SYNCHRONIZE` to a standard account (measured
    // on Windows 10.0.22621); an elevated one may open it. Either way it is never gone.
    let system = watcher.watch("refused", 4);
    assert!(
        matches!(system, Watch::Unknown | Watch::Watching),
        "{system:?}"
    );
    watcher.unwatch("refused");
    assert_eq!(watcher.watched_process("refused"), None);
    assert_quiet(&ends);
}

/// More processes than one `WaitForMultipleObjects` can hold.
#[test]
fn seventy_processes_are_watched_at_once() {
    let (watcher, ends) = watcher();
    let mut children: Vec<Child> = (0..70).map(|_| waiting_child()).collect();
    for (index, child) in children.iter().enumerate() {
        assert_eq!(
            watcher.watch(&format!("s{index:02}"), pid(child)),
            Watch::Watching
        );
    }
    for child in &mut children {
        end(child);
    }
    let mut told: Vec<String> = (0..70).map(|_| ends.recv_timeout(TOLD).unwrap()).collect();
    told.sort();
    let expected: Vec<String> = (0..70).map(|index| format!("s{index:02}")).collect();
    assert_eq!(told, expected);
    assert_quiet(&ends);
}

/// Dropping the watcher with processes still watched returns, frees the handler, and tells
/// nothing afterwards.
#[test]
fn dropping_the_watcher_lets_every_wait_go() {
    let (watcher, ends) = watcher();
    let mut children = [waiting_child(), waiting_child()];
    for (index, child) in children.iter().enumerate() {
        assert_eq!(
            watcher.watch(&format!("s{index}"), pid(child)),
            Watch::Watching
        );
    }
    drop(watcher);
    for child in &mut children {
        end(child);
    }
    assert_eq!(
        ends.recv_timeout(QUIET),
        Err(RecvTimeoutError::Disconnected)
    );
}

/// The handler may watch and unwatch from inside itself, on the pool's thread.
#[test]
fn the_handler_may_watch_again_from_inside() {
    let (told, ends) = channel();
    let mut next = waiting_child();
    let next_pid = pid(&next);
    let watcher = std::sync::Arc::new(std::sync::OnceLock::<ExitWatcher>::new());
    let inside = std::sync::Arc::clone(&watcher);
    watcher.get_or_init(|| {
        ExitWatcher::new(move |session| {
            if session == "first" {
                let watcher = inside.get().unwrap();
                assert_eq!(watcher.watch("second", next_pid), Watch::Watching);
                watcher.unwatch("first");
            }
            let _ = told.send(session.to_owned());
        })
    });
    let watcher = watcher.get().unwrap();
    let mut first = waiting_child();
    assert_eq!(watcher.watch("first", pid(&first)), Watch::Watching);
    end(&mut first);
    assert_eq!(ends.recv_timeout(TOLD).unwrap(), "first");
    end(&mut next);
    assert_eq!(ends.recv_timeout(TOLD).unwrap(), "second");
}
