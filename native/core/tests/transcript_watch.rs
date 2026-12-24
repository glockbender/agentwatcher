//! What the transcript watcher decides about a session's file.
//!
//! The cases of `TranscriptWatcherTests` on the Swift side whose decision is made here, under
//! their names — for those that run a watcher, the half about one read — and the rules they
//! leave open; which case has no pair there is listed in `docs/rust-core-reads.md`.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use agent_watch_core::codex_recovery::CodexQuestionRecovery;
use agent_watch_core::freshness::DEFAULT_DISCONNECT_AFTER;
use agent_watch_core::history::{self, RememberedWait, RememberedWaitEvidence};
use agent_watch_core::transcript_reader::MAXIMUM_INCREMENT_BYTE_COUNT;
use agent_watch_core::transcript_watch::{
    COALESCE_WINDOW, LOCATE_GRACE, LOCATE_RETRY_INTERVAL, asking_subagents, codex_wait_evidence,
    first_read, first_read_start, is_default_codex_transcript, is_newer_usage, is_watchable,
    needs_tail, ordinary, resynchronized, schedule, subagent_end, tail_wait_evidence,
    watchable_sessions,
};
use agent_watch_core::{
    AgentSource, AgentUsageLimits, AwaitedDialog, Moment, MonitoringFault, SessionMode,
    SessionPhase, SessionSnapshot, TranscriptFact, UserInputRequestKind,
};
use support::{moment, seconds, session_at_index};

/// 02:09:57 on 5 September 2026, the moment the Swift cases start at.
fn start() -> Moment {
    moment(1_788_574_197)
}

fn row(
    index: i64,
    phase: SessionPhase,
    last_observed_at: Moment,
) -> agent_watch_core::SessionSnapshot {
    session_at_index(
        index,
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        last_observed_at,
    )
}

/// A call that returned at 02:09:56, a second before the start.
fn tool_result(id: &str) -> String {
    format!(
        r#"{{"type":"user","timestamp":"2026-09-05T02:09:56Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}"}}]}}}}"#
    )
}

/// An interruption at 02:09:59, two seconds after the start.
const INTERRUPTION: &str = r#"{"type":"user","interruptedMessageId":"message-current","timestamp":"2026-09-05T02:09:59Z","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#;

fn lines(records: &[&str]) -> Vec<u8> {
    records
        .iter()
        .flat_map(|record| format!("{record}\n").into_bytes())
        .collect()
}

fn length(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).expect("a test file fits")
}

fn limit() -> u64 {
    u64::try_from(MAXIMUM_INCREMENT_BYTE_COUNT).expect("the limit fits")
}

#[test]
fn a_session_that_claims_work_or_waits_for_a_person_is_worth_reading() {
    let sessions = [
        row(0, SessionPhase::Executing, start()),
        row(1, SessionPhase::Planning, start()),
        row(2, SessionPhase::WaitingForChildren, start()),
        row(3, SessionPhase::Idle, start()),
        row(4, SessionPhase::WaitingForUser, start()),
        row(5, SessionPhase::Completed, start()),
        row(6, SessionPhase::SessionClosed, start()),
    ];

    let watchable = watchable_sessions(&sessions, start());

    assert_eq!(
        watchable
            .iter()
            .map(|session| session.arrival_index)
            .collect::<Vec<_>>(),
        [0, 1, 2, 4]
    );
}

#[test]
fn a_wait_silent_past_the_dismiss_threshold_is_no_longer_read() {
    let sessions = [
        row(0, SessionPhase::WaitingForUser, start()),
        row(
            1,
            SessionPhase::WaitingForUser,
            start().before(DEFAULT_DISCONNECT_AFTER),
        ),
        row(
            2,
            SessionPhase::Executing,
            start().before(DEFAULT_DISCONNECT_AFTER),
        ),
    ];

    let watchable = watchable_sessions(&sessions, start().after(seconds(1)));

    assert_eq!(
        watchable
            .iter()
            .map(|session| session.arrival_index)
            .collect::<Vec<_>>(),
        [0, 2]
    );
}

/// A Codex question asked and left open keeps the session read whatever its phase: the reply
/// lands in the transcript, and no hook announces it.
#[test]
fn an_open_codex_question_is_read_at_rest() {
    let mut finished = row(0, SessionPhase::Completed, start());
    finished.set_pending_codex_questions(Some(BTreeMap::from([("q".to_owned(), start())])));
    let mut none_open = row(1, SessionPhase::Completed, start());
    none_open.set_pending_codex_questions(Some(BTreeMap::new()));

    assert!(is_watchable(&finished, start()));
    assert!(!is_watchable(&none_open, start()));

    // A wait beside the question outlives the threshold at which a wait alone is given up.
    let mut waiting = row(2, SessionPhase::WaitingForUser, start());
    waiting.set_pending_codex_questions(Some(BTreeMap::from([("q".to_owned(), start())])));
    assert!(is_watchable(
        &waiting,
        start().after(DEFAULT_DISCONNECT_AFTER).after(seconds(10))
    ));
}

