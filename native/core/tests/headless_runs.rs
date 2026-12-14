//! Headless runs: hidden by default and shown on request, with nothing else touched by either
//! answer, and a run a person asked to end goes when it ends (ADR-0021).
//!
//! The cases of `HeadlessRunsTests` on the Swift side, under the same names.

mod support;

use agent_watch_core::session::shown;
use agent_watch_core::{
    AgentSource, EventEnvelope, EventKind, Moment, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot, SessionStateEngine,
};
use support::{claude_event, ingest, moment, seconds, session_at_index};

fn start() -> Moment {
    moment(1_791_418_000)
}

/// A session at rest in the place `index`, run by `client_kind`.
fn session_of(
    index: i64,
    source: AgentSource,
    client_kind: Option<SessionClientKind>,
) -> SessionSnapshot {
    let mut session = session_at_index(
        index,
        source,
        SessionMode::Unknown,
        SessionPhase::Idle,
        start(),
    );
    session.client_kind = client_kind;
    session
}

fn run_event(kind: EventKind, observed_at: Moment) -> EventEnvelope {
    let mut event = claude_event("run", kind, observed_at);
    event.agent_process_id = Some(7_220);
    event.client_kind = Some(SessionClientKind::Headless);
    event
}

#[test]
fn only_headless_runs_are_hidden_and_the_order_is_kept() {
    let sessions = [
        session_of(0, AgentSource::Claude, Some(SessionClientKind::Cli)),
        session_of(1, AgentSource::Codex, Some(SessionClientKind::Headless)),
        session_of(2, AgentSource::Claude, Some(SessionClientKind::Desktop)),
        session_of(3, AgentSource::Claude, Some(SessionClientKind::Headless)),
        session_of(4, AgentSource::Claude, Some(SessionClientKind::Background)),
        session_of(5, AgentSource::Claude, None),
    ];

    assert_eq!(
        shown(&sessions, false)
            .into_iter()
            .map(SessionSnapshot::id)
            .collect::<Vec<_>>(),
        [0, 2, 4, 5].map(|index: usize| sessions[index].id())
    );
    assert_eq!(shown(&sessions, true), sessions.iter().collect::<Vec<_>>());
}

/// A run is at work when a person asks to end it, where a broken session waits: the rule that
/// forgets a row gone back to work would forget every run at once.
#[test]
fn a_run_asked_to_end_goes_when_it_ends_though_it_was_at_work() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &run_event(EventKind::SessionStarted, start()));
    let row = ingest(
        &mut engine,
        &run_event(EventKind::TurnStarted, start().after(seconds(1))),
    );
    engine.remove_when_closed(row.id());

    assert_eq!(
        engine.take_rows_ended_as_asked(),
        [],
        "the run has not ended yet"
    );
    assert_eq!(
        engine.take_rows_ended_as_asked(),
        [],
        "and the request is still held"
    );
    assert!(engine.snapshot(row.id()).is_some());

    ingest(
        &mut engine,
        &run_event(EventKind::SessionEnded, start().after(seconds(2))),
    );

    assert_eq!(
        engine
            .take_rows_ended_as_asked()
            .iter()
            .map(SessionSnapshot::id)
            .collect::<Vec<_>>(),
        [row.id()]
    );
    assert!(engine.snapshot(row.id()).is_none());
}
