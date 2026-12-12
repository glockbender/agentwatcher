//! The event log's text rules, for a shell that asks through the bridge (`event_log`).
//!
//! The shell keeps the file and when to write it; the core says what a line about an event
//! reads, what an entry is once stamped and bounded, and what a file read back at launch holds.
//! Entries are bounded in batches, so the window filling with five hundred of them is one call.

use serde_json::{Value, json};

use crate::event::EventEnvelope;
use crate::event_log::{bounded_entry, describe, entry, stored_entries};

/// The line about one accepted event.
pub(crate) fn event_line(event: &EventEnvelope) -> Value {
    json!(describe(event))
}

/// A message stamped with the time the shell formatted, and bounded.
pub(crate) fn log_entry(time: &str, message: &str) -> Value {
    json!(entry(time, message))
}

/// Each entry bounded, in order.
pub(crate) fn bounded_entries(entries: &[String]) -> Value {
    json!(
        entries
            .iter()
            .map(|entry| bounded_entry(entry))
            .collect::<Vec<_>>()
    )
}

/// The lines in a tail of the file and whether the file should be written again.
pub(crate) fn stored(tail: &[u8], cut: bool) -> Value {
    let log = stored_entries(tail, cut);
    json!({ "entries": log.entries, "needsRewrite": log.needs_rewrite })
}
