//! The event log: one line for each thing that reached the app, and how much of it is kept.
//!
//! The lines are written to a file and shown in a window, and both are bounded: an entry is
//! cut to a kilobyte and kept on one line, the window holds the last 500, and the file is
//! appended to until it holds twice that, then rewritten with the last 500. Nothing here
//! touches the file. `EventLog` says what to do with it next and is told how that went; the
//! clock that stamps an entry is the caller's too.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::event::EventEnvelope;
use crate::wire::{HookIngressRequest, control};

/// How many entries the window keeps and a rewritten file holds.
pub const MAXIMUM_ENTRY_COUNT: usize = 500;

/// How long an entry may be, in bytes of UTF-8, its `…` included.
pub const MAXIMUM_ENTRY_BYTE_COUNT: usize = 1024;

/// How large the file may grow, and how much of its end is read back when the app starts.
pub const MAXIMUM_FILE_BYTE_COUNT: usize = 1024 * 1024;

/// How far the file runs past `MAXIMUM_ENTRY_COUNT` before it is rewritten. Trimming on every
/// entry meant rewriting the whole file for each event; letting it grow to twice the cap is one
/// rewrite per `MAXIMUM_ENTRY_COUNT` events and an appended line for the rest.
const MAXIMUM_LINES_ON_DISK: usize = MAXIMUM_ENTRY_COUNT * 2;

/// What the log says when there is no address to listen on, or the listener would not start.
/// The app runs on without it: monitoring is fail-open.
pub const LISTENER_UNAVAILABLE: &str = "Local hook listener is unavailable";

/// What the log says once the listener has started.
pub const LISTENING: &str = "Listening for local hook events";

/// What the log says about bytes that were no request at all.
pub const REJECTED_MALFORMED: &str = "Rejected malformed local hook event";

/// What the log says about a request that became no event.
pub const REJECTED_UNSUPPORTED: &str = "Rejected unsupported local hook event";

/// The settings' row about the log: its title, its button
/// while the log's window is away and while it is open, and the note under it.
pub const ROW_TITLE: &str = "Event log";
pub const SHOW_TITLE: &str = "Show Event Log";
pub const HIDE_TITLE: &str = "Hide Event Log";
pub const ROW_FOOTNOTE: &str = "Every hook event Agent Watch receives, as it arrives.";

/// The title of the log's own window.
pub const WINDOW_TITLE: &str = "Agent Watch Event Debug";

/// One log line per accepted event, naming the session it belongs to: `Claude · id ·
/// activityStarted shell · call · from agent`.
///
/// Both identifiers are the hashed labels that crossed the wire, not raw ones: the sender
/// replaced them before sending, and this log is on disk. The agent is named because a session
/// running several subagents produces one dialog among a stream of unrelated calls, and the
/// question a reader comes with is which of them it belonged to.
pub fn describe(event: &EventEnvelope) -> String {
    let mut kind = event.kind.name().to_owned();
    if let Some(activity_kind) = event.activity_kind {
        kind.push(' ');
        kind.push_str(activity_kind.name());
    }
    let mut parts = vec![event.source.short_name(), event.session_id.as_str(), &kind];
    if let Some(activity_id) = &event.activity_id {
        parts.push(activity_id);
    }
    let from = event
        .agent_id
        .as_ref()
        .map(|agent_id| format!("from {agent_id}"));
    if let Some(from) = &from {
        parts.push(from);
    }
    parts.join(" · ")
}

/// What to do with one thing that arrived on the channel — a request, or `None` for bytes that
/// were none — and what the log says about it: `None` when it was a second copy of the app
/// asking this one to show itself, which `reveal` does and nothing logs. `ingest` hands a
/// request to the sessions and answers with the event it became, if any.
pub fn handle(
    arrived: Option<&HookIngressRequest>,
    ingest: impl FnOnce(&HookIngressRequest) -> Option<EventEnvelope>,
    reveal: impl FnOnce(),
) -> Option<String> {
    let Some(request) = arrived else {
        return Some(REJECTED_MALFORMED.to_owned());
    };
    if control::is_reveal_existing_instance(request) {
        reveal();
        return None;
    }
    Some(ingest(request).map_or_else(|| REJECTED_UNSUPPORTED.to_owned(), |event| describe(&event)))
}

