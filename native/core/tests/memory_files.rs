//! The files the app keeps between launches, in the form the Swift app writes them.
//!
//! The four cases the Swift side tests with its encoder — `testARecordSurvivesTheTripThroughAFile`
//! from `ResourceHistoryTests`, `testTheViewerIsRememberedWithTheRow` from `SessionForkTests`,
//! `testAMemoryWrittenBeforeThisFieldExistedStillReads` from `DiscoveredProcessTests` and
//! `testARememberedSessionFromBeforeThisFieldDecodes` from `SessionOrderingTests` — under the
//! same names, and after them the cases only this side has.
//!
//! The documents written out below are read from the Swift app's code, not from a file it wrote:
//! which keys, which words, a moment as seconds since 2001. A file the Swift app wrote is still
//! to be read here (`docs/rust-core-plan.md`).

mod support;

use std::collections::BTreeMap;

use agent_watch_core::history;
use agent_watch_core::memory_files::{
    read_resource_history, read_session_memory, resource_history_file, session_memory_file,
};
use agent_watch_core::{
    ActivityKind, AgentSource, AwaitedDialog, BackgroundWorkKind, DiscoveredAgentProcess,
    EventEnvelope, EventKind, Moment, MonitoringFault, RememberedAgentProcess, SessionActivity,
    SessionClientKind, SessionContextTelemetry, SessionMode, SessionPhase, SessionResourceRecord,
    SessionSnapshot, SessionStateEngine, SessionThreadKind, UserInputRequestKind,
};
use support::{ingest, moment, seconds};

/// The first of January 2001, UTC, where the file counts a moment from.
const REFERENCE: i64 = 978_307_200;

fn written(sessions: &[SessionSnapshot]) -> Vec<u8> {
    session_memory_file(sessions, &BTreeMap::new(), &[]).expect("a file")
}

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("JSON")
}

/// A document of one session, the fields the Swift type cannot do without and these.
fn one_session(fields: &str) -> Vec<u8> {
    format!(
        r#"{{"sessions":[{{"id":"claude:abc","source":"claude","arrivalIndex":3,"mode":"unknown","phase":"disconnected","activities":[],"lastObservedAt":0{fields}}}]}}"#
    )
    .into_bytes()
}

fn only_session(bytes: &[u8]) -> SessionSnapshot {
    let mut memory = read_session_memory(bytes);
    assert_eq!(
        memory.sessions.len(),
        1,
        "{}",
        String::from_utf8_lossy(bytes)
    );
    memory.sessions.remove(0)
}

#[test]
fn a_record_survives_the_trip_through_a_file() {
    let record = SessionResourceRecord {
        peak_footprint: 612 * 1024 * 1024,
        cpu_time: 42.5,
        last_seen_at: moment(1_800_000_000),
    };
    let records = BTreeMap::from([("claude:a".to_owned(), record)]);

    let file = resource_history_file(&records).expect("a file");

    assert_eq!(read_resource_history(&file), records);
}

#[test]
fn the_viewer_is_remembered_with_the_row() {
    let start = moment(3_000);
    let event = |label: &str, at: Moment, process: i32, kind, forked_from: Option<&str>| {
        let mut event =
            EventEnvelope::new(AgentSource::Claude, label, EventKind::SessionStarted, at);
        event.mode = Some(SessionMode::Standard);
        event.agent_process_id = Some(process);
        event.client_kind = Some(kind);
        event.forked_from_session_id = forked_from.map(str::to_owned);
        event
    };
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event("alpha", start, 501, SessionClientKind::Cli, None),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            start.after(seconds(10)),
            502,
            SessionClientKind::Background,
            Some("alpha"),
        ),
    );
    let shown = engine
        .set_viewer(Some(501), "claude:alpha")
        .expect("a live row takes a viewer");

    let file = written(std::slice::from_ref(&shown));
    assert_eq!(only_session(&file).viewer_process_id, Some(501));

    let mut without_field = json(&file);
    without_field["sessions"][0]
        .as_object_mut()
        .unwrap()
        .remove("viewerProcessID")
        .expect("the field is where this test looks");
    let older = only_session(&serde_json::to_vec(&without_field).unwrap());
    assert_eq!(older.viewer_process_id, None);
}

