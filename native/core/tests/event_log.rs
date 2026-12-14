//! The event log's line about each event and how much of the log is kept. The cases named after
//! `HookIngressControllerTests` and `EventDebugLogTests` are those cases; `Disk` plays the file,
//! doing what the log asks and answering how it went, as the Swift app's file handle does.

use std::collections::BTreeMap;

use agent_watch_core::event::{EventEnvelope, EventKind};
use agent_watch_core::event_log::{
    DiskStep, EventLog, LISTENER_UNAVAILABLE, LISTENING, MAXIMUM_ENTRY_BYTE_COUNT,
    MAXIMUM_ENTRY_COUNT, MAXIMUM_FILE_BYTE_COUNT, REJECTED_MALFORMED, REJECTED_UNSUPPORTED,
    StoredLog, bounded_entry, describe, entry, fits, handle, stored_entries, tail_offset,
};
use agent_watch_core::json::JsonValue;
use agent_watch_core::session::{ActivityKind, UserInputRequestKind};
use agent_watch_core::time::Moment;
use agent_watch_core::wire::{AgentSource, HookIngressRequest, control};

/// The log's file. A refused rewrite is a folder nothing can be created in: appending to the
/// file that is there still works, as it does on a Mac.
#[derive(Default)]
struct Disk {
    file: Option<Vec<u8>>,
    refuses_rewrites: bool,
}

impl Disk {
    fn holding(text: &str) -> Self {
        Self {
            file: Some(text.as_bytes().to_vec()),
            refuses_rewrites: false,
        }
    }

