//! Claude Code's own record of one of its processes, `~/.claude/sessions/<pid>.json`, as a
//! source of one fact and one only: the dialog this session was waiting on is gone.
//!
//! Why it is needed at all: nothing else observes the moment a person answers. The hooks
//! report the request (`PermissionRequest`) and, much later, the end of the call that was
//! approved; the transcript writes nothing in between. A `git push` approved at once left the
//! row claiming "approval needed" for the 89 seconds the command then ran.
//!
//! The record reaches most of these tests as a value; the last one reads it from the bytes
//! Claude Code writes. Opening its file is the caller's.

mod support;

use std::time::Duration;

use agent_watch_core::{
    AgentSource, ClaudeSessionState, ClaudeSessionStatus, EventKind, Moment, SessionMode,
    SessionPhase, SessionSnapshot, SessionStateEngine, TranscriptFact,
};
use support::{claude_event, event, ingest, moment, seconds};

fn start() -> Moment {
    moment(2_000)
}

#[test]
fn the_record_saying_no_dialog_is_up_ends_a_wait() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::SessionStarted, start()),
    );
    let mut turn = claude_event("alpha", EventKind::TurnStarted, start().after(seconds(1)));
    turn.mode = Some(SessionMode::Standard);
    ingest(&mut engine, &turn);
    ingest(
        &mut engine,
        &claude_event(
            "alpha",
            EventKind::UserInputRequired,
            start().after(seconds(2)),
        ),
    );

    let updated = engine.apply_status(
        ClaudeSessionStatus {
            state: ClaudeSessionState::Busy,
            updated_at: start().after(seconds(3)),
        },
        "claude:alpha",
    );

    assert_eq!(
        updated.as_ref().map(|row| row.phase),
        Some(SessionPhase::Executing)
    );
    assert_eq!(
        updated
            .as_ref()
            .and_then(SessionSnapshot::user_input_request_kind),
        None
    );
}

#[test]
fn a_record_still_showing_a_dialog_leaves_the_wait_alone() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::SessionStarted, start()),
    );
    let mut turn = claude_event("alpha", EventKind::TurnStarted, start().after(seconds(1)));
    turn.mode = Some(SessionMode::Standard);
    ingest(&mut engine, &turn);
    ingest(
        &mut engine,
        &claude_event(
            "alpha",
            EventKind::UserInputRequired,
            start().after(seconds(2)),
        ),
    );

    let updated = engine.apply_status(
        ClaudeSessionStatus {
            state: ClaudeSessionState::Waiting,
            updated_at: start().after(seconds(3)),
        },
        "claude:alpha",
    );

    assert_eq!(updated, None);
    assert_eq!(
        engine.snapshot("claude:alpha").map(|row| row.phase),
        Some(SessionPhase::WaitingForUser)
    );
}

/// The ordering that decides the whole rule. `PermissionRequest` reaches this app before the
/// dialog is on screen — read in Claude Code's own code, where the hook is consumed as part
/// of the permission decision and the person is asked only afterwards — so at the moment the
/// wait is raised the record still says `busy` from whenever the turn began. A rule that read
/// the state alone would clear every wait as it was raised, and no dialog would ever light a
/// lamp.
#[test]
fn a_status_from_before_the_dialog_opened_does_not_end_the_wait() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::SessionStarted, start()),
    );
    let mut turn = claude_event("alpha", EventKind::TurnStarted, start().after(seconds(1)));
    turn.mode = Some(SessionMode::Standard);
    ingest(&mut engine, &turn);
    ingest(
        &mut engine,
        &claude_event(
            "alpha",
            EventKind::UserInputRequired,
            start().after(seconds(2)),
        ),
    );

    let updated = engine.apply_status(
        ClaudeSessionStatus {
            state: ClaudeSessionState::Busy,
            updated_at: start().after(seconds(1)),
        },
        "claude:alpha",
    );

    assert_eq!(updated, None);
    assert_eq!(
        engine.snapshot("claude:alpha").map(|row| row.phase),
        Some(SessionPhase::WaitingForUser)
    );
}