/// The wait threshold is the moment the row may be cleared, not a moment later.
#[test]
fn a_wait_stops_being_read_exactly_when_it_can_be_cleared() {
    let waiting = row(0, SessionPhase::WaitingForUser, start());

    assert!(is_watchable(
        &waiting,
        start()
            .after(DEFAULT_DISCONNECT_AFTER)
            .before(Duration::from_millis(1))
    ));
    assert!(!is_watchable(
        &waiting,
        start().after(DEFAULT_DISCONNECT_AFTER)
    ));
}

#[test]
fn the_watcher_waits_and_retries_as_long_as_the_app_does() {
    assert_eq!(LOCATE_GRACE, seconds(30));
    assert_eq!(LOCATE_RETRY_INTERVAL, seconds(60));
    assert_eq!(COALESCE_WINDOW, Duration::from_millis(500));
    let schedule = schedule(seconds(5));
    assert_eq!(schedule.floor, seconds(5));
    assert_eq!(
        schedule.idle,
        seconds(10),
        "never more than twice the interval"
    );
    assert_eq!(schedule.coalesce_window, COALESCE_WINDOW);
}

#[test]
fn an_increment_too_large_to_be_real_resynchronises_and_says_so() {
    let held = 400;

    let read = resynchronized(held, held + limit() + 1).expect("past the limit");

    assert_eq!(read.fault, Some(MonitoringFault::TranscriptResynchronized));
    assert!(
        read.facts.is_empty(),
        "megabytes are not parsed to find out they are wrong"
    );
    assert_eq!(read.offset, held + limit() + 1);
    assert_eq!(read.newest_record_at, None);
}

#[test]
fn a_transcript_shorter_than_the_offset_already_held_resynchronises_to_its_new_end() {
    let rewritten = lines(&[&tool_result("call-new")]);
    let held = length(&lines(&[
        &tool_result("call-old"),
        &tool_result("call-older"),
    ]));

    let read = resynchronized(held, length(&rewritten)).expect("shorter than the offset");
    assert_eq!(read.fault, Some(MonitoringFault::TranscriptResynchronized));
    assert!(
        read.facts.is_empty(),
        "what was in between is genuinely lost"
    );
    assert_eq!(read.offset, length(&rewritten));

    let appended = lines(&[&tool_result("call-after")]);
    assert_eq!(
        resynchronized(read.offset, read.offset + length(&appended)),
        None
    );
    let following =
        ordinary(read.offset, &appended, AgentSource::Claude, start()).expect("one short line");
    assert_eq!(
        following.facts.len(),
        1,
        "a re-sync that rewound would close calls that ended before it, all over again"
    );
}

/// Exactly the limit is what a live session might write; one byte more is not.
#[test]
fn growth_up_to_the_limit_is_read() {
    assert_eq!(resynchronized(10, 10), None);
    assert_eq!(resynchronized(10, 10 + limit()), None);
    assert!(resynchronized(10, 11 + limit()).is_some());
    assert!(resynchronized(10, 9).is_some());
}

#[test]
fn interruption_between_hook_and_first_read_is_recovered_without_replaying_history() {
    let file = lines(&[&tool_result("call-old"), INTERRUPTION]);

    let first = first_read(
        first_read_start(length(&file)),
        &file,
        AgentSource::Claude,
        start(),
    )
    .expect("two short lines");
    assert_eq!(
        first.facts,
        [TranscriptFact::TurnInterrupted {
            at: start().after(seconds(2))
        }]
    );

    let next = ordinary(
        first.offset,
        &[],
        AgentSource::Claude,
        start().after(seconds(5)),
    )
    .expect("nothing new");
    assert!(
        next.facts.is_empty(),
        "the initial fact is consumed exactly once"
    );
}

#[test]
fn initial_read_keeps_an_incomplete_current_record_for_the_next_read() {
    let complete = lines(&[&tool_result("call-old")]);
    let (head, tail) = INTERRUPTION.split_at(120);
    let mut file = complete.clone();
    file.extend(head.bytes());

    let first = first_read(0, &file, AgentSource::Claude, start()).expect("one line and a part");
    assert!(first.facts.is_empty());
    assert_eq!(first.offset, length(&complete));

    let rest: Vec<u8> = format!("{head}{tail}\n").into_bytes();
    let next = ordinary(
        first.offset,
        &rest,
        AgentSource::Claude,
        start().after(seconds(5)),
    )
    .expect("the line, whole");
    assert_eq!(
        next.facts,
        [TranscriptFact::TurnInterrupted {
            at: start().after(seconds(2))
        }]
    );
}

