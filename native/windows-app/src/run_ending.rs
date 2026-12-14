//! What a yes to "end this run?" sends on Windows (ADR-0051): the run's own process is
//! terminated, and nothing else. Windows has no request to stop that a program may answer, as
//! `SIGTERM` is on macOS, so the run writes no `SessionEnd`; the watch on its process closes the
//! row. Processes the run started are left running.
//!
//! The process is opened once, asked through that handle when it started, and terminated through
//! the same handle: a number handed to a younger process in between is refused, never ended.

use agent_watch_core::Moment;
use agent_watch_core::end_agent_question::may_terminate;

/// How an ending went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnding {
    /// The process was terminated.
    Ended,
    /// The number is one no ending may reach: zero, one, negative or this app's own.
    Refused,
    /// No process holds the number, or this account may not end it.
    Gone,
    /// The process holding the number started after the run was last heard from: it is
    /// somebody else's.
    Younger,
    /// Windows refused to terminate it.
    Failed,
}

/// Terminates the process `process_id` if it started no later than `not_started_after`, the
/// moment its run was last heard from.
pub fn end_run(process_id: i32, not_started_after: Moment) -> RunEnding {
    let own = i32::try_from(std::process::id()).unwrap_or(i32::MAX);
    if !may_terminate(process_id, own) {
        return RunEnding::Refused;
    }
    u32::try_from(process_id).map_or(RunEnding::Refused, |process_id| {
        crate::system::terminate(process_id, not_started_after)
    })
}
