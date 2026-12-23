//! The Windows app's own code under its shell (ADR-0034): what it asks of Windows and serves to
//! other programs. The rules stay in `agent_watch_core`; this package only reaches the system.
//!
//! So far it holds the channel hooks send to (ADR-0036), the writers of the agents' hooks and of
//! Git protection's hook, the search for the window that shows a process's console, Git run with
//! a time limit, Claude Code asked for the plan's usage, Codex asked to trust the app's hooks, the disk walk and report of working copies, the working copy a folder belongs
//! to, where a desktop chat can be opened, the global shortcut's registration, the writer of the
//! theme files, Windows' Color dialog and the file half of the transcript watcher. On every other
//! system it builds to the rules of reading a message, of that search, of a colour as the dialog
//! holds it, and to the plain `std::fs` halves: the transcript files and Claude Code's record of a
//! process. So the checks of every package run everywhere, the recorded sessions' among them.

#![cfg_attr(not(windows), forbid(unsafe_code))]
// A panic on the app's listening thread would end the listening without a word.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

pub mod agent_icon;
#[cfg(windows)]
pub mod agent_install;
#[cfg(windows)]
pub mod agent_processes;
#[cfg(windows)]
pub mod agent_programs;
#[cfg(windows)]
pub mod background_sessions;
#[cfg(windows)]
pub mod bare_path;
pub mod channel;
#[cfg(windows)]
pub mod claude_usage_probe;
#[cfg(windows)]
pub mod codex_profiles;
#[cfg(windows)]
pub mod codex_trust;
pub mod colour_ref;
pub mod console_window;
#[cfg(windows)]
pub mod disk_usage;
#[cfg(windows)]
pub mod event_log_file;
#[cfg(windows)]
pub mod git_command;
#[cfg(windows)]
pub mod git_hook;
#[cfg(windows)]
pub mod git_preview;
#[cfg(windows)]
pub mod git_rules_file;
#[cfg(windows)]
pub mod git_working_copy;
pub mod project_sessions;
#[cfg(windows)]
pub mod run_ending;
#[cfg(windows)]
pub mod session_memory;
#[cfg(windows)]
pub mod settings_file;
#[cfg(windows)]
mod system;
#[cfg(windows)]
pub mod theme_files;
pub mod transcript_files;
pub mod update_feed;
#[cfg(windows)]
pub mod worktree_report;

#[cfg(windows)]
pub use system::global_shortcut;
#[cfg(windows)]
pub use system::home_folder;
#[cfg(windows)]
pub use system::{choose_colour, choose_file_to_open, choose_file_to_save, choose_folder};
#[cfg(windows)]
pub use system::{clock_text, date_and_time_text};
#[cfg(windows)]
pub use system::{local_time_of_day, random_bytes};
