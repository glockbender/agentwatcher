//! What a session brings back from a previous launch, and what it must leave behind.

mod support;

use std::collections::BTreeSet;

use agent_watch_core::history;
use agent_watch_core::silence;
use agent_watch_core::{
    AgentSource, AwaitedDialog, BackgroundWorkKind, EventKind, MonitoringFault, SessionActivity,
    SessionContextTelemetry, SessionPhase, SessionSnapshot, SessionStateEngine,
    UserInputRequestKind,
};
use support::{claude_event, ingest, moment, seconds, shell};

fn now() -> agent_watch_core::Moment {
    moment(1_700_000_000)
}

fn snapshot(
    id: &str,
    source: AgentSource,
    arrival_index: i64,
    phase: SessionPhase,
) -> SessionSnapshot {
    let mut snapshot = SessionSnapshot::new(id, source, arrival_index, now());
    snapshot.phase = phase;
    snapshot
}

/// A session a previous launch left working, ten minutes before this one.
fn remembered(id: &str, arrival_index: i64) -> SessionSnapshot {
    let mut snapshot = snapshot(
        id,
        AgentSource::Claude,
        arrival_index,
        SessionPhase::Executing,
    );
    snapshot.last_observed_at = now().before(seconds(600));
    snapshot
}

#[test]
fn restoring_context_keeps_transcript_counts_and_drops_old_claude_relay_figures() {
    let tokens_only = SessionContextTelemetry {
        total_input_tokens: 5_000,
        used_percentage: None,
    };
    let with_percentage = SessionContextTelemetry {
        total_input_tokens: 10_000,
        used_percentage: Some(4.0),
    };
    let mut relay = snapshot(
        "claude:relay",
        AgentSource::Claude,
        0,
        SessionPhase::Completed,
    );
    relay.context_telemetry = Some(with_percentage);
    let mut claude = snapshot(
        "claude:transcript",
        AgentSource::Claude,
        1,
        SessionPhase::Completed,
    );
    claude.context_telemetry = Some(tokens_only);
    let mut codex = snapshot(
        "codex:transcript",
        AgentSource::Codex,
        2,
        SessionPhase::Completed,
    );
    codex.context_telemetry = Some(with_percentage);
    let mut engine = SessionStateEngine::new();

    let restored = engine.restore(&[relay, claude, codex]);
    let figures = |id: &str| {
        restored
            .iter()
            .find(|row| row.id() == id)
            .and_then(|row| row.context_telemetry)
    };

    assert_eq!(restored.len(), 3);
    assert_eq!(figures("claude:relay"), None);
    assert_eq!(figures("claude:transcript"), Some(tokens_only));
    assert_eq!(figures("codex:transcript"), Some(with_percentage));
}

/// The lifecycle is the half that cannot survive: a session restored as working has an empty
/// activity list and an old age, which is exactly the shape an unexplained silence has. Every
/// restart would raise a warning on every session that had been working.
#[test]
fn a_restored_session_keeps_no_lifecycle_and_raises_no_alarm() {
    let mut engine = SessionStateEngine::new();
    let mut working = remembered("claude:abc", 0);
    working.set_awaited_dialogs(vec![AwaitedDialog {
        agent_id: None,
        activity_id: Some("call-1".to_owned()),
        kind: Some(UserInputRequestKind::Approval),
    }]);
    working.activities = vec![shell("call-1", now().before(seconds(600)))];
    working.monitoring_fault = Some(MonitoringFault::UnexplainedSilence);

    let restored = engine.restore(&[working]);

    assert_eq!(
        restored.iter().map(SessionSnapshot::id).collect::<Vec<_>>(),
        ["claude:abc"]
    );
    let stored = engine.snapshot("claude:abc").expect("the restored row");
    assert_eq!(stored.phase, SessionPhase::Disconnected);
    assert_eq!(stored.activities, Vec::<SessionActivity>::new());
    assert_eq!(stored.unanswered_dialogs(), []);
    assert_eq!(stored.user_input_request_kind(), None);
    assert_eq!(stored.monitoring_fault, None);
    assert!(!silence::is_unexplained(
        stored,
        now(),
        silence::DEFAULT_UNEXPLAINED_AFTER
    ));
}