/// Codex keeps no such record, so a Codex row can only ever be reached by this through a
/// mistake — a session label that collides, a caller that forgot to ask the source. The one
/// door refuses it rather than trusting every caller to remember.
#[test]
fn a_codex_row_is_never_touched_by_claude_codes_record() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            AgentSource::Codex,
            "alpha",
            EventKind::SessionStarted,
            start(),
        ),
    );
    let mut turn = event(
        AgentSource::Codex,
        "alpha",
        EventKind::TurnStarted,
        start().after(seconds(1)),
    );
    turn.mode = Some(SessionMode::Standard);
    ingest(&mut engine, &turn);
    ingest(
        &mut engine,
        &event(
            AgentSource::Codex,
            "alpha",
            EventKind::UserInputRequired,
            start().after(seconds(2)),
        ),
    );

    let updated = engine.apply_status(
        ClaudeSessionStatus {
            state: ClaudeSessionState::Busy,
            updated_at: start().after(seconds(3)),
        },
        "codex:alpha",
    );

    assert_eq!(updated, None);
    assert_eq!(
        engine.snapshot("codex:alpha").map(|row| row.phase),
        Some(SessionPhase::WaitingForUser)
    );
}

/// No Swift case applies a word other than `busy`, or a record to a row that is not waiting.
/// Every word but `waiting` says no dialog is up, and that is all the record is ever taken
/// to say: a row that is not waiting on a person is left exactly as it was.
#[test]
fn every_word_but_waiting_ends_a_wait_and_no_word_moves_another_phase() {
    let row_after = |kinds: &[EventKind]| {
        let mut engine = SessionStateEngine::new();
        let mut at = start();
        for kind in kinds {
            let mut event = claude_event("alpha", *kind, at);
            event.mode = Some(SessionMode::Standard);
            ingest(&mut engine, &event);
            at = at.after(seconds(1));
        }
        engine
    };
    let said = |state| ClaudeSessionStatus {
        state,
        updated_at: start().after(seconds(60)),
    };

    for state in [
        ClaudeSessionState::Busy,
        ClaudeSessionState::Idle,
        ClaudeSessionState::Shell,
    ] {
        let mut waiting = row_after(&[EventKind::TurnStarted, EventKind::UserInputRequired]);
        assert_eq!(
            waiting
                .apply_status(said(state), "claude:alpha")
                .map(|row| row.phase),
            Some(SessionPhase::Executing),
            "{state:?}"
        );
    }

    for (kinds, phase) in [
        (&[EventKind::SessionStarted][..], SessionPhase::Idle),
        (&[EventKind::TurnStarted][..], SessionPhase::Executing),
        (
            &[EventKind::TurnStarted, EventKind::TurnCompleted][..],
            SessionPhase::Completed,
        ),
    ] {
        for state in [
            ClaudeSessionState::Busy,
            ClaudeSessionState::Idle,
            ClaudeSessionState::Waiting,
            ClaudeSessionState::Shell,
        ] {
            let mut engine = row_after(kinds);
            let before = engine.snapshot("claude:alpha").cloned();
            assert_eq!(
                engine.apply_status(said(state), "claude:alpha"),
                None,
                "{state:?} said to a row that is {phase:?}"
            );
            assert_eq!(engine.snapshot("claude:alpha").cloned(), before);
            assert_eq!(before.map(|row| row.phase), Some(phase));
        }
    }
}

/// A refused question ends the turn, and only the transcript says so. Its marker is written 9 ms
/// before the record leaves `waiting`, and the record is read every half second, so it is heard
/// first and must not make the marker old. Measured on Claude Code 2.1.354.
#[test]
fn a_record_at_rest_does_not_outdate_the_interruption_that_led_to_it() {
    let marker = TranscriptFact::TurnInterrupted {
        at: start().after(seconds(60)),
    };
    let phase_after = |state| {
        let mut engine = SessionStateEngine::new();
        let turn = claude_event("alpha", EventKind::TurnStarted, start());
        ingest(&mut engine, &turn);
        let asked = claude_event(
            "alpha",
            EventKind::UserInputRequired,
            start().after(seconds(1)),
        );
        ingest(&mut engine, &asked);
        let said = ClaudeSessionStatus {
            state,
            updated_at: start().after(Duration::from_millis(60_009)),
        };
        assert!(engine.apply_status(said, "claude:alpha").is_some());
        engine.apply_fact(&marker, "claude:alpha");
        engine.snapshot("claude:alpha").map(|row| row.phase)
    };

    for state in [ClaudeSessionState::Idle, ClaudeSessionState::Shell] {
        assert_eq!(phase_after(state), Some(SessionPhase::Idle), "{state:?}");
    }
    assert_eq!(
        phase_after(ClaudeSessionState::Busy),
        Some(SessionPhase::Executing),
        "an answer after the interruption means it is already behind"
    );
}

