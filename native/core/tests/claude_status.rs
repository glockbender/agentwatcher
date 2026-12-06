//! Claude Code's own record of one of its processes, `~/.claude/sessions/<pid>.json`, as a
//! source of one fact and one only: the dialog this session was waiting on is gone.
//!
//! Why it is needed at all: nothing else observes the moment a person answers. The hooks
//! report the request (`PermissionRequest`) and, much later, the end of the call that was
//! approved; the transcript writes nothing in between. A `git push` approved at once left the
//! row claiming "approval needed" for the 89 seconds the command then ran.
//!
//! The record reaches these tests as a value: reading it out of its file is the caller's.

mod support;

use agent_watch_core::{
    AgentSource, ClaudeSessionState, ClaudeSessionStatus, EventKind, Moment, SessionMode,
    SessionPhase, SessionSnapshot, SessionStateEngine,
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
