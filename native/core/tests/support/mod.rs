//! What the session tests share: a session as most of them need one, and moments counted in
//! seconds from a start. The same shape as `testSession` in the Swift package's test support.

#![allow(dead_code, reason = "each test file uses the part of this it needs")]

pub mod resources;

use std::path::PathBuf;
use std::time::Duration;

use agent_watch_core::{
    ActivityKind, AgentSource, EventEnvelope, EventKind, Moment, SessionActivity, SessionMode,
    SessionPhase, SessionSnapshot, SessionStateEngine, UserInputRequestKind,
};

/// `seconds` after the start of 1970.
pub fn moment(seconds: i64) -> Moment {
    Moment::from_unix_seconds(seconds)
}

pub fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

/// A session of `source` in `phase`, named the way a person would see it.
pub fn session(
    source: AgentSource,
    mode: SessionMode,
    phase: SessionPhase,
    last_observed_at: Moment,
) -> SessionSnapshot {
    session_at_index(0, source, mode, phase, last_observed_at)
}

pub fn session_at_index(
    index: i64,
    source: AgentSource,
    mode: SessionMode,
    phase: SessionPhase,
    last_observed_at: Moment,
) -> SessionSnapshot {
    let label = format!("session-{index}");
    let mut session = SessionSnapshot::new(
        &SessionSnapshot::id_for(source, &label),
        source,
        index,
        last_observed_at,
    );
    session.title = Some("Session".to_owned());
    session.mode = mode;
    session.phase = phase;
    session
}

/// A Claude session in `phase` with nothing else said about it.
pub fn claude_session(phase: SessionPhase, last_observed_at: Moment) -> SessionSnapshot {
    session(
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        last_observed_at,
    )
}

pub fn shell(id: &str, started_at: Moment) -> SessionActivity {
    SessionActivity::new(id, ActivityKind::Shell, started_at)
}

/// A subagent: the call that goes on after the turn that spawned it has ended.
pub fn subagent(id: &str, started_at: Moment) -> SessionActivity {
    SessionActivity {
        outlives_turn: true,
        ..SessionActivity::new(id, ActivityKind::Subagent, started_at)
    }
}

/// A call made from inside the subagent `owner`.
pub fn call_of(owner: &str, id: &str, started_at: Moment) -> SessionActivity {
    SessionActivity {
        parent_id: Some(owner.to_owned()),
        ..shell(id, started_at)
    }
}

/// A shell asked to run in the background: it outlives its call and its turn.
pub fn background_shell(id: &str, started_at: Moment) -> SessionActivity {
    SessionActivity {
        outlives_turn: true,
        outlives_its_call: true,
        ..SessionActivity::new(id, ActivityKind::BackgroundTask, started_at)
    }
}

/// One event as the engine receives it, with the fields most tests never mention filled in.
/// The same shape as `testEvent` in the Swift package's test support.
///
/// Two fields follow from the kind so that an event is well-formed without the test saying so:
/// a completed activity names one, and a request for input says which kind.
pub fn event(
    source: AgentSource,
    session_label: &str,
    kind: EventKind,
    observed_at: Moment,
) -> EventEnvelope {
    let mut event = EventEnvelope::new(source, session_label, kind, observed_at);
    if kind == EventKind::ActivityCompleted {
        event.activity_id = Some("activity-1".to_owned());
    }
    if kind == EventKind::UserInputRequired {
        event.user_input_request_kind = Some(UserInputRequestKind::Approval);
    }
    event
}

/// The same event from a Claude session.
pub fn claude_event(session_label: &str, kind: EventKind, observed_at: Moment) -> EventEnvelope {
    event(AgentSource::Claude, session_label, kind, observed_at)
}

/// The row this event landed on, the way `ingest` answers in the Swift package's test support.
///
/// Through `receive` rather than around it: the app applies every event that way. Panics when
/// the event took no row at all — that is a fact about background sessions with a rule of its
/// own, and a test that means to check it asks `receive` directly.
pub fn ingest(engine: &mut SessionStateEngine, event: &EventEnvelope) -> SessionSnapshot {
    engine
        .receive(event)
        .expect("an event of the current schema version")
        .row
        .expect("the event took a row")
}

/// The file or folder at `relative` under the repository's `Fixtures/`, which the Swift tests
/// read as well.
pub fn fixture(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures")
        .join(relative)
}

/// Whether this run is to write the fixtures of the test file `name` anew rather than check
/// them: `AGENT_WATCH_RECORD_FIXTURES=<name>`, the switch the Swift tests take, naming the file
/// as they name a class.
pub fn records(name: &str) -> bool {
    let asked = std::env::var("AGENT_WATCH_RECORD_FIXTURES").ok();
    assert_ne!(
        asked.as_deref(),
        Some("1"),
        "AGENT_WATCH_RECORD_FIXTURES names the test file to record, not 1"
    );
    asked.as_deref() == Some(name)
}