/// `entry` cut to `MAXIMUM_ENTRY_BYTE_COUNT` bytes, with `…` where it was cut, and on one line:
/// every carriage return and line feed is a space. Cut at a character, never inside one.
pub fn bounded_entry(entry: &str) -> String {
    let shortened = entry.len() > MAXIMUM_ENTRY_BYTE_COUNT;
    let kept = if shortened {
        let mut end = MAXIMUM_ENTRY_BYTE_COUNT - '…'.len_utf8();
        while !entry.is_char_boundary(end) {
            end -= 1;
        }
        entry.get(..end).unwrap_or_default()
    } else {
        entry
    };
    let mut text = kept.replace(['\r', '\n'], " ");
    if shortened {
        text.push('…');
    }
    text
}

/// An entry as the log keeps it: the time the caller formatted, two spaces and the message,
/// each bounded.
pub fn entry(time: &str, message: &str) -> String {
    bounded_entry(&format!("{time}  {}", bounded_entry(message)))
}

/// Where in a file of `size` bytes reading back starts: its last `MAXIMUM_FILE_BYTE_COUNT`.
pub fn tail_offset(size: u64) -> u64 {
    size.saturating_sub(MAXIMUM_FILE_BYTE_COUNT as u64)
}

/// What the end of the file holds when the app starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredLog {
    /// Its lines, each bounded, oldest first.
    pub entries: Vec<String>,
    /// Whether the file should be written again: it was larger than what was read, held more
    /// lines than it may, or held a line that is not as the log would write it.
    pub needs_rewrite: bool,
}

/// The lines in `tail`, the bytes read from `tail_offset` on. A `cut` tail — one that does not
/// start at the beginning of the file — may start inside a line or a character, so everything
/// up to its first line feed is dropped.
///
/// Invalid UTF-8 becomes U+FFFD, a line ends at a line feed —
/// but not at one after a carriage return, which the Mac app reads as one character with it — and an
/// empty line is no entry.
pub fn stored_entries(tail: &[u8], cut: bool) -> StoredLog {
    let bytes = if cut {
        tail.iter()
            .position(|byte| *byte == b'\n')
            .and_then(|end| tail.get(end + 1..))
            .unwrap_or_default()
    } else {
        tail
    };
    let text = String::from_utf8_lossy(bytes);
    let mut raw = Vec::new();
    let mut start = 0;
    let mut previous = None;
    for (offset, character) in text.char_indices() {
        if character == '\n' && previous != Some('\r') {
            raw.extend(text.get(start..offset));
            start = offset + 1;
        }
        previous = Some(character);
    }
    raw.extend(text.get(start..));
    raw.retain(|line| !line.is_empty());
    let entries: Vec<String> = raw.iter().map(|line| bounded_entry(line)).collect();
    let needs_rewrite = cut
        || raw.len() > MAXIMUM_LINES_ON_DISK
        || raw.iter().zip(&entries).any(|(line, entry)| line != entry);
    StoredLog {
        entries,
        needs_rewrite,
    }
}

/// What to do with the file after an entry was added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskStep {
    /// Nothing: a rewrite failed, and the file waits.
    Nothing,
    /// Add this line, its line feed included, to the end of the file if `fits` says it may go
    /// there, and say how it went with `appended`.
    Append(String),
    /// Replace the file with this and say how it went with `rewritten`.
    Rewrite(String),
}

/// Whether `line` may be added to a file of `size` bytes without passing the cap.
pub fn fits(size: u64, line: &str) -> bool {
    has_room(size, line.len() as u64)
}

/// Whether a file of `size` bytes may grow by `bytes` without passing the cap.
pub fn has_room(size: u64, bytes: u64) -> bool {
    size.saturating_add(bytes) <= MAXIMUM_FILE_BYTE_COUNT as u64
}

