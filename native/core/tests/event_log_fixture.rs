//! The event log against what the Swift app wrote: `Fixtures/EventLog`, recorded by
//! `EventLogFixtureTests` on macOS 27.2 with a real file, by the app's own rules — those it had
//! before the log's texts moved to the core in step 3.6 of the Windows plan. The line about each
//! event, each bounded and stamped entry, and the window and the file after every step of each
//! scenario are compared as Swift left them.
//!
//! `Disk` plays the file as the Swift app's file handle does: an append is refused when the file
//! is gone or would pass its size, a rewrite when the folder refuses new files.

use std::path::PathBuf;

use agent_watch_core::event::{EventEnvelope, EventKind};
use agent_watch_core::event_log::{
    DiskStep, EventLog, MAXIMUM_FILE_BYTE_COUNT, bounded_entry, describe, entry, fits,
    stored_entries, tail_offset,
};
use agent_watch_core::session::ActivityKind;
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use serde_json::{Value, json};

fn recorded(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/EventLog")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).expect("JSON")
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a text: {value:?}"))
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn cases(name: &str) -> Vec<Value> {
    match recorded(name) {
        Value::Array(cases) => cases,
        other => panic!("{name} is no list: {other}"),
    }
}

#[test]
fn the_line_about_every_event_is_as_in_swift() {
    let lines = cases("lines.json");
    assert_eq!(lines.len(), 11 + ActivityKind::ALL.len() + 3);
    for case in &lines {
        let source: AgentSource = serde_json::from_value(case["source"].clone()).expect("source");
        let kind = EventKind::named(text(&case["kind"])).expect("a kind the core spells");
        let mut event = EventEnvelope::new(
            source,
            text(&case["sessionID"]),
            kind,
            Moment::from_unix_seconds(0),
        );
        event.activity_kind = case["activityKind"]
            .as_str()
            .map(|name| ActivityKind::named(name).expect("an activity the core spells"));
        event.activity_id = optional(&case["activityID"]);
        event.agent_id = optional(&case["agentID"]);
        assert_eq!(describe(&event), text(&case["line"]), "{case}");
    }
    let recorded: std::collections::BTreeSet<&str> =
        lines.iter().map(|case| text(&case["kind"])).collect();
    let spelled: std::collections::BTreeSet<&str> =
        EventKind::ALL.iter().map(|kind| kind.name()).collect();
    assert_eq!(
        recorded, spelled,
        "every kind, and only those, has a recorded line"
    );
}

#[test]
fn every_entry_is_bounded_as_in_swift() {
    let entries = cases("entries.json");
    assert_eq!(entries.len(), 39);
    for case in &entries {
        let entry = text(&case["entry"]);
        assert_eq!(
            bounded_entry(entry),
            text(&case["bounded"]),
            "{} bytes",
            entry.len()
        );
    }
}

#[test]
fn every_stamped_entry_is_as_in_swift() {
    let stamped = cases("stamped.json");
    assert_eq!(stamped.len(), 36);
    for case in &stamped {
        let message = text(&case["message"]);
        assert_eq!(
            entry(text(&case["time"]), message),
            text(&case["entry"]),
            "{} bytes at {:?}",
            message.len(),
            case["time"]
        );
    }
}

/// The file, as the Swift app's file handle and atomic write treat it.
#[derive(Default)]
struct Disk {
    file: Option<Vec<u8>>,
    refuses_rewrites: bool,
}

impl Disk {
    /// The log as the app opens it: the last megabyte read back, the file rewritten when asked.
    fn open(&mut self) -> EventLog {
        let file = self.file.clone().unwrap_or_default();
        let offset = usize::try_from(tail_offset(file.len() as u64)).expect("offset");
        let end = file.len().min(offset + MAXIMUM_FILE_BYTE_COUNT);
        let (mut log, rewrite) = EventLog::opened(stored_entries(&file[offset..end], offset > 0));
        if let Some(contents) = rewrite {
            self.rewrite(&mut log, contents);
        }
        log
    }

    fn append(&mut self, log: &mut EventLog, entry: &str) {
        match log.append(entry) {
            DiskStep::Nothing => {}
            DiskStep::Append(line) => {
                let added = match &mut self.file {
                    Some(file) if fits(file.len() as u64, &line) => {
                        file.extend_from_slice(line.as_bytes());
                        true
                    }
                    _ => false,
                };
                if let Some(contents) = log.appended(added) {
                    self.rewrite(log, contents);
                }
            }
            DiskStep::Rewrite(contents) => self.rewrite(log, contents),
        }
    }

    fn rewrite(&mut self, log: &mut EventLog, contents: String) {
        if self.refuses_rewrites {
            log.rewritten(false);
        } else {
            self.file = Some(contents.into_bytes());
            log.rewritten(true);
        }
    }
}

/// What a fixture's file starts as, or what somebody else adds to it.
fn bytes(parts: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    for part in parts.as_array().expect("parts") {
        if let Some(text) = part["text"].as_str() {
            bytes.extend_from_slice(text.as_bytes());
        } else if let Some(hex) = part["hex"].as_str() {
            bytes.extend(
                hex.split(' ')
                    .map(|byte| u8::from_str_radix(byte, 16).expect("hex")),
            );
        } else {
            let count = part["count"].as_u64().expect("count");
            let width = usize::try_from(part["width"].as_u64().expect("width")).expect("width");
            for index in 0..count {
                let number = format!("line {index:05} ");
                let pad = width.saturating_sub(number.len() + 1);
                bytes.extend_from_slice(format!("{number}{}\n", "x".repeat(pad)).as_bytes());
            }
        }
    }
    bytes
}

/// A list as the fixture gives it: whole up to twelve, else its count, first three and last three.
fn listing<'a>(all: impl Iterator<Item = &'a str>) -> Value {
    let all: Vec<&str> = all.collect();
    let items: Vec<&str> = if all.len() <= 12 {
        all.clone()
    } else {
        all[..3]
            .iter()
            .chain(&all[all.len() - 3..])
            .copied()
            .collect()
    };
    json!({ "count": all.len(), "items": items })
}

