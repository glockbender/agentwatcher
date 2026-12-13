//! Asks the machine about processes, and about the account's home, and answers: the twin of
//! `AgentWatchLookup` in Swift. It holds
//! no rule about agents — which process is an agent's is `agent_watch_core::process` — and it
//! never fails loudly: a question the system will not answer is answered with nothing.
//!
//! Windows and macOS are asked (ADR-0039), each in its own module of `system`, the only places of
//! the package allowed `unsafe`. On every other system each answer is nothing.

#![cfg_attr(not(any(windows, target_os = "macos")), forbid(unsafe_code))]
// A panic would end the hook with an error and a message; nothing here may be able to.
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
pub mod exit_watcher;
pub mod resource_sampler;
mod system;

use std::cell::RefCell;
use std::collections::BTreeMap;

use agent_watch_core::Moment;
use agent_watch_core::process::{PathSpelling, ProcessSnapshot, ancestor_snapshots};

/// How this system spells a path and names a program, for the rules that read them.
pub const PATH_SPELLING: PathSpelling = system::PATH_SPELLING;

/// What one process says about itself.
#[derive(Debug, Clone, Default)]
struct Process {
    parent: Option<u32>,
    executable_path: Option<String>,
    /// When the system created it, in the system's own count: `system::moment` reads it.
    created: Option<u64>,
    /// The name the process runs under, as the kernel keeps it, for a process it names no path
    /// for.
    command_name: Option<String>,
}

/// The processes above this one, nearest first: its parent, its parent's parent, and so on,
/// until one the system will not answer for. Where a process keeps a number its parent may no
/// longer hold, as on Windows, the walk also stops at a parent created after its child.
pub fn ancestors() -> Vec<ProcessSnapshot> {
    let known: RefCell<BTreeMap<u32, Option<Process>>> = RefCell::new(BTreeMap::new());
    let process = |process_id: u32| -> Option<Process> {
        known
            .borrow_mut()
            .entry(process_id)
            .or_insert_with(|| system::process(process_id))
            .clone()
    };
    let parent_of = |process_id: u32| living_parent(process_id, &process);
    let Some(first) = parent_of(std::process::id()).and_then(|id| i32::try_from(id).ok()) else {
        return Vec::new();
    };
    ancestor_snapshots(
        first,
        |process_id| {
            let found = process(u32::try_from(process_id).ok()?)?;
            ProcessSnapshot::from_system_spelled(
                process_id,
                found.executable_path.as_deref(),
                found.command_name.as_deref(),
                PATH_SPELLING,
            )
        },
        |process_id| {
            parent_of(u32::try_from(process_id).ok()?).and_then(|id| i32::try_from(id).ok())
        },
    )
}

/// The process that started this one, or `None` when the system will not say or when, as on
/// Windows, the number it keeps now belongs to a process created after this one.
pub fn parent(process_id: i32) -> Option<i32> {
    let found = living_parent(u32::try_from(process_id).ok()?, &system::process)?;
    i32::try_from(found).ok()
}

/// The parent a process names, unless that is the process itself or, where a parent's number may
/// since have gone to another, a process created after it.
fn living_parent(process_id: u32, process: &impl Fn(u32) -> Option<Process>) -> Option<u32> {
    let child = process(process_id)?;
    let parent = child.parent.filter(|parent| *parent != process_id)?;
    if !system::PARENT_NUMBER_MAY_BE_STALE {
        return Some(parent);
    }
    let older = match (process(parent)?.created, child.created) {
        (Some(parent_created), Some(child_created)) => parent_created <= child_created,
        _ => true,
    };
    older.then_some(parent)
}

/// The home folder the system keeps for this account, whatever `HOME` says, on macOS; `None`
/// elsewhere and when the system will not say. The app on macOS reads its folders from this one
/// (Foundation's `homeDirectoryForCurrentUser`, unless `CFFIXED_USER_HOME` moves it), and a hook
/// that wants to meet it has to as well.
#[cfg(target_os = "macos")]
pub fn account_home() -> Option<std::path::PathBuf> {
    // Asked once: the directory service may be slow to answer, and the answer does not change.
    static HOME: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    HOME.get_or_init(system::account_home).clone()
}

/// See the macOS version: no other system is asked.
#[cfg(not(target_os = "macos"))]
pub fn account_home() -> Option<std::path::PathBuf> {
    None
}

/// When the system created this process, or `None` when it will not say.
pub fn start_time(process_id: i32) -> Option<Moment> {
    let created = system::process(u32::try_from(process_id).ok()?)?.created?;
    system::moment(created)
}

/// The arguments the process was started with, the program first, or `None` when the system will
/// not say.
pub fn command_arguments(process_id: i32) -> Option<Vec<String>> {
    system::arguments(u32::try_from(process_id).ok()?)
}