/// What to do with the file when an entry arrives, for whoever keeps the entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStep {
    Nothing,
    Append,
    Rewrite,
}

/// What the file is known to hold, and whether it waits after a rewrite that failed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCount {
    pub lines_on_disk: usize,
    /// Entries still to come before a failed rewrite is tried again, or `None` when the last
    /// one worked. Without it a disk that refuses the rewrite — full, or read-only — had the
    /// whole log written out again for every event, each time for nothing.
    #[serde(default)]
    entries_before_retry: Option<usize>,
}

impl FileCount {
    pub fn opened(lines_on_disk: usize) -> Self {
        Self {
            lines_on_disk,
            entries_before_retry: None,
        }
    }

    /// An entry arrived: what the file needs.
    pub fn next_step(&mut self) -> FileStep {
        if let Some(waiting) = self.entries_before_retry.filter(|waiting| *waiting > 0) {
            // Nothing reaches the disk meanwhile: an append would be the growth the failed
            // rewrite was meant to stop. The window still has every entry.
            self.entries_before_retry = Some(waiting - 1);
            return FileStep::Nothing;
        }
        if self.lines_on_disk < MAXIMUM_LINES_ON_DISK {
            FileStep::Append
        } else {
            FileStep::Rewrite
        }
    }

    /// The entry got to the end of the file.
    pub fn appended(&mut self) {
        self.lines_on_disk += 1;
    }

    /// The rewrite with `entries` lines went through, or it did not. A failed one keeps the old
    /// count, so it cannot open an allowance to append, and waits as many entries as a working
    /// log waits between two rewrites before it is tried again.
    pub fn rewritten(&mut self, succeeded: bool, entries: usize) {
        if succeeded {
            *self = Self::opened(entries);
        } else {
            self.entries_before_retry = Some(MAXIMUM_ENTRY_COUNT);
        }
    }
}

/// The window's entries and what the file is known to hold.
///
/// Only a log with a file has one of these: without a file no entries are kept at all, so the
/// caller adds nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventLog {
    entries: VecDeque<String>,
    file: FileCount,
}

impl EventLog {
    /// The log as the file left it, and the file's new contents when it should be rewritten —
    /// say how that went with `rewritten`.
    pub fn opened(stored: StoredLog) -> (Self, Option<String>) {
        let lines_on_disk = stored.entries.len();
        let skipped = lines_on_disk.saturating_sub(MAXIMUM_ENTRY_COUNT);
        let log = Self {
            entries: stored.entries.into_iter().skip(skipped).collect(),
            file: FileCount::opened(lines_on_disk),
        };
        let rewrite = stored.needs_rewrite.then(|| log.contents());
        (log, rewrite)
    }

    /// The entries the window shows, oldest first.
    pub fn recent_entries(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    /// How many lines the file is known to hold.
    pub fn stored_line_count(&self) -> usize {
        self.file.lines_on_disk
    }

    /// Adds `entry`, bounded, and says what the file needs.
    pub fn append(&mut self, entry: &str) -> DiskStep {
        let entry = bounded_entry(entry);
        self.entries.push_back(entry.clone());
        while self.entries.len() > MAXIMUM_ENTRY_COUNT {
            self.entries.pop_front();
        }
        match self.file.next_step() {
            FileStep::Nothing => DiskStep::Nothing,
            FileStep::Append => DiskStep::Append(format!("{entry}\n")),
            FileStep::Rewrite => DiskStep::Rewrite(self.contents()),
        }
    }

    /// The line `append` asked for got to the end of the file, or did not — then the file is
    /// rewritten, which also brings back a file somebody deleted, and this is what goes in it.
    pub fn appended(&mut self, succeeded: bool) -> Option<String> {
        if succeeded {
            self.file.appended();
            None
        } else {
            Some(self.contents())
        }
    }

    /// The rewrite went through, or it did not (`FileCount::rewritten`).
    pub fn rewritten(&mut self, succeeded: bool) {
        self.file.rewritten(succeeded, self.entries.len());
    }

    fn contents(&self) -> String {
        let mut contents = self
            .entries
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        contents.push('\n');
        contents
    }
}