    fn open(&mut self) -> EventLog {
        let file = self.file.clone().unwrap_or_default();
        let offset = usize::try_from(tail_offset(file.len() as u64)).unwrap();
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

    fn bytes(&self) -> &[u8] {
        self.file.as_deref().unwrap_or_default()
    }

    fn lines(&self) -> Vec<String> {
        String::from_utf8(self.bytes().to_vec())
            .unwrap()
            .split('\n')
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

fn recent(log: &EventLog) -> Vec<&str> {
    log.recent_entries().collect()
}

fn request() -> HookIngressRequest {
    HookIngressRequest::new(
        AgentSource::Claude,
        "UserPromptSubmit",
        JsonValue::Object(BTreeMap::from([(
            "session_id".to_owned(),
            JsonValue::string("id_session"),
        )])),
    )
}

fn event(kind: EventKind) -> EventEnvelope {
    EventEnvelope::new(
        AgentSource::Claude,
        "id_session",
        kind,
        Moment::from_unix_seconds(5000),
    )
}

// MARK: - The line about each event

#[test]
fn an_accepted_event_is_handed_over_and_named_in_the_log() {
    let mut ingested = Vec::new();
    let line = handle(
        Some(&request()),
        |request| {
            ingested.push(request.clone());
            Some(event(EventKind::TurnStarted))
        },
        || panic!("nothing asked to be shown"),
    );
    assert_eq!(ingested, [request()]);
    assert_eq!(line.as_deref(), Some("Claude · id_session · turnStarted"));
}

#[test]
fn the_log_names_the_subagent_an_event_came_from() {
    let mut main_thread = event(EventKind::UserInputRequired);
    main_thread.user_input_request_kind = Some(UserInputRequestKind::Approval);
    let mut subagent = main_thread.clone();
    subagent.agent_id = Some("id_reviewer".to_owned());
    assert_eq!(
        describe(&main_thread),
        "Claude · id_session · userInputRequired"
    );
    assert_eq!(
        describe(&subagent),
        "Claude · id_session · userInputRequired · from id_reviewer"
    );
}

#[test]
fn a_malformed_event_is_refused_without_reaching_the_sessions() {
    let line = handle(
        None,
        |_| panic!("a malformed request must not reach the sessions"),
        || panic!("nothing asked to be shown"),
    );
    assert_eq!(line.as_deref(), Some(REJECTED_MALFORMED));
    assert_eq!(REJECTED_MALFORMED, "Rejected malformed local hook event");
}

#[test]
fn an_event_the_app_can_make_nothing_of_is_refused_out_loud() {
    let line = handle(Some(&request()), |_| None, || panic!("nothing asked"));
    assert_eq!(line.as_deref(), Some(REJECTED_UNSUPPORTED));
    assert_eq!(
        REJECTED_UNSUPPORTED,
        "Rejected unsupported local hook event"
    );
}

#[test]
fn the_reveal_message_shows_the_app_instead_of_becoming_a_session() {
    let mut revealed = 0;
    let line = handle(
        Some(&control::reveal_existing_instance_request()),
        |_| panic!("the reveal message is not a session event"),
        || revealed += 1,
    );
    assert_eq!(revealed, 1);
    assert_eq!(line, None);
}

/// The two lines about the listener itself. Whether it starts is the shell's; what the log
/// says then is the same on both systems.
#[test]
fn a_listener_that_cannot_start_leaves_the_app_running_and_says_so() {
    assert_eq!(LISTENER_UNAVAILABLE, "Local hook listener is unavailable");
    assert_eq!(LISTENING, "Listening for local hook events");
}

#[test]
fn a_call_is_named_by_its_kind_and_its_identifier() {
    let mut started = event(EventKind::ActivityStarted);
    started.activity_kind = Some(ActivityKind::BackgroundTask);
    started.activity_id = Some("toolu_1".to_owned());
    started.agent_id = Some("id_agent".to_owned());
    assert_eq!(
        describe(&started),
        "Claude · id_session · activityStarted backgroundTask · toolu_1 · from id_agent"
    );
    let mut ended = EventEnvelope::new(
        AgentSource::Codex,
        "id_thread",
        EventKind::ActivityCompleted,
        Moment::from_unix_seconds(5000),
    );
    ended.activity_id = Some("call_2".to_owned());
    assert_eq!(
        describe(&ended),
        "Codex · id_thread · activityCompleted · call_2"
    );
}

#[test]
fn every_kind_of_event_is_spelled_as_the_swift_app_spells_it() {
    let spelled: Vec<&str> = EventKind::ALL.iter().map(|kind| kind.name()).collect();
    assert_eq!(
        spelled,
        [
            "sessionStarted",
            "sessionEnded",
            "turnStarted",
            "activityStarted",
            "activityCompleted",
            "activityFailed",
            "userInputRequired",
            "turnCompleted",
            "turnFailed",
            "turnRateLimited",
            "turnInterrupted",
        ]
    );
}

// MARK: - How much is kept

#[test]
fn the_log_stays_bounded_without_rewriting_itself_on_every_entry() {
    let mut disk = Disk::default();
    let mut log = disk.open();
    let written = MAXIMUM_ENTRY_COUNT * 3;
    for index in 0..written {
        disk.append(&mut log, &format!("entry {index}"));
    }
    assert_eq!(recent(&log).len(), MAXIMUM_ENTRY_COUNT);
    assert_eq!(
        recent(&log).last().copied(),
        Some(format!("entry {}", written - 1).as_str())
    );
    // Twice the cap is the point at which it trims. Anything at the cap would mean it is
    // rewriting the whole file for each entry again.
    assert!(log.stored_line_count() <= MAXIMUM_ENTRY_COUNT * 2);
    assert!(log.stored_line_count() > MAXIMUM_ENTRY_COUNT);
    assert_eq!(disk.lines().len(), log.stored_line_count());
}

#[test]
fn a_reopened_log_shows_the_last_entries_of_the_file() {
    let mut disk = Disk::default();
    let mut first = disk.open();
    let written = MAXIMUM_ENTRY_COUNT + MAXIMUM_ENTRY_COUNT / 4;
    for index in 0..written {
        disk.append(&mut first, &format!("entry {index}"));
    }
    let reopened = disk.open();
    assert_eq!(recent(&reopened).len(), MAXIMUM_ENTRY_COUNT);
    assert_eq!(
        recent(&reopened).last().copied(),
        Some(format!("entry {}", written - 1).as_str())
    );
    assert_eq!(reopened.stored_line_count(), written);
}

#[test]
fn long_unicode_and_multiline_entries_stay_small_and_single_line() {
    let mut disk = Disk::default();
    let mut log = disk.open();
    disk.append(&mut log, &"🙂\n".repeat(10_000));
    let entry = recent(&log).last().copied().unwrap().to_owned();
    assert!(entry.len() <= 1024);
    assert!(!entry.contains('\n'));
    assert!(!entry.contains('\u{FFFD}'));
    assert!(entry.ends_with('…'));
}

#[test]
fn oversized_existing_file_is_compacted_on_open_and_external_growth_cannot_bypass_the_limit() {
    let oversized = format!("{}newest\n", "old entry\n".repeat(150_000));
    let mut disk = Disk::holding(&oversized);
    let mut log = disk.open();
    assert_eq!(recent(&log).last().copied(), Some("newest"));
    assert!(disk.bytes().len() <= 1_048_576);
    disk.file = Some(oversized.into_bytes());
    disk.append(&mut log, "after external growth");
    assert!(disk.bytes().len() <= 1_048_576);
    assert_eq!(recent(&log).last().copied(), Some("after external growth"));
}

#[test]
fn repeated_huge_entries_never_exceed_the_disk_budget() {
    let mut disk = Disk::default();
    let mut log = disk.open();
    for _ in 0..1100 {
        disk.append(&mut log, &"x".repeat(4096));
        assert!(disk.bytes().len() <= 1_048_576);
    }
}

#[test]
fn failed_compaction_does_not_allow_the_file_to_keep_growing() {
    let mut disk = Disk::default();
    let mut log = disk.open();
    for _ in 0..1000 {
        disk.append(&mut log, "entry");
    }
    let before = disk.bytes().to_vec();
    disk.refuses_rewrites = true;
    for _ in 0..600 {
        disk.append(&mut log, "must not bypass failed compaction");
    }
    assert_eq!(disk.bytes(), before);
}

#[test]
fn a_failed_rewrite_waits_before_it_is_tried_again() {
    let mut disk = Disk::default();
    let mut log = disk.open();
    for _ in 0..1000 {
        disk.append(&mut log, "entry");
    }
    disk.refuses_rewrites = true;
    disk.append(&mut log, "refused");
    disk.refuses_rewrites = false;
    let after_failure = disk.bytes().to_vec();
    for _ in 0..MAXIMUM_ENTRY_COUNT {
        disk.append(&mut log, "while waiting");
    }
    assert_eq!(disk.bytes(), after_failure, "tried again before its turn");
    disk.append(&mut log, "newest");
    let lines = disk.lines();
    assert_eq!(lines.last().map(String::as_str), Some("newest"));
    assert!(lines.len() <= MAXIMUM_ENTRY_COUNT + 1);
}

// MARK: - Only here

#[test]
fn an_entry_is_cut_at_a_character_and_says_so() {
    let full = "a".repeat(MAXIMUM_ENTRY_BYTE_COUNT);
    assert_eq!(bounded_entry(&full), full);
    let over = "a".repeat(MAXIMUM_ENTRY_BYTE_COUNT + 1);
    assert_eq!(bounded_entry(&over), format!("{}…", "a".repeat(1021)));
    // The cut falls inside the four bytes of the emoji, which goes whole.
    let emoji = format!("{}🙂{}", "a".repeat(1019), "b".repeat(10));
    assert_eq!(bounded_entry(&emoji), format!("{}…", "a".repeat(1019)));
    let fits_exactly = format!("{}🙂{}", "a".repeat(1017), "b".repeat(10));
    assert_eq!(
        bounded_entry(&fits_exactly),
        format!("{}🙂…", "a".repeat(1017))
    );
    assert_eq!(
        bounded_entry("one\rtwo\nthree\r\nfour"),
        "one two three  four"
    );
    assert_eq!(bounded_entry(""), "");
}

#[test]
fn an_entry_is_stamped_with_the_time_it_is_given() {
    assert_eq!(entry("09:41:07", "hello\nthere"), "09:41:07  hello there");
    let long = entry("09:41:07", &"x".repeat(2000));
    assert_eq!(long.len(), MAXIMUM_ENTRY_BYTE_COUNT);
    assert!(long.starts_with("09:41:07  xxx"));
}

#[test]
fn reading_back_starts_at_the_last_megabyte() {
    assert_eq!(tail_offset(0), 0);
    assert_eq!(tail_offset(1_048_576), 0);
    assert_eq!(tail_offset(1_048_577), 1);
    assert!(fits(1_048_570, "12345\n"));
    assert!(!fits(1_048_571, "12345\n"));
}

#[test]
fn a_cut_tail_drops_the_line_it_starts_inside() {
    assert_eq!(
        stored_entries(b"ry 1\nentry 2\nentry 3\n", true),
        StoredLog {
            entries: vec!["entry 2".to_owned(), "entry 3".to_owned()],
            needs_rewrite: true,
        }
    );
    assert_eq!(
        stored_entries(b"no line feed at all", true),
        StoredLog {
            entries: Vec::new(),
            needs_rewrite: true,
        }
    );
    assert_eq!(
        stored_entries(b"entry 1\nentry 2\n", false),
        StoredLog {
            entries: vec!["entry 1".to_owned(), "entry 2".to_owned()],
            needs_rewrite: false,
        }
    );
}

/// Read as Swift splits a `String` on `"\n"`: empty pieces are dropped, and a carriage return
/// and the line feed after it are one character, which is not a line feed.
#[test]
fn a_file_is_split_into_lines_as_the_swift_app_splits_it() {
    let stored = stored_entries(b"\n\none\n\ntwo", false);
    assert_eq!(stored.entries, ["one", "two"]);
    assert!(!stored.needs_rewrite);
    let crlf = stored_entries(b"one\r\ntwo\rthree\n", false);
    assert_eq!(crlf.entries, ["one  two three"]);
    assert!(crlf.needs_rewrite);
    let invalid = stored_entries(b"bad \xFF byte\n", false);
    assert_eq!(invalid.entries, ["bad \u{FFFD} byte"]);
    assert!(!invalid.needs_rewrite);
    let long = stored_entries(format!("{}\n", "y".repeat(1100)).as_bytes(), false);
    assert!(long.needs_rewrite);
    let many = stored_entries("e\n".repeat(1001).as_bytes(), false);
    assert!(many.needs_rewrite);
    let most = stored_entries("e\n".repeat(1000).as_bytes(), false);
    assert!(!most.needs_rewrite);
}

#[test]
fn a_file_with_more_lines_than_the_window_shows_the_last_of_them() {
    let file = (0..700)
        .map(|index| format!("entry {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (log, rewrite) = EventLog::opened(stored_entries(file.as_bytes(), false));
    assert_eq!(rewrite, None);
    assert_eq!(log.stored_line_count(), 700);
    assert_eq!(recent(&log).len(), MAXIMUM_ENTRY_COUNT);
    assert_eq!(recent(&log).first().copied(), Some("entry 200"));
}

#[test]
fn what_the_log_asks_of_the_file_follows_what_the_file_answered() {
    let (mut log, rewrite) = EventLog::opened(StoredLog::default());
    assert_eq!(rewrite, None);
    assert_eq!(log.append("one"), DiskStep::Append("one\n".to_owned()));
    // The file was not there: the rewrite creates it with everything the window holds.
    assert_eq!(log.appended(false), Some("one\n".to_owned()));
    log.rewritten(true);
    assert_eq!(log.stored_line_count(), 1);
    assert_eq!(log.append("two"), DiskStep::Append("two\n".to_owned()));
    assert_eq!(log.appended(true), None);
    assert_eq!(log.stored_line_count(), 2);
    assert_eq!(log.append("three"), DiskStep::Append("three\n".to_owned()));
    assert_eq!(log.appended(false), Some("one\ntwo\nthree\n".to_owned()));
    log.rewritten(false);
    assert_eq!(log.stored_line_count(), 2);
    for _ in 0..MAXIMUM_ENTRY_COUNT {
        assert_eq!(log.append("waiting"), DiskStep::Nothing);
    }
    assert!(matches!(log.append("again"), DiskStep::Append(_)));
}

#[test]
fn a_file_that_needs_rewriting_is_rewritten_with_what_the_window_holds() {
    let (log, rewrite) = EventLog::opened(StoredLog {
        entries: (0..600).map(|index| format!("e{index}")).collect(),
        needs_rewrite: true,
    });
    let contents = rewrite.unwrap();
    assert!(contents.starts_with("e100\n"));
    assert!(contents.ends_with("e599\n"));
    assert_eq!(log.stored_line_count(), 600);
}
