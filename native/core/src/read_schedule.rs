//! When a session's transcript should next be read.

use std::time::Duration;

use crate::time::Moment;

/// When the transcript should next be read.
///
/// A hook pulls the next read towards itself, so the file is looked at just after something
/// happened rather than up to a whole interval later, as a fixed timer would.
///
/// The three intervals answer three different questions, and all three are needed: `floor`
/// stops a burst of hooks from causing a read each, `idle` covers what no hook reports at all
/// — an interrupted turn under Claude, and the successful end of a tool call, which no
/// registered hook announces — and `coalesce_window` gives hooks arriving together one read
/// between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TranscriptReadSchedule {
    /// The shortest gap allowed between two reads.
    pub floor: Duration,
    /// The longest the reader may go without looking at all.
    ///
    /// Must be longer than `floor`. Equal to it, `next_read` would always answer
    /// `last_read_at + floor` and a hook could never change anything — the schedule would be
    /// the fixed timer it replaces.
    pub idle: Duration,
    /// How long to wait after a hook, so hooks arriving together cause one read.
    ///
    /// Not a wait for the agent to finish writing: measured on this project's own transcript, the
    /// record is already readable before its hook fires, because the hook spends its first
    /// moments merely starting a process.
    pub coalesce_window: Duration,
}

impl TranscriptReadSchedule {
    /// The moment of the next read, from the last one and the most recent hook.
    ///
    /// Deliberately takes no "now": the answer depends only on what has already happened, and
    /// whether that moment has arrived is the caller's question, not this one's. Before the
    /// first read, `last_read_at` is the scheduling anchor, not a hook boundary already
    /// consumed — which is what `is_first_read` says.
    pub fn next_read(
        &self,
        last_read_at: Moment,
        last_hook_at: Option<Moment>,
        is_first_read: bool,
    ) -> Moment {
        let deadline = last_read_at.after(self.idle);
        match last_hook_at {
            // Never later than the deadline: a hook is a reason to read sooner, and one
            // arriving just before a read was due must not postpone it.
            Some(last_hook_at) if is_first_read || last_hook_at > last_read_at => deadline.min(
                last_hook_at
                    .after(self.coalesce_window)
                    .max(last_read_at.after(self.floor)),
            ),
            _ => deadline,
        }
    }
}