// MARK: - Reading the record

/// Not a case of the Swift suite: the four words Claude Code writes, each read as itself.
#[test]
fn each_of_the_four_words_is_read_as_its_own_state() {
    for (word, state) in [
        ("busy", ClaudeSessionState::Busy),
        ("idle", ClaudeSessionState::Idle),
        ("waiting", ClaudeSessionState::Waiting),
        ("shell", ClaudeSessionState::Shell),
    ] {
        let record = format!(r#"{{"status":"{word}","statusUpdatedAt":1789483499020}}"#);
        assert_eq!(
            ClaudeSessionStatus::from_session_record(record.as_bytes()).map(|status| status.state),
            Some(state),
            "{word}"
        );
    }
}

/// The record as Claude Code 2.1.272 writes it, fields and all, taken from this machine
/// while a dialog was up. `statusUpdatedAt` is milliseconds since the epoch.
#[test]
fn the_record_is_read_as_claude_code_writes_it() {
    let record = concat!(
        r#"{"pid":22983,"sessionId":"464a8e07","cwd":"/somewhere","kind":"interactive","#,
        r#""status":"waiting","waitingFor":"permission prompt","#,
        r#""updatedAt":1789483499020,"statusUpdatedAt":1789483499020}"#,
    );

    let status = ClaudeSessionStatus::from_session_record(record.as_bytes())
        .expect("a record Claude Code wrote");

    assert_eq!(status.state, ClaudeSessionState::Waiting);
    assert_eq!(
        status.updated_at,
        Moment::from_unix_nanoseconds(1_789_483_499_020_000_000)
    );
}

/// What the record has to say to be read, and how each of the two values is taken.
///
/// The Swift app was asked most of these on a Mac, and what is expected here is its answer: a
/// boolean, a string and a fraction for the time, a number no double holds, and a status
/// written twice, in either order. The rest follows from the same rules.
#[test]
fn a_record_is_read_only_where_it_is_certain() {
    let read = |fields: &str| {
        ClaudeSessionStatus::from_session_record(format!("{{{fields}}}").as_bytes())
            .map(|status| (status.state, status.updated_at.unix_nanoseconds()))
    };
    let busy_at = |nanoseconds: i64| Some((ClaudeSessionState::Busy, nanoseconds));

    assert_eq!(
        read(r#""status":"busy","updatedAt":5,"statusUpdatedAt":1789483499021"#),
        busy_at(1_789_483_499_021_000_000),
        "the time the status changed, not the time the record was written"
    );
    assert_eq!(read(r#""status":"busy","updatedAt":1789483499021"#), None);
    assert_eq!(read(r#""statusUpdatedAt":1789483499021"#), None);
    for word in ["nonsense", "", "Busy"] {
        assert_eq!(
            read(&format!(
                r#""status":"{word}","statusUpdatedAt":1789483499021"#
            )),
            None,
            "{word:?}"
        );
    }
    // A key written twice keeps its first value.
    assert_eq!(
        read(r#""status":"nonsense","status":"busy","statusUpdatedAt":1789483499021"#),
        None
    );
    assert_eq!(
        read(r#""status":"busy","status":"nonsense","statusUpdatedAt":1789483499021"#),
        busy_at(1_789_483_499_021_000_000)
    );
    // A boolean answers for the number one or nothing, as it does in the parser Swift reads with.
    assert_eq!(
        read(r#""status":"busy","statusUpdatedAt":true"#),
        busy_at(1_000_000)
    );
    assert_eq!(
        read(r#""status":"busy","statusUpdatedAt":false"#),
        busy_at(0)
    );
    assert_eq!(
        read(r#""status":"busy","statusUpdatedAt":"1789483499021""#),
        None
    );
    assert_eq!(read(r#""status":"busy","statusUpdatedAt":null"#), None);
    assert_eq!(read(r#""status":"busy","statusUpdatedAt":1e400"#), None);
    assert_eq!(
        read(r#""status":"busy","statusUpdatedAt":1789483499020.5"#),
        busy_at(1_789_483_499_020_500_000),
        "half a millisecond is half a millisecond"
    );
}