/// Work the last turn left running goes the same way its activities do, and for the same
/// reason: nothing has been observed since, so nothing may be claimed.
#[test]
fn a_restored_session_claims_no_background_work_nobody_has_seen_since() {
    let mut working = snapshot(
        "claude:abc",
        AgentSource::Claude,
        0,
        SessionPhase::Completed,
    );
    working.last_observed_at = now().before(seconds(600));
    working.background_work = Some(vec![BackgroundWorkKind::Shell]);

    let remembered = history::remembered(&working, None);

    assert_eq!(remembered.background_work, None);
}

/// Order is the one thing a restart could quietly ruin. The index a session was given when it
/// first appeared is kept, so the rows come back where they were — and the engine's counter
/// has to move past them, or the next new session would be handed an index a restored row
/// already holds.
#[test]
fn restored_rows_keep_their_place_and_a_new_session_joins_after_them() {
    let mut engine = SessionStateEngine::new();

    let restored = engine.restore(&[
        remembered("claude:second", 7),
        remembered("claude:first", 5),
    ]);

    assert_eq!(
        restored.iter().map(SessionSnapshot::id).collect::<Vec<_>>(),
        ["claude:first", "claude:second"]
    );
    assert_eq!(
        engine.snapshot("claude:first").map(|row| row.arrival_index),
        Some(5)
    );
    assert_eq!(
        engine
            .snapshot("claude:second")
            .map(|row| row.arrival_index),
        Some(7)
    );

    let fresh = ingest(
        &mut engine,
        &claude_event("third", EventKind::SessionStarted, now()),
    );
    assert_eq!(fresh.arrival_index, 8);
}

/// Restoring runs at launch, before anything is listening, so this is a guard rather than an
/// everyday case. It is still the one that matters: an event is the live truth and a memory
/// of the same session is by definition older than it.
#[test]
fn a_memory_never_overwrites_a_session_the_app_has_already_heard_from() {
    let mut engine = SessionStateEngine::new();
    let live = ingest(
        &mut engine,
        &claude_event("abc", EventKind::SessionStarted, now()),
    );
    assert_eq!(live.phase, SessionPhase::Idle);

    let restored = engine.restore(&[remembered(live.id(), 4)]);

    assert_eq!(restored, []);
    let stored = engine.snapshot(live.id()).expect("the live row");
    assert_eq!(stored.arrival_index, 0);
    assert_eq!(stored.phase, SessionPhase::Idle);
}

/// The index is what keeps the rows still, so two rows must never hold the same one. A memory
/// of a different session still carries an index the engine may have handed out in the
/// meantime, and the list is sorted by it.
#[test]
fn a_restored_row_never_takes_an_index_the_engine_has_already_handed_out() {
    let mut engine = SessionStateEngine::new();
    let live = ingest(
        &mut engine,
        &claude_event("fresh", EventKind::SessionStarted, now()),
    );
    assert_eq!(live.arrival_index, 0);

    let restored = engine.restore(&[remembered("claude:from-before", 0)]);

    assert_eq!(restored.len(), 1);
    let indices: BTreeSet<i64> = engine
        .snapshots()
        .values()
        .map(|row| row.arrival_index)
        .collect();
    assert_eq!(
        indices.len(),
        2,
        "two rows on one index leave their order to chance"
    );
}

/// No case of `SessionHistoryTests` reads a list: a closed session's host is gone, so nothing
/// could vouch for its row on the next launch, and the list leaves it out.
#[test]
fn a_closed_session_is_not_kept_for_the_next_launch() {
    let open = snapshot("claude:open", AgentSource::Claude, 0, SessionPhase::Idle);
    let closed = snapshot(
        "claude:closed",
        AgentSource::Claude,
        1,
        SessionPhase::SessionClosed,
    );

    let kept = history::records([&open, &closed], &std::collections::BTreeMap::new());

    assert_eq!(
        kept.iter().map(SessionSnapshot::id).collect::<Vec<_>>(),
        ["claude:open"]
    );
}
