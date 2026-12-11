//! The Windows app's own code under its shell (ADR-0034): what it asks of Windows and serves to
//! other programs. The rules stay in `agent_watch_core`; this package only reaches the system.
//!
//! So far it holds the channel hooks send to (ADR-0036), the writers of the agents' hooks and of
//! Git protection's hook, the search for the window that shows a process's console, Git run with
//! a time limit, the disk walk and report of working copies, the working copy a folder belongs
//! to, where a desktop chat can be opened and the global shortcut's registration. On every
//! other system it builds to the rules of reading a message and of that search and nothing more,
//! so the checks of every package run everywhere.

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

#[cfg(windows)]
pub mod agent_install;
pub mod channel;
pub mod console_window;
#[cfg(windows)]
pub mod disk_usage;
#[cfg(windows)]
pub mod git_command;
#[cfg(windows)]
pub mod git_hook;
#[cfg(windows)]
pub mod git_working_copy;
#[cfg(windows)]
pub mod project_sessions;
#[cfg(windows)]
mod system;
#[cfg(windows)]
pub mod worktree_report;

#[cfg(windows)]
pub use system::global_shortcut;
#[cfg(windows)]
pub use system::home_folder;