#[test]
fn the_first_read_starts_at_most_the_limit_before_the_end() {
    assert_eq!(first_read_start(0), 0);
    assert_eq!(first_read_start(limit()), 0);
    assert_eq!(first_read_start(limit() + 7), 7);
}

/// A first read that starts inside the file can start inside a record: that fragment is never
/// read as a line of its own.
#[test]
fn a_first_read_inside_the_file_skips_the_record_it_starts_in() {
    let fragment = br#"ruption","timestamp":"2026-09-05T02:10:30Z"}"#;
    let mut bytes = fragment.to_vec();
    bytes.push(b'\n');
    let skipped = bytes.len();
    bytes.extend(lines(&[INTERRUPTION]));

    let read = first_read(1_000, &bytes, AgentSource::Claude, start()).expect("short lines");

    assert_eq!(read.facts.len(), 1);
    assert_eq!(read.offset, 1_000 + length(&bytes));
    assert_eq!(read.parsed, skipped..bytes.len());
}

#[test]
fn a_first_read_inside_one_long_record_skips_all_of_it() {
    let bytes = INTERRUPTION.as_bytes();

    let read = first_read(1_000, bytes, AgentSource::Claude, start()).expect("a part of a line");

    assert!(read.facts.is_empty());
    assert_eq!(read.offset, 1_000 + length(bytes));
    assert_eq!(read.parsed, bytes.len()..bytes.len());
}

/// Only what was written after the session began to be watched is news.
#[test]
fn a_first_read_dates_its_newest_record_after_the_boundary_only() {
    let old = lines(&[&tool_result("call-old")]);
    let fresh = lines(&[&tool_result("call-old"), INTERRUPTION]);

    let before = first_read(0, &old, AgentSource::Claude, start()).expect("one line");
    let after = first_read(0, &fresh, AgentSource::Claude, start()).expect("two lines");
    let at_boundary =
        first_read(0, &old, AgentSource::Claude, start().before(seconds(1))).expect("one line");

    assert_eq!(before.newest_record_at, None);
    assert_eq!(after.newest_record_at, Some(start().after(seconds(2))));
    assert_eq!(at_boundary.facts, []);
    assert_eq!(at_boundary.newest_record_at, None);
}

#[test]
fn an_ordinary_read_dates_what_it_read_and_moves_past_it() {
    let undated = br#"{"type":"assistant","message":{"role":"assistant","content":[]}}"#;
    let mut bytes = undated.to_vec();
    bytes.push(b'\n');
    let read_at = start().after(seconds(9));

    let dated =
        ordinary(50, &lines(&[INTERRUPTION]), AgentSource::Claude, read_at).expect("one line");
    let without_date = ordinary(50, &bytes, AgentSource::Claude, read_at).expect("one line");
    let partial = ordinary(50, &bytes[..10], AgentSource::Claude, read_at).expect("a part");

    assert_eq!(dated.newest_record_at, Some(start().after(seconds(2))));
    assert_eq!(dated.offset, 50 + length(&lines(&[INTERRUPTION])));
    assert_eq!(without_date.newest_record_at, Some(read_at));
    assert_eq!(without_date.parsed, 0..bytes.len());
    assert_eq!(partial.newest_record_at, None, "nothing read is no news");
    assert_eq!(partial.offset, 50);
    assert_eq!(
        partial.parsed,
        0..0,
        "a line still being written holds no quota"
    );
}

/// A first read from the beginning of the file starts on a line: nothing is skipped.
#[test]
fn a_first_read_from_the_beginning_reads_its_first_line() {
    let file = lines(&[INTERRUPTION]);

    let read = first_read(0, &file, AgentSource::Claude, start()).expect("one line");

    assert_eq!(read.facts.len(), 1);
    assert_eq!(read.parsed, 0..file.len());
}

#[test]
fn only_a_codex_transcript_under_the_first_root_is_the_default_one() {
    let root = |folder: &str| -> Vec<String> {
        ["Users", "me", folder, "sessions"]
            .map(str::to_owned)
            .to_vec()
    };
    let roots = [root(".codex"), root("work-codex")];
    let file = |folder: &str| -> Vec<String> {
        let mut path = root(folder);
        path.extend(
            [
                "2026",
                "10",
                "09",
                "rollout-2026-10-09T01-10-29-thread.jsonl",
            ]
            .map(str::to_owned),
        );
        path
    };

    assert!(is_default_codex_transcript(
        &file(".codex"),
        AgentSource::Codex,
        &roots
    ));
    assert!(!is_default_codex_transcript(
        &file("work-codex"),
        AgentSource::Codex,
        &roots
    ));
    assert!(!is_default_codex_transcript(
        &file(".codex"),
        AgentSource::Claude,
        &roots
    ));
}

