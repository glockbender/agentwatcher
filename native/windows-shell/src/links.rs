//! `agentwatch://` links: `agentwatch://projects`, `waiting` and `settings` open that page of the
//! app from another program. Windows learns who opens them from a key of the account's own, which
//! the installer's and the updater's calls into the app write and the uninstaller's removes
//! (`update::run_installer_hooks`). It then starts the app with the link as its argument; a copy
//! that finds another one running hands it the page and leaves (`listen` in `main.rs`).
//!
//! A debug build reads `agentwatch-dev://` from its arguments and registers nothing: no installer
//! puts it anywhere, and a link would name whichever build folder ran last.

use std::path::Path;

use agent_watch_core::project_catalog::WatchDestination;

use crate::{DEBUG, system};

/// Where Windows looks for the program of the `agentwatch` scheme, under the current account.
const KEY: &str = r"Software\Classes\agentwatch";

/// What the shell runs for a link. The quotes keep the link one argument, whatever is in it.
fn command(executable: &Path) -> String {
    format!("\"{}\" \"%1\"", executable.display())
}

/// Makes this executable the one Windows opens `agentwatch://` links with.
pub fn register() {
    if let Ok(executable) = std::env::current_exe() {
        register_under(KEY, &executable);
    }
}

/// Takes the links back, unless another program has them by now.
pub fn unregister() {
    if let Ok(executable) = std::env::current_exe() {
        unregister_under(KEY, &executable);
    }
}

fn register_under(key: &str, executable: &Path) {
    system::registry_set_string(key, "", "URL:Agent Watch");
    // Its presence is what makes the key a scheme; Windows reads nothing in it.
    system::registry_set_string(key, "URL Protocol", "");
    system::registry_set_string(
        &format!(r"{key}\shell\open\command"),
        "",
        &command(executable),
    );
}

fn unregister_under(key: &str, executable: &Path) {
    let is_ours = system::registry_string(&format!(r"{key}\shell\open\command"), "")
        .is_some_and(|value| value.eq_ignore_ascii_case(&command(executable)));
    if is_ours {
        system::registry_delete_key(key);
    }
}

/// The page a link in the app's own arguments names. Of several links the last one counts, as on
/// macOS; anything that is not exactly a link to a page names none, but for the slash Windows
/// puts after the name: a click on `agentwatch://projects` arrives as `agentwatch://projects/`
/// (Measured on Windows 10.0.22621).
pub fn asked_page() -> Option<WatchDestination> {
    page_in(std::env::args().skip(1), DEBUG)
}

fn page_in(arguments: impl Iterator<Item = String>, debug: bool) -> Option<WatchDestination> {
    arguments
        .filter_map(|argument| {
            let link = argument.strip_suffix('/').unwrap_or(&argument);
            WatchDestination::from_link(link, debug)
        })
        .last()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Users\a b\AppData\Local\AgentWatch\current\AgentWatch.exe";

    fn asked(arguments: &[&str], debug: bool) -> Option<WatchDestination> {
        page_in(arguments.iter().map(|&argument| argument.to_owned()), debug)
    }

    #[test]
    fn the_last_link_to_a_page_counts_and_nothing_else_is_one() {
        assert_eq!(
            asked(&["agentwatch://projects/", "agentwatch://settings/"], false),
            Some(WatchDestination::Settings)
        );
        assert_eq!(
            asked(&["agentwatch-dev://waiting", "--settings"], true),
            Some(WatchDestination::Waiting)
        );
        for argument in [
            "agentwatch-dev://waiting",
            "agentwatch://waiting//",
            "agentwatch://waiting/x/",
            "agentwatch://waiting?x=1",
            "--veloapp-uninstall",
            "",
        ] {
            assert_eq!(asked(&[argument], false), None, "{argument}");
        }
    }

    /// The registry itself, under a key of this test's own that it removes.
    #[test]
    fn the_links_are_taken_and_given_back_only_by_the_program_that_has_them() {
        let key = format!(r"Software\AgentWatch\Test-links-{}", std::process::id());
        let command_key = format!(r"{key}\shell\open\command");
        let exe = Path::new(EXE);
        register_under(&key, exe);
        assert_eq!(
            system::registry_string(&command_key, "").as_deref(),
            Some(r#""C:\Users\a b\AppData\Local\AgentWatch\current\AgentWatch.exe" "%1""#)
        );
        assert_eq!(
            system::registry_string(&key, "URL Protocol").as_deref(),
            Some("")
        );
        unregister_under(&key, Path::new(r"C:\Other\AgentWatch.exe"));
        assert!(system::registry_string(&command_key, "").is_some());
        unregister_under(&key, exe);
        assert_eq!(system::registry_string(&command_key, ""), None);
        assert_eq!(system::registry_string(&key, "URL Protocol"), None);
        system::registry_delete_tree(&key);
    }
}
