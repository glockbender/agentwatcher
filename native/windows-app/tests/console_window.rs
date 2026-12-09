//! The search for a console's window, asked of the live system. The case opens a console on the
//! screen for a few seconds, so it is `#[ignore]`d: run it by hand with
//! `cargo test --test console_window -- --ignored`.
#![cfg(windows)]

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use agent_watch_windows::console_window::{PSEUDO_CONSOLE_CLASS, console_window};

/// `CREATE_NEW_CONSOLE`: the child gets a console of its own, shown however Windows shows one.
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// A `cmd` in a new console, waiting on a timer that reads no input, is found with a window on
/// the screen, whether a terminal draws its console or a classic window does. The handover to a
/// terminal takes a moment, so the search is repeated until it answers.
#[test]
#[ignore = "opens a console window on the screen"]
fn a_new_console_is_found_with_a_window_on_the_screen() {
    let mut child = Command::new("cmd.exe")
        .args(["/d", "/c", "ping -n 8 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .expect("cmd starts");
    let deadline = Instant::now() + Duration::from_secs(5);
    let found = loop {
        if let Some(found) = console_window(child.id()) {
            break Some(found);
        }
        if Instant::now() > deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    // The timer ends the console on its own; only this test's own child is waited for.
    child.wait().expect("cmd ends");
    let found = found.expect("a console window");
    assert_eq!(found.console_process_id, child.id());
    assert_ne!(found.window_class, PSEUDO_CONSOLE_CLASS);
    assert_ne!(found.window, 0);
    assert_ne!(found.window_process_id, 0);
    eprintln!("{:?} · {}", found.shape, found.window_class);
}