#[test]
fn catching_up_reads_the_tail_only_for_what_needs_it() {
    assert!(needs_tail(AgentSource::Claude, false, false));
    assert!(needs_tail(AgentSource::Codex, true, false));
    assert!(needs_tail(AgentSource::Codex, false, true));
    assert!(!needs_tail(AgentSource::Codex, false, false));
}

#[test]
fn undated_historical_interruption_does_not_retract_a_remembered_wait() {
    let tail = br#"{"type":"user","interruptedMessageId":"old-message","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}
"#;
    let wait = RememberedWait {
        dialogs: vec![AwaitedDialog {
            activity_id: Some("call-current".to_owned()),
            kind: Some(UserInputRequestKind::Approval),
            ..AwaitedDialog::default()
        }],
        observed_at: start(),
        codex_questions: BTreeMap::new(),
    };

    let evidence = tail_wait_evidence(Some(tail.as_slice()), &wait, AgentSource::Claude);

    assert!(history::wait_still_holds(&wait, evidence.as_ref()));
}

/// With no tail there is nothing to say; the caller's question stays unanswered.
#[test]
fn no_tail_is_no_evidence() {
    let wait = RememberedWait {
        dialogs: Vec::new(),
        observed_at: start(),
        codex_questions: BTreeMap::new(),
    };

    assert_eq!(tail_wait_evidence(None, &wait, AgentSource::Claude), None);
}

#[test]
fn a_codex_wait_takes_its_open_questions_from_the_read_back() {
    let tail = RememberedWaitEvidence {
        dialogs: Vec::new(),
        newest_interruption_at: Some(start()),
        open_codex_questions: BTreeSet::from(["from-tail".to_owned()]),
    };
    let recovered = CodexQuestionRecovery {
        open: BTreeSet::from(["q".to_owned()]),
        offset: 10,
    };

    let both = codex_wait_evidence(Some(tail), Some(&recovered));
    let failed = codex_wait_evidence(None, None);

    assert_eq!(both.newest_interruption_at, Some(start()));
    assert_eq!(both.open_codex_questions, BTreeSet::from(["q".to_owned()]));
    assert_eq!(failed.open_codex_questions, BTreeSet::new());
    assert_eq!(failed.newest_interruption_at, None);
}

#[test]
fn the_newer_default_codex_quota_wins() {
    let reading = |at: Moment| AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: None,
        seven_day: None,
        observed_at: at,
    };

    assert!(is_newer_usage(None, &reading(start())));
    assert!(is_newer_usage(
        Some(&reading(start())),
        &reading(start().after(seconds(1)))
    ));
    assert!(!is_newer_usage(Some(&reading(start())), &reading(start())));
    assert!(!is_newer_usage(
        Some(&reading(start())),
        &reading(start().before(seconds(1)))
    ));
}

/// A Codex subagent asked for a permission is a thread with a file of its own, and only that
/// file says the person closed the dialog. Measured on Codex 0.180.0-alpha.5.
#[test]
fn an_asking_codex_subagents_file_says_when_it_stopped() {
    let record = |kind: &str, second: u32| {
        format!(
            "{{\"timestamp\":\"2027-01-15T08:00:{second:02}.000Z\",\"type\":\"event_msg\",\
             \"payload\":{{\"type\":\"{kind}\"}}}}\n"
        )
    };
    // The file opens with a copy of the parent's history, its aborted turn included, and the
    // tail may begin inside a record.
    let asking = format!(
        "\"cut\":1}}\n{}{}{}",
        record("task_started", 1),
        record("turn_aborted", 1),
        record("task_started", 2)
    );
    assert_eq!(subagent_end("agent", asking.as_bytes()), None);
    for kind in ["turn_aborted", "task_complete"] {
        let stopped = format!("{asking}{}", record(kind, 9));
        assert_eq!(
            subagent_end("agent", stopped.as_bytes()),
            Some(TranscriptFact::WorkEnded {
                activity_id: "agent".to_owned(),
                at: Moment::from_unix_seconds(1_800_000_009),
            })
        );
    }
}

#[test]
fn only_a_codex_row_names_the_subagents_it_waits_beside() {
    for (source, asked) in [
        (AgentSource::Codex, vec!["agent".to_owned()]),
        (AgentSource::Claude, Vec::new()),
    ] {
        let mut row = SessionSnapshot::new("row", source, 1, Moment::from_unix_seconds(0));
        assert_eq!(asking_subagents(&row), [""; 0]);
        row.set_awaited_dialogs(vec![
            AwaitedDialog::default(),
            AwaitedDialog {
                agent_id: Some("agent".to_owned()),
                ..AwaitedDialog::default()
            },
        ]);
        assert_eq!(asking_subagents(&row), asked);
    }
}
