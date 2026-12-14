//! A background session that has done nothing is not a conversation yet (ADR-0005).
//!
//! The agents view of Claude Code 2.1.270 always holds one live background session and refills
//! it from a pre-warmed process the instant the current one settles. `~/.claude/daemon.log`
//! shows `bg settled … (done)` and, eight milliseconds later, `bg claimed-spare <new id>
//! (spare)`. Each of those spares sends `SessionStart` and, seconds later, `SessionEnd` — real
//! sessions, and rows nobody asked for: a person who stops one background job watched three
//! empty rows arrive in fifteen seconds.
//!
//! A session that takes a turn is a conversation whatever started it, so the rule waits for
//! one rather than trying to tell a spare from a job by its process — both run under `claude
//! bg-spare`, and neither writes a registry record until it is named.
//!
//! A terminal session is deliberately not covered: it is a window a person just opened, and
//! the session lifecycle tests hold the rule that its row appears at once.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::{
    AgentSource, EventEnvelope, EventKind, Moment, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot, SessionStateEngine,
};
use support::{claude_event, moment, seconds, session_at_index};

fn start() -> Moment {
    moment(5_000)
}

/// The one door, the same one the application uses.
fn deliver(engine: &mut SessionStateEngine, event: &EventEnvelope) -> Option<SessionSnapshot> {
    engine
        .receive(event)
        .expect("an event of the current schema version")
        .row
}

/// One event of a Claude session that says where it runs.
fn event_from(
    client_kind: SessionClientKind,
    label: &str,
    kind: EventKind,
    observed_at: Moment,
) -> EventEnvelope {
    let mut event = claude_event(label, kind, observed_at);
    event.client_kind = Some(client_kind);
    event
}

fn fork_start(label: &str, forked_from: &str, observed_at: Moment) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        label,
        EventKind::SessionStarted,
        observed_at,
    );
    event.mode = Some(SessionMode::Standard);
    event.agent_process_id = Some(502);
    event.client_kind = Some(SessionClientKind::Background);
    event.forked_from_session_id = Some(forked_from.to_owned());
    event
}

#[test]
fn a_background_session_gets_no_row_until_it_takes_a_turn() {
    let mut engine = SessionStateEngine::new();

    let row = deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "spare",
            EventKind::SessionStarted,
            start(),
        ),
    );

    assert_eq!(row, None, "a start alone says nothing worth a row");
    assert_eq!(engine.snapshots(), &BTreeMap::new());
}

#[test]
fn a_background_session_that_ends_without_a_turn_leaves_no_row() {
    let mut engine = SessionStateEngine::new();
    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "spare",
            EventKind::SessionStarted,
            start(),
        ),
    );

    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "spare",
            EventKind::SessionEnded,
            start().after(seconds(6)),
        ),
    );

    assert!(
        engine.snapshots().is_empty(),
        "no row, and so no tombstone of one either"
    );
}

#[test]
fn a_background_session_gets_its_row_on_the_first_turn() {
    let mut engine = SessionStateEngine::new();
    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::SessionStarted,
            start(),
        ),
    );

    let row = deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::TurnStarted,
            start().after(seconds(1)),
        ),
    )
    .expect("the first turn takes a row");

    assert_eq!(row.id(), "claude:job");
    assert_eq!(row.phase, SessionPhase::Executing);
    assert_eq!(engine.snapshots().len(), 1);
}

/// Any sign of life, not only a turn. An app started midway through a background job hears
/// whatever that job does next — a tool call of its own, or a question for a person — and a
/// rule that waited for a turn would leave it invisible until the next one.
#[test]
fn a_background_session_gets_its_row_on_any_first_sign_of_life() {
    let mut engine = SessionStateEngine::new();
    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::SessionStarted,
            start(),
        ),
    );

    let row = deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::ActivityStarted,
            start().after(seconds(1)),
        ),
    )
    .expect("a call of its own takes a row");

    assert_eq!(row.id(), "claude:job");
    assert_eq!(engine.snapshots().len(), 1);
}

/// A session cleared and started again under the same label is alive, and the second start is
/// its own first sign of life rather than another start to hold back.
#[test]
fn a_second_start_on_a_withheld_label_gives_it_a_row() {
    let mut engine = SessionStateEngine::new();
    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::SessionStarted,
            start(),
        ),
    );

    let row = deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            "job",
            EventKind::SessionStarted,
            start().after(seconds(2)),
        ),
    )
    .expect("the second start takes a row");

    assert_eq!(row.id(), "claude:job");
    assert_eq!(engine.snapshots().len(), 1);
}

/// The copy `/bg` starts continues the row of the session it was copied from. It is that
/// conversation, on the widget since long before, and holding its start back would take the
/// row away from a person in the middle of using it.
#[test]
fn a_copy_continuing_a_row_is_never_withheld() {
    let mut engine = SessionStateEngine::new();
    deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Cli,
            "alpha",
            EventKind::SessionStarted,
            start(),
        ),
    );

    let copy_starts = fork_start("beta", "alpha", start().after(seconds(10)));
    let change = engine
        .receive(&copy_starts)
        .expect("an event of the current schema version");

    assert_eq!(change.withheld, None);
    assert_eq!(
        change.row.as_ref().map(SessionSnapshot::id),
        Some("claude:alpha")
    );
    assert_eq!(engine.snapshots().len(), 1);
}

/// A background job the file remembers is a row already. Its next start — the supervisor
/// restarts a job on `claude attach` — belongs to that row and is not held back.
#[test]
fn a_restored_background_session_is_never_withheld() {
    let mut engine = SessionStateEngine::new();
    let mut remembered = session_at_index(
        3,
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        start(),
    );
    remembered.client_kind = Some(SessionClientKind::Background);
    engine.restore(&[remembered]);
    let restored = engine
        .snapshots()
        .values()
        .next()
        .expect("the row the file brought back")
        .clone();

    let row = deliver(
        &mut engine,
        &event_from(
            SessionClientKind::Background,
            restored.session_label(),
            EventKind::SessionStarted,
            start().after(seconds(60)),
        ),
    );

    assert_eq!(
        row.as_ref().map(SessionSnapshot::id),
        Some(restored.id()),
        "the start belongs to the row the file brought back"
    );
    assert_eq!(engine.snapshots().len(), 1);
}
