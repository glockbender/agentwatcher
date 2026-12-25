//! The event log's text rules, for a shell that asks through the bridge (`event_log`).
//!
//! The shell keeps the entries and the file; the core says what a line about an event reads,
//! what an entry is once stamped and bounded, what a file read back at launch holds, and what
//! the file needs when an entry arrives. What it knows of the file (`FileCount`) travels with
//! each question and comes back with the answer.
//! Entries are bounded in batches, so the window filling with five hundred of them is one call.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::event::EventEnvelope;
use crate::event_log::{self, FileCount, FileStep, bounded_entry, describe, entry, stored_entries};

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

/// One question about the log's file, or about its words, named by its rule.
#[derive(Debug, Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Everything the log says and its limits.
    Words,
    /// A file of `lines` lines was read back.
    Opened { lines: usize },
    /// An entry of `bytes`, its line feed included, arrived for a file of `size`, `None` for a
    /// file that cannot be opened.
    Next {
        file: FileCount,
        #[serde(default)]
        size: Option<u64>,
        bytes: u64,
    },
    /// The entry reached the end of the file.
    Appended { file: FileCount },
    /// A rewrite with `entries` lines went through or did not.
    Rewritten {
        file: FileCount,
        succeeded: bool,
        entries: usize,
    },
}

pub(crate) fn answer(rule: &Rule) -> Value {
    match *rule {
        Rule::Words => json!({
            "maximumEntryCount": event_log::MAXIMUM_ENTRY_COUNT,
            "maximumFileByteCount": event_log::MAXIMUM_FILE_BYTE_COUNT,
            "listenerUnavailable": event_log::LISTENER_UNAVAILABLE,
            "listening": event_log::LISTENING,
            "rejectedMalformed": event_log::REJECTED_MALFORMED,
            "rejectedUnsupported": event_log::REJECTED_UNSUPPORTED,
            "rowTitle": event_log::ROW_TITLE,
            "show": event_log::SHOW_TITLE,
            "hide": event_log::HIDE_TITLE,
            "rowFootnote": event_log::ROW_FOOTNOTE,
            "windowTitle": event_log::WINDOW_TITLE,
        }),
        Rule::Opened { lines } => json!(FileCount::opened(lines)),
        Rule::Next {
            mut file,
            size,
            bytes,
        } => {
            let step = match file.next_step() {
                FileStep::Append if !size.is_some_and(|size| event_log::has_room(size, bytes)) => {
                    FileStep::Rewrite
                }
                step => step,
            };
            json!({ "step": step, "file": file })
        }
        Rule::Appended { mut file } => {
            file.appended();
            json!(file)
        }
        Rule::Rewritten {
            mut file,
            succeeded,
            entries,
        } => {
            file.rewritten(succeeded, entries);
            json!(file)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(rule: Value) -> Value {
        answer(&serde_json::from_value(rule).unwrap())
    }

    #[test]
    fn a_line_goes_to_the_end_of_a_file_it_fits_and_otherwise_the_file_is_rewritten() {
        let file = ask(json!({ "rule": "opened", "lines": 3 }));
        let step = |size: Value| {
            ask(json!({ "rule": "next", "file": file, "size": size, "bytes": 10 }))["step"].clone()
        };
        let full = event_log::MAXIMUM_FILE_BYTE_COUNT;
        assert_eq!(step(json!(full - 10)), "append");
        assert_eq!(step(json!(full - 9)), "rewrite");
        assert_eq!(step(Value::Null), "rewrite", "somebody deleted the file");
        let grown = ask(json!({ "rule": "appended", "file": file }));
        assert_eq!(grown["linesOnDisk"], 4);
    }

    #[test]
    fn a_failed_rewrite_waits_and_the_file_it_travels_in_remembers_that() {
        let file = ask(json!({ "rule": "opened", "lines": 1000 }));
        let next =
            |file: &Value| ask(json!({ "rule": "next", "file": file, "size": 5, "bytes": 10 }));
        assert_eq!(next(&file)["step"], "rewrite");
        let mut file = ask(json!({
            "rule": "rewritten", "file": file, "succeeded": false, "entries": 500
        }));
        for _ in 0..event_log::MAXIMUM_ENTRY_COUNT {
            let answer = next(&file);
            assert_eq!(answer["step"], "nothing");
            file = answer["file"].clone();
        }
        let answer = next(&file);
        assert_eq!(answer["step"], "rewrite");
        let file = ask(json!({
            "rule": "rewritten", "file": answer["file"], "succeeded": true, "entries": 500
        }));
        assert_eq!(file, ask(json!({ "rule": "opened", "lines": 500 })));
    }
}
