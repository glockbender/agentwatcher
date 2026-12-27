//! Starting at login: off until a person turns it on (ADR-0046), and then a value in the account's
//! `Run` key that names this executable. The key itself is the setting: Windows reads it at login
//! and Task Manager turns it off beside it (`StartupApproved\Run`), so the app keeps no copy of
//! its own that could say otherwise.
//!
//! A debug build writes the same values under a key of its own, `Software\AgentWatch\Debug`, which
//! Windows never starts anything from: a check of the switch touches no real login.

use std::path::{Path, PathBuf};

use crate::system;

/// The name of the value, in both keys.
pub const VALUE_NAME: &str = "Agent Watch";

/// The key Windows starts programs from at login, under the current account.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager keeps an entry switched off: a binary value whose first byte is odd.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const DEBUG_RUN: &str = r"Software\AgentWatch\Debug\Run";
const DEBUG_APPROVED: &str = r"Software\AgentWatch\Debug\StartupApproved";

/// What the icon's menu and the General page call it.
pub const TITLE: &str = "Start at Login";

/// The two keys a build reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub run: &'static str,
    pub approved: &'static str,
}

impl Keys {
    pub const fn for_build(debug: bool) -> Self {
        if debug {
            Self {
                run: DEBUG_RUN,
                approved: DEBUG_APPROVED,
            }
        } else {
            Self {
                run: RUN,
                approved: APPROVED,
            }
        }
    }
}

/// The command the `Run` value holds: the executable's path in quotes, as a path with spaces
/// needs.
pub fn command_line(executable: &Path) -> String {
    format!("\"{}\"", executable.display())
}

/// Whether the app starts at login: the value names this executable, letter case aside as
/// Windows reads a path, and Task Manager has not switched it off. A value naming another copy —
/// an older place it was installed in — is not this one starting.
pub fn is_on(value: Option<&str>, approved: Option<&[u8]>, executable: &Path) -> bool {
    let names_this = value.is_some_and(|value| names(value, executable));
    let switched_off = approved
        .and_then(|bytes| bytes.first())
        .is_some_and(|first| first & 1 == 1);
    names_this && !switched_off
}

fn names(value: &str, executable: &Path) -> bool {
    let value = value.trim();
    value.eq_ignore_ascii_case(&command_line(executable))
        || value.eq_ignore_ascii_case(&executable.display().to_string())
}

/// Takes the value away when the app is uninstalled, on or switched off, unless it names another
/// copy.
pub fn forget(keys: Keys, executable: &Path) {
    if system::registry_string(keys.run, VALUE_NAME).is_some_and(|value| names(&value, executable))
    {
        set_starts_at_login(keys, executable, false);
    }
}

/// Whether the app starts at login, asked of the registry now.
pub fn starts_at_login(keys: Keys, executable: &Path) -> bool {
    let value = system::registry_string(keys.run, VALUE_NAME);
    let approved = system::registry_bytes(keys.approved, VALUE_NAME);
    is_on(value.as_deref(), approved.as_deref(), executable)
}

/// Turns starting at login on or off, and answers with what the registry says afterwards. On
/// writes the value and drops any switch-off Task Manager left; off removes both.
pub fn set_starts_at_login(keys: Keys, executable: &Path, on: bool) -> bool {
    system::registry_delete(keys.approved, VALUE_NAME);
    if on {
        system::registry_set_string(keys.run, VALUE_NAME, &command_line(executable));
    } else {
        system::registry_delete(keys.run, VALUE_NAME);
    }
    starts_at_login(keys, executable)
}

/// Whether this running copy starts at login, asked of the registry now. One that cannot tell
/// where its own file lies is not known to.
pub fn starts_now() -> bool {
    this_copy().is_some_and(|(keys, executable)| starts_at_login(keys, &executable))
}

/// Turns this running copy's start at login on or off, and answers with what the registry says
/// afterwards.
pub fn turn(on: bool) -> bool {
    this_copy().is_some_and(|(keys, executable)| set_starts_at_login(keys, &executable, on))
}

fn this_copy() -> Option<(Keys, PathBuf)> {
    let executable = std::env::current_exe().ok()?;
    Some((Keys::for_build(crate::DEBUG), executable))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Users\someone\AppData\Local\Programs\AgentWatch\agent-watch.exe";

    #[test]
    fn on_only_when_the_value_names_this_executable_and_nothing_switched_it_off() {
        let exe = Path::new(EXE);
        let quoted = command_line(exe);
        assert_eq!(quoted, format!("\"{EXE}\""));
        assert!(is_on(Some(&quoted), None, exe));
        assert!(is_on(Some(&quoted.to_uppercase()), None, exe));
        assert!(is_on(Some(EXE), Some(&[2, 0, 0, 0]), exe));
        assert!(!is_on(None, None, exe));
        assert!(!is_on(Some(r#""C:\Old\agent-watch.exe""#), None, exe));
        assert!(!is_on(Some(&quoted), Some(&[3, 0, 0, 0]), exe));
    }

    /// The registry itself, under a key of this test's own that it removes: never `Run`.
    #[test]
    fn the_switch_writes_and_removes_its_value() {
        let key: &'static str =
            Box::leak(format!(r"Software\AgentWatch\Test-{}", std::process::id()).into_boxed_str());
        let approved: &'static str = Box::leak(format!(r"{key}\Approved").into_boxed_str());
        let keys = Keys { run: key, approved };
        let exe = Path::new(EXE);
        assert!(!starts_at_login(keys, exe));
        system::registry_set_bytes(approved, VALUE_NAME, &[3, 0, 0, 0]);
        assert!(
            set_starts_at_login(keys, exe, true),
            "on, and Task Manager's off dropped"
        );
        assert_eq!(
            system::registry_string(key, VALUE_NAME).as_deref(),
            Some(command_line(exe).as_str())
        );
        forget(keys, Path::new(r"C:\Other\agent-watch.exe"));
        assert!(
            starts_at_login(keys, exe),
            "another copy's uninstall leaves it"
        );
        system::registry_set_bytes(approved, VALUE_NAME, &[3, 0, 0, 0]);
        forget(keys, exe);
        assert_eq!(system::registry_string(key, VALUE_NAME), None);
        assert_eq!(system::registry_bytes(approved, VALUE_NAME), None);
        assert!(set_starts_at_login(keys, exe, true));
        assert!(!set_starts_at_login(keys, exe, false));
        assert_eq!(system::registry_string(key, VALUE_NAME), None);
        system::registry_delete_tree(key);
    }
}