fn state(log: &EventLog, disk: &Disk) -> Value {
    let mut state = json!({
        "storedLineCount": log.stored_line_count(),
        "recent": listing(log.recent_entries()),
    });
    if let Some(file) = &disk.file {
        let text = String::from_utf8_lossy(file);
        state["file"] = listing(text.split('\n').filter(|line| !line.is_empty()));
        state["fileBytes"] = json!(file.len());
    }
    state
}

#[test]
fn the_file_is_kept_as_in_swift() {
    let runs = cases("file.json");
    assert_eq!(runs.len(), 25);
    for run in &runs {
        let name = text(&run["name"]);
        let mut disk = Disk {
            file: (!run["file"].is_null()).then(|| bytes(&run["file"])),
            refuses_rewrites: false,
        };
        let mut log = disk.open();
        let mut states = vec![state(&log, &disk)];
        let mut number = 0;
        for step in run["steps"].as_array().expect("steps") {
            if let Some(count) = step["append"].as_u64() {
                for _ in 0..count {
                    number += 1;
                    disk.append(&mut log, &format!("entry {number:05}"));
                }
            } else if let Some(entry) = step["appendText"].as_str() {
                disk.append(&mut log, entry);
            } else if !step["grow"].is_null() {
                disk.file
                    .as_mut()
                    .expect("a file to grow")
                    .extend(bytes(&step["grow"]));
            } else if !step["deleteFile"].is_null() {
                disk.file = None;
            } else if let Some(refuses) = step["refuseRewrites"].as_bool() {
                disk.refuses_rewrites = refuses;
            } else if !step["reopen"].is_null() {
                log = disk.open();
            } else {
                panic!("{name}: a step the test does not know: {step}");
            }
            states.push(state(&log, &disk));
        }
        let expected = run["states"].as_array().expect("states");
        assert_eq!(states.len(), expected.len(), "{name}");
        for (index, (state, expected)) in states.iter().zip(expected).enumerate() {
            assert_eq!(state, expected, "{name}, after step {index}");
        }
    }
}
