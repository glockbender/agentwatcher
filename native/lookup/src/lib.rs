//! Asks the machine about processes and answers: the twin of `AgentWatchLookup` in Swift. It holds
//! no rule about agents — which process is an agent's is `agent_watch_core::process` — and it
//! never fails loudly: a question the system will not answer is answered with nothing.
//!
//! Only Windows is asked so far (ADR-0039); on every other system each answer is nothing, and the
//! Swift sender still runs on macOS.

#![cfg_attr(not(windows), forbid(unsafe_code))]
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

mod system;

use std::cell::RefCell;
use std::collections::BTreeMap;

use agent_watch_core::Moment;
use agent_watch_core::process::{
    PathSpelling, ProcessSnapshot, ancestor_snapshots, command_line_arguments,
};

/// How this system spells a path and names a program, for the rules that read them.
pub const PATH_SPELLING: PathSpelling = system::PATH_SPELLING;

/// What one process says about itself, read through one handle.
#[derive(Debug, Clone, Default)]
struct Process {
    parent: Option<u32>,
    executable_path: Option<String>,
    /// When the system created it, in hundreds of nanoseconds since 1601 on Windows.
    created: Option<u64>,
}

/// The processes above this one, nearest first: its parent, its parent's parent, and so on,
/// until one the system will not open or one created after the process below it — a number the
/// system handed to somebody else.
pub fn ancestors() -> Vec<ProcessSnapshot> {
    let known: RefCell<BTreeMap<u32, Option<Process>>> = RefCell::new(BTreeMap::new());
    let process = |process_id: u32| -> Option<Process> {
        known
            .borrow_mut()
            .entry(process_id)
            .or_insert_with(|| system::process(process_id))
            .clone()
    };
    // The parent, unless it was created after its child: then the number is somebody else's.
    let parent_of = |process_id: u32| -> Option<u32> {
        let child = process(process_id)?;
        let parent = child.parent.filter(|parent| *parent != process_id)?;
        let older = match (process(parent)?.created, child.created) {
            (Some(parent_created), Some(child_created)) => parent_created <= child_created,
            _ => true,
        };
        older.then_some(parent)
    };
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
                None,
                PATH_SPELLING,
            )
        },
        |process_id| {
            parent_of(u32::try_from(process_id).ok()?).and_then(|id| i32::try_from(id).ok())
        },
    )
}

/// When the system created this process, or `None` when it will not say.
pub fn start_time(process_id: i32) -> Option<Moment> {
    let created = system::process(u32::try_from(process_id).ok()?)?.created?;
    system::moment(created)
}

/// The arguments the process was started with, the program first, or `None` when the system will
/// not say.
pub fn command_arguments(process_id: i32) -> Option<Vec<String>> {
    system::command_line(u32::try_from(process_id).ok()?).map(|line| command_line_arguments(&line))
}