#[test]
fn a_memory_written_before_this_field_existed_still_reads() {
    let decoded = only_session(&one_session(""));

    assert_eq!(decoded.id(), "claude:abc");
    assert_eq!(decoded.discovered_process, None);
}

#[test]
fn a_remembered_session_from_before_this_field_decodes() {
    let mut session = SessionSnapshot::new("claude:abc", AgentSource::Claude, 0, moment(1_000));
    session.phase = SessionPhase::Idle;
    session.worked_once = Some(true);
    let mut object = json(&written(&[session]));
    object["sessions"][0]
        .as_object_mut()
        .unwrap()
        .remove("workedOnce")
        .expect("the field is where this test looks");

    let decoded = only_session(&serde_json::to_vec(&object).unwrap());

    assert!(!decoded.has_worked());
}

// Only on this side

/// A session as the file keeps it: everything that describes it, and nothing it was doing.
fn described() -> SessionSnapshot {
    let mut session =
        SessionSnapshot::new("codex:abc", AgentSource::Codex, 7, moment(1_800_000_000));
    session.title = Some("Port the core".to_owned());
    session.project_name = Some("agent-watch".to_owned());
    session.git_branch = Some("main".to_owned());
    session.mode = SessionMode::Plan;
    session.phase = SessionPhase::WaitingForUser;
    session.set_awaited_dialogs(vec![
        AwaitedDialog {
            agent_id: None,
            activity_id: Some("call-1".to_owned()),
            kind: Some(UserInputRequestKind::Approval),
        },
        AwaitedDialog {
            agent_id: Some("agent-2".to_owned()),
            activity_id: None,
            kind: None,
        },
    ]);
    session.set_pending_codex_questions(Some(BTreeMap::from([(
        "question-1".to_owned(),
        moment(1_799_999_990),
    )])));
    session.agent_process_id = Some(4_242);
    session.client_kind = Some(SessionClientKind::Desktop);
    session.context_telemetry = Some(SessionContextTelemetry {
        total_input_tokens: 123_456,
        used_percentage: Some(12.5),
    });
    session.model_name = Some("gpt-5.5".to_owned());
    session.reasoning_effort = Some("high".to_owned());
    session.thread_kind = Some(SessionThreadKind::Subagent);
    session.thread_nickname = Some("Reviewer".to_owned());
    session.worked_once = Some(true);
    session.continued_by = Some(vec!["copy-1".to_owned(), "copy-2".to_owned()]);
    session.released_copies = Some(vec!["copy-0".to_owned()]);
    session.viewer_process_id = Some(4_243);
    session
}

#[test]
fn every_field_the_file_keeps_survives_the_trip() {
    let mut session = described();
    // What it was doing goes, as `history::remembered` says.
    session.activities.push(SessionActivity::new(
        "call-1",
        ActivityKind::Tool,
        moment(1_799_999_999),
    ));
    session.background_work = Some(vec![BackgroundWorkKind::Shell]);
    session.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);
    let pairing = RememberedAgentProcess {
        source: AgentSource::Codex,
        process_id: 4_242,
        started_at: moment(1_799_990_000),
        session_label: "abc".to_owned(),
    };

    let file = session_memory_file([&session], &BTreeMap::new(), std::slice::from_ref(&pairing))
        .expect("a file");
    let read = read_session_memory(&file);

    assert_eq!(read.sessions, vec![history::remembered(&session, None)]);
    assert_eq!(
        read.sessions[0],
        described(),
        "nothing it describes is lost"
    );
    assert_eq!(read.agent_processes, vec![pairing]);
}

/// What the file cannot be given: a closed session, a row built from a process, and a phase
/// other than a wait.
#[test]
fn the_file_holds_only_what_a_restart_would_restore() {
    let mut closed = SessionSnapshot::new("claude:closed", AgentSource::Claude, 0, moment(1_000));
    closed.phase = SessionPhase::SessionClosed;
    let found = DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 77,
        started_at: moment(900),
        project_name: None,
        known_session_label: None,
        client_kind: None,
    }
    .row(1);
    let mut working = SessionSnapshot::new("claude:working", AgentSource::Claude, 2, moment(1_000));
    working.phase = SessionPhase::Executing;

    let read = read_session_memory(&written(&[closed, found, working]));

    assert_eq!(
        read.sessions
            .iter()
            .map(SessionSnapshot::id)
            .collect::<Vec<_>>(),
        ["claude:working"]
    );
    assert_eq!(read.sessions[0].phase, SessionPhase::Disconnected);
}

