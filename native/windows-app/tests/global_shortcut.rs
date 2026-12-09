//! The global shortcut against the system's own table. The case holds a combination nobody uses,
//! Ctrl+Alt+Shift+F24, for well under a second, and presses no key.
#![cfg(windows)]

use std::time::{Duration, Instant};

use agent_watch_windows::global_shortcut::{
    GlobalShortcut, Modifiers, RegistrationOutcome, Shortcut,
};

/// `VK_F24`.
const F24: u32 = 0x87;

/// One registration per registrar; a second registrar is refused the combination the first holds,
/// as another program would be, and gets it once the first lets go.
#[test]
fn a_held_combination_is_refused_to_another_until_it_is_let_go() {
    let combination = Shortcut {
        modifiers: Modifiers::CONTROL
            .with(Modifiers::ALT)
            .with(Modifiers::SHIFT),
        virtual_key: F24,
    };
    let first = GlobalShortcut::start(|| {}).unwrap();
    let second = GlobalShortcut::start(|| {}).unwrap();
    // The gate of another working copy may run this case at the same moment: wait for it to let
    // go rather than fail on its registration.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut outcome = first.register(combination);
    while outcome == RegistrationOutcome::TakenByAnother && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        outcome = first.register(combination);
    }
    assert_eq!(outcome, RegistrationOutcome::Registered);
    assert_eq!(
        first.register(combination),
        RegistrationOutcome::AlreadyOurs
    );
    assert_eq!(
        second.register(combination),
        RegistrationOutcome::TakenByAnother
    );
    first.unregister();
    assert_eq!(
        second.register(combination),
        RegistrationOutcome::Registered
    );
    drop(second);
    assert_eq!(first.register(combination), RegistrationOutcome::Registered);
}