/// An optional value that is not there is left out; a list is written, empty or not.
#[test]
fn an_absent_value_is_left_out_and_a_list_is_written() {
    let session = SessionSnapshot::new("claude:abc", AgentSource::Claude, 0, moment(1_000));
    let file = json(&written(&[session]));
    let fields = file["sessions"][0].as_object().unwrap();

    assert_eq!(
        fields.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "activities",
            "arrivalIndex",
            "awaitedDialogs",
            "id",
            "lastObservedAt",
            "mode",
            "phase",
            "source"
        ],
        "`awaitedDialogs` is the empty list `history::remembered` leaves"
    );
    assert_eq!(file["agentProcesses"], serde_json::json!([]));
}

#[test]
fn a_moment_is_counted_in_seconds_from_2001() {
    let decoded = only_session(&one_session(""));
    assert_eq!(
        decoded.last_observed_at,
        Moment::from_unix_seconds(REFERENCE)
    );
    // The doubles nearest these numbers are a hair below them: the nanosecond read is the
    // nearest one, not the one below.
    for (seconds, nanoseconds) in [
        ("7.123456789", 7_123_456_789),
        ("5.000000007", 5_000_000_007),
    ] {
        let read = only_session(&one_session("").replace_moment(seconds));
        assert_eq!(
            read.last_observed_at,
            Moment::from_unix_nanoseconds(REFERENCE * 1_000_000_000 + nanoseconds),
            "{seconds}"
        );
    }

    let session = SessionSnapshot::new(
        "claude:abc",
        AgentSource::Claude,
        0,
        Moment::from_unix_nanoseconds((REFERENCE + 5) * 1_000_000_000 + 500_000_000),
    );
    assert_eq!(
        json(&written(&[session]))["sessions"][0]["lastObservedAt"],
        serde_json::json!(5.5)
    );
}

/// A double does not hold every nanosecond. What is read back is never later than what was
/// written, and a file read and written again is the same file.
#[test]
fn a_moment_read_back_is_never_later_than_the_one_written() {
    for nanoseconds in [
        1_800_000_000_123_456_789,
        1_800_000_000_999_999_999,
        1_800_000_000_000_000_001,
        -1_000_000_000_000_000_001,
    ] {
        let at = Moment::from_unix_nanoseconds(nanoseconds);
        let session = SessionSnapshot::new("claude:abc", AgentSource::Claude, 0, at);

        let file = written(&[session]);
        let read = only_session(&file);

        assert!(read.last_observed_at <= at, "{nanoseconds}");
        assert!(
            at.elapsed_since(read.last_observed_at)
                .is_some_and(|lost| lost.as_nanos() < 1_000),
            "{nanoseconds}"
        );
        assert_eq!(written(&[read]), file, "{nanoseconds}");
    }
}

/// Every word of every enumeration the file holds, as the Swift types spell their cases.
#[test]
fn each_value_is_spelled_as_its_swift_case_is_named() {
    for (word, phase) in [
        ("idle", SessionPhase::Idle),
        ("planning", SessionPhase::Planning),
        ("executing", SessionPhase::Executing),
        ("waitingForUser", SessionPhase::WaitingForUser),
        ("waitingForChildren", SessionPhase::WaitingForChildren),
        ("completed", SessionPhase::Completed),
        ("failed", SessionPhase::Failed),
        ("rateLimited", SessionPhase::RateLimited),
        ("terminalClosed", SessionPhase::TerminalClosed),
        ("disconnected", SessionPhase::Disconnected),
        ("sessionClosed", SessionPhase::SessionClosed),
    ] {
        let read = only_session(&one_session("").replace_phase(word));
        assert_eq!(read.phase, phase, "{word}");
    }
    assert_eq!(
        SessionPhase::ALL.len(),
        11,
        "a phase added needs its word here"
    );

    for (word, kind) in [
        ("shell", ActivityKind::Shell),
        ("subagent", ActivityKind::Subagent),
        ("backgroundTask", ActivityKind::BackgroundTask),
        ("compaction", ActivityKind::Compaction),
        ("advisor", ActivityKind::Advisor),
        ("elicitation", ActivityKind::Elicitation),
        ("tool", ActivityKind::Tool),
    ] {
        let read = only_session(
            &one_session("")
                .replace_activities(&format!(
                    r#"[{{"id":"a","kind":"{word}","startedAt":1,"outlivesTurn":true,"outlivesItsCall":false}}]"#
                )),
        );
        assert_eq!(
            read.activities,
            vec![SessionActivity {
                id: "a".to_owned(),
                kind,
                started_at: Moment::from_unix_seconds(REFERENCE + 1),
                parent_id: None,
                outlives_turn: true,
                outlives_its_call: false,
            }],
            "{word}"
        );
    }

    for (word, mode) in [
        ("standard", SessionMode::Standard),
        ("plan", SessionMode::Plan),
        ("unknown", SessionMode::Unknown),
    ] {
        let read = only_session(&one_session("").replace_mode(word));
        assert_eq!(read.mode, mode, "{word}");
    }

    for (word, fault) in [
        ("transcriptNotFound", MonitoringFault::TranscriptNotFound),
        (
            "transcriptUnreadable",
            MonitoringFault::TranscriptUnreadable,
        ),
        (
            "transcriptResynchronized",
            MonitoringFault::TranscriptResynchronized,
        ),
        ("unexplainedSilence", MonitoringFault::UnexplainedSilence),
    ] {
        let read = only_session(&one_session(&format!(r#","monitoringFault":"{word}""#)));
        assert_eq!(read.monitoring_fault, Some(fault), "{word}");
    }

    for (word, kind) in [
        ("user", SessionThreadKind::User),
        ("subagent", SessionThreadKind::Subagent),
        ("review", SessionThreadKind::Review),
    ] {
        let read = only_session(&one_session(&format!(r#","threadKind":"{word}""#)));
        assert_eq!(read.thread_kind, Some(kind), "{word}");
    }

    for (word, kind) in [
        ("approval", UserInputRequestKind::Approval),
        ("selection", UserInputRequestKind::Selection),
        ("elicitation", UserInputRequestKind::Elicitation),
    ] {
        let read = only_session(&one_session(&format!(
            r#","userInputRequestKind":"{word}","awaitedDialogs":[{{"kind":"{word}"}}]"#
        )));
        assert_eq!(read.user_input_request_kind(), Some(kind), "{word}");
        assert_eq!(read.unanswered_dialogs()[0].kind, Some(kind), "{word}");
    }
}

/// What the file holds that a written file never does — a row's calls, its fault, what its
/// last turn left running and the process it was built from — is still read as written.
#[test]
fn what_a_restart_drops_is_still_read_where_a_file_holds_it() {
    let read = only_session(&one_session(
        r#","rateLimitReachedAt":2,"codexQuestionsClearedAt":3,"codexTextSubmittedAt":4,"backgroundWork":["shell","other"],"discoveredProcess":{"source":"claude","processID":77,"startedAt":-1.5,"projectName":"agent-watch","clientKind":"headless"}"#,
    ));

    assert_eq!(
        read.rate_limit_reached_at,
        Some(Moment::from_unix_seconds(REFERENCE + 2))
    );
    assert!(!read.can_track_codex_question(Moment::from_unix_seconds(REFERENCE + 3)));
    assert!(read.can_track_codex_question(Moment::from_unix_seconds(REFERENCE + 4)));
    assert_eq!(
        read.background_work,
        Some(vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Other])
    );
    assert_eq!(
        read.discovered_process,
        Some(DiscoveredAgentProcess {
            source: AgentSource::Claude,
            process_id: 77,
            started_at: Moment::from_unix_nanoseconds(REFERENCE * 1_000_000_000 - 1_500_000_000),
            project_name: Some("agent-watch".to_owned()),
            known_session_label: None,
            client_kind: Some(SessionClientKind::Headless),
        })
    );
}

/// The Swift app reads each file with `try?`: one thing it cannot read in one row, and it
/// starts with nothing.
#[test]
fn one_row_that_does_not_read_empties_the_whole_file() {
    let good = r#"{"id":"claude:good","source":"claude","arrivalIndex":1,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":0}"#;
    for bad in [
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2,"mode":"unknown","phase":"thinking","activities":[],"lastObservedAt":0}"#,
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2,"mode":"unknown","phase":"idle","lastObservedAt":0}"#,
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2.5,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":0}"#,
        r#"{"id":"claude:bad","source":"gemini","arrivalIndex":2,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":0}"#,
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":"today"}"#,
        // A moment past what `Moment` holds, either way: Swift would read it, Rust cannot.
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":1e12}"#,
        r#"{"id":"claude:bad","source":"claude","arrivalIndex":2,"mode":"unknown","phase":"idle","activities":[],"lastObservedAt":-1e12}"#,
    ] {
        let file = format!(r#"{{"sessions":[{good},{bad}]}}"#);
        assert_eq!(read_session_memory(file.as_bytes()).sessions, [], "{bad}");
    }
    let whole = format!(r#"{{"sessions":[{good}]}}"#);
    assert_eq!(read_session_memory(whole.as_bytes()).sessions.len(), 1);
    assert_eq!(
        read_session_memory(&whole.as_bytes()[..whole.len() / 2]).sessions,
        []
    );
    assert_eq!(
        read_resource_history(br#"{"sessions":{"claude:a":{"peakFootprint":1,"cpuTime":2,"lastSeenAt":3},"claude:b":{"peakFootprint":-1,"cpuTime":2,"lastSeenAt":3}}}"#),
        BTreeMap::new()
    );
}

/// The Swift encoder refuses a number that is not finite, and the app then writes nothing.
#[test]
fn a_number_that_is_not_finite_writes_no_file() {
    let records = BTreeMap::from([(
        "claude:a".to_owned(),
        SessionResourceRecord {
            peak_footprint: 1,
            cpu_time: f64::NAN,
            last_seen_at: moment(1_000),
        },
    )]);
    assert_eq!(resource_history_file(&records), None);

    // Codex, because a Claude row drops a percentage on its way into the file.
    let mut session = SessionSnapshot::new("codex:abc", AgentSource::Codex, 0, moment(1_000));
    session.context_telemetry = Some(SessionContextTelemetry {
        total_input_tokens: 1,
        used_percentage: Some(f64::INFINITY),
    });
    assert_eq!(session_memory_file([&session], &BTreeMap::new(), &[]), None);
}

/// A key written twice keeps its first value, the way the Swift decoder reads a request; a
/// whole number may carry a fraction of zero; a footprint past what a double holds is exact; a
/// key nobody knows is passed over.
#[test]
fn numbers_and_keys_read_as_the_swift_decoder_reads_a_request() {
    let read = only_session(&one_session(
        r#","arrivalIndex":9,"agentProcessID":42.0,"futureField":true"#,
    ));
    assert_eq!(read.arrival_index, 3);
    assert_eq!(read.agent_process_id, Some(42));

    let records = read_resource_history(
        br#"{"sessions":{"claude:a":{"peakFootprint":18446744073709551615,"cpuTime":0,"lastSeenAt":0}}}"#,
    );
    assert_eq!(records["claude:a"].peak_footprint, u64::MAX);
}

trait Replace {
    fn replace_phase(&self, word: &str) -> Vec<u8>;
    fn replace_mode(&self, word: &str) -> Vec<u8>;
    fn replace_activities(&self, list: &str) -> Vec<u8>;
    fn replace_moment(&self, seconds: &str) -> Vec<u8>;
}

impl Replace for Vec<u8> {
    fn replace_phase(&self, word: &str) -> Vec<u8> {
        replaced(
            self,
            r#""phase":"disconnected""#,
            &format!(r#""phase":"{word}""#),
        )
    }

    fn replace_mode(&self, word: &str) -> Vec<u8> {
        replaced(self, r#""mode":"unknown""#, &format!(r#""mode":"{word}""#))
    }

    fn replace_activities(&self, list: &str) -> Vec<u8> {
        replaced(
            self,
            r#""activities":[]"#,
            &format!(r#""activities":{list}"#),
        )
    }

    fn replace_moment(&self, seconds: &str) -> Vec<u8> {
        replaced(
            self,
            r#""lastObservedAt":0"#,
            &format!(r#""lastObservedAt":{seconds}"#),
        )
    }
}

fn replaced(bytes: &[u8], old: &str, new: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text.contains(old));
    text.replacen(old, new, 1).into_bytes()
}
