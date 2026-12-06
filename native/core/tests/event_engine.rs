//! What a row makes of a hook: the event read out of a request, handed to the state engine.
//!
//! The cases of `EventProtocolTests`, `BackgroundWorkTests` and `RateLimitTests` on the Swift
//! side that go on from the event to the row, each whole and under its own name: what the
//! hook is read as, then what the row makes of it.
//!
//! One case is named `…_in_the_engine`: the second half of the case of that name in
//! `reducer.rs`, which builds its row by hand.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use agent_watch_core::freshness::{self, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER};
use agent_watch_core::wire::control;
use agent_watch_core::{
    ActivityKind, AgentSource, BackgroundWorkKind, EventEnvelope, EventIngestionError, EventKind,
    HookIngressRequest, JsonValue, Moment, RequestFacts, SessionAttention, SessionAttentionCounts,
    SessionBlock, SessionEvent, SessionFreshness, SessionMode, SessionPhase, SessionSnapshot,
    SessionStateEngine, TranscriptSignals, history, normalize, normalize_request, redact, reduce,
    silence,
};
use support::{claude_session, ingest, moment, seconds};

fn start() -> Moment {
    moment(2_000)
}

/// `count` seconds after the start.
fn later(count: u64) -> Moment {
    start().after(seconds(count))
}

fn payload(json: &str) -> JsonValue {
    serde_json::from_str(json).unwrap()
}

fn session_only() -> JsonValue {
    payload(r#"{"session_id": "id_session"}"#)
}

/// A shell call of the session, as both hooks about it carry it.
fn shell_call(tool_use_id: &str) -> JsonValue {
    payload(&format!(
        r#"{{"session_id": "id_session", "tool_use_id": "{tool_use_id}", "tool_name": "Bash"}}"#
    ))
}

/// The event a redacted payload reports, with nothing said beside it.
fn heard(
    source: AgentSource,
    declared_event: &str,
    payload: &JsonValue,
    observed_at: Moment,
) -> EventEnvelope {
    normalize(
        source,
        declared_event,
        payload,
        observed_at,
        RequestFacts::default(),
    )
    .unwrap()
}

/// The same event, heard at the start.
fn event(source: AgentSource, declared_event: &str, payload: &JsonValue) -> EventEnvelope {
    heard(source, declared_event, payload, start())
}

/// The event a request reports once it has crossed to the app.
fn received(declared_event: &str, json: &str) -> EventEnvelope {
    normalize_request(
        &HookIngressRequest::new(AgentSource::Claude, declared_event, payload(json)),
        start(),
    )
    .unwrap()
}

/// The same, from a Claude session.
fn from_claude(declared_event: &str, payload: &JsonValue, observed_at: Moment) -> EventEnvelope {
    heard(AgentSource::Claude, declared_event, payload, observed_at)
}

/// The start of a shell call the sender said was asked to run in the background.
fn background_shell_started(payload: &JsonValue, observed_at: Moment) -> EventEnvelope {
    normalize(
        AgentSource::Claude,
        "PreToolUse",
        payload,
        observed_at,
        RequestFacts {
            tool_runs_in_background: Some(true),
            ..RequestFacts::default()
        },
    )
    .unwrap()
}

/// The end of a turn that said what it left running.
fn stop_reporting(work: Vec<BackgroundWorkKind>, observed_at: Moment) -> EventEnvelope {
    normalize(
        AgentSource::Claude,
        "Stop",
        &session_only(),
        observed_at,
        RequestFacts {
            background_work: Some(work),
            ..RequestFacts::default()
        },
    )
    .unwrap()
}

fn fixture(name: &str) -> Vec<HookIngressRequest> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/HookPayloads")
        .join(format!("{name}.jsonl"));
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| HookIngressRequest::from_message(line.as_bytes()).unwrap())
        .collect()
}

/// The row after each hook of a recorded session, the hooks one second apart.
fn ingest_fixture(name: &str) -> Vec<SessionSnapshot> {
    let mut engine = SessionStateEngine::new();
    (0..)
        .zip(fixture(name))
        .map(|(index, request)| {
            let event = heard(
                request.source,
                &request.declared_event,
                &request.payload,
                later(index),
            );
            ingest(&mut engine, &event)
        })
        .collect()
}

fn kinds(row: &SessionSnapshot) -> Vec<ActivityKind> {
    row.activities
        .iter()
        .map(|activity| activity.kind)
        .collect()
}

fn phases(rows: &[SessionSnapshot]) -> Vec<SessionPhase> {
    rows.iter().map(|row| row.phase).collect()
}

// MARK: - EventProtocolTests

#[test]
fn claude_fixture_normalizes_each_lifecycle_transition() {
    // What the hook is read as.
    {
        let events: Vec<_> = fixture("claude-basic-lifecycle")
            .iter()
            .map(|request| normalize_request(request, start()).unwrap())
            .collect();

        assert!(
            events
                .iter()
                .all(|event| event.source == AgentSource::Claude)
        );
        assert_eq!(
            events.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [
                EventKind::SessionStarted,
                EventKind::TurnStarted,
                EventKind::ActivityStarted,
                EventKind::ActivityCompleted,
                EventKind::TurnCompleted,
            ]
        );
        assert_eq!(events[0].mode, None, "a start that states no mode");
        assert_eq!(events[1].mode, Some(SessionMode::Standard));
        assert_eq!(events[2].activity_id, events[3].activity_id);
    }

    // What the row makes of it.
    let snapshots = ingest_fixture("claude-basic-lifecycle");

    assert_eq!(
        snapshots
            .iter()
            .map(SessionSnapshot::source)
            .collect::<Vec<_>>(),
        [AgentSource::Claude; 5]
    );
    assert_eq!(
        phases(&snapshots),
        [
            SessionPhase::Idle,
            SessionPhase::Executing,
            SessionPhase::Executing,
            SessionPhase::Executing,
            SessionPhase::Completed,
        ]
    );
    assert_eq!(snapshots[0].mode, SessionMode::Unknown);
    assert_eq!(snapshots[1].mode, SessionMode::Standard);
    assert_eq!(snapshots[2].activities.len(), 1);
    assert_eq!(snapshots[3].activities, []);
}

#[test]
fn codex_fixture_normalizes_each_lifecycle_transition() {
    // What the hook is read as.
    {
        let events: Vec<_> = fixture("codex-basic-lifecycle")
            .iter()
            .map(|request| normalize_request(request, start()).unwrap())
            .collect();

        assert!(
            events
                .iter()
                .all(|event| event.source == AgentSource::Codex)
        );
        assert_eq!(
            events.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [
                EventKind::SessionStarted,
                EventKind::TurnStarted,
                EventKind::ActivityStarted,
                EventKind::ActivityCompleted,
                EventKind::TurnCompleted,
            ]
        );
        assert_eq!(events[2].activity_kind, Some(ActivityKind::Shell));
    }

    // What the row makes of it.
    let snapshots = ingest_fixture("codex-basic-lifecycle");

    assert_eq!(
        snapshots
            .iter()
            .map(SessionSnapshot::source)
            .collect::<Vec<_>>(),
        [AgentSource::Codex; 5]
    );
    assert_eq!(
        phases(&snapshots),
        [
            SessionPhase::Idle,
            SessionPhase::Executing,
            SessionPhase::Executing,
            SessionPhase::Executing,
            SessionPhase::Completed,
        ]
    );
    assert_eq!(
        snapshots[2]
            .activities
            .first()
            .map(|activity| activity.kind),
        Some(ActivityKind::Shell)
    );
    assert_eq!(snapshots[3].activities, []);
}

#[test]
fn plan_permission_mode_maps_to_plan_mode() {
    // What the hook is read as.
    {
        let event = event(
            AgentSource::Claude,
            "UserPromptSubmit",
            &payload(r#"{"session_id": "id_session", "permission_mode": "plan"}"#),
        );

        assert_eq!(event.kind, EventKind::TurnStarted);
        assert_eq!(event.mode, Some(SessionMode::Plan));
    }

    // What the row makes of it.
    let event = from_claude(
        "UserPromptSubmit",
        &payload(r#"{"session_id": "id_session", "permission_mode": "plan"}"#),
        start(),
    );

    let mut engine = SessionStateEngine::new();
    let snapshot = ingest(&mut engine, &event);

    assert_eq!(snapshot.phase, SessionPhase::Planning);
}

/// A background shell is its own kind of work, and the end of its call is not the end of the
/// command: on real transcripts the call reports back in about five seconds while the command
/// runs on.
///
/// Where the work does end is a separate question, covered by
/// `a_background_shell_survives_the_stop_of_its_own_turn` and
/// `the_next_turn_ends_background_work_but_not_a_subagent_in_the_engine`.
#[test]
fn a_background_shell_is_shown_as_background_work_and_outlives_its_own_call() {
    // What the hook is read as.
    {
        let started = normalize(
            AgentSource::Claude,
            "PreToolUse",
            &payload(
                r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Bash"}"#,
            ),
            start(),
            RequestFacts {
                tool_runs_in_background: Some(true),
                ..RequestFacts::default()
            },
        )
        .unwrap();

        assert_eq!(started.activity_kind, Some(ActivityKind::BackgroundTask));
        assert!(started.activity_outlives_its_call);
        assert!(
            started.activity_outlives_turn,
            "the command keeps running after the turn ends"
        );
    }

    // What the row makes of it.
    let mut engine = SessionStateEngine::new();
    let call = shell_call("id_call");

    ingest(&mut engine, &background_shell_started(&call, start()));
    let after_call = ingest(&mut engine, &from_claude("PostToolUse", &call, later(5)));

    assert_eq!(
        kinds(&after_call),
        [ActivityKind::BackgroundTask],
        "still running"
    );
}

#[test]
fn a_turn_ending_in_an_error_is_not_a_turn_that_completed() {
    // What the hook is read as.
    {
        let failed = event(AgentSource::Claude, "StopFailure", &session_only());

        assert_eq!(failed.kind, EventKind::TurnFailed);
    }

    // What the row makes of it.
    let mut engine = SessionStateEngine::new();
    let failed = from_claude("StopFailure", &session_only(), start());

    let snapshot = ingest(&mut engine, &failed);

    assert_eq!(snapshot.phase, SessionPhase::Failed);
}

/// What replaced a hook for the successful end of a call, and the reason it is not asked for.
///
/// A tool call is closed by two things that were always there. This is the second one: the
/// end of a turn sweeps every activity that does not outlive it, so a call whose ending nobody
/// reported cannot survive its own turn. The first is the transcript, which closes it sooner.
///
/// So a hook per tool call bought freshness counted in seconds for a process launch of
/// 0.78 s, and that trade was refused. This is the case that has to fail before anyone puts
/// the hook back.
#[test]
fn a_tool_call_is_closed_by_the_end_of_its_turn_with_no_post_tool_use() {
    let mut engine = SessionStateEngine::new();
    let session = session_only();
    for event in ["SessionStart", "UserPromptSubmit"] {
        ingest(&mut engine, &from_claude(event, &session, start()));
    }
    let running = ingest(
        &mut engine,
        &from_claude("PreToolUse", &shell_call("id_call"), later(1)),
    );
    assert_eq!(
        running.activities.len(),
        1,
        "the call is open, and no hook will close it"
    );

    let ended = ingest(&mut engine, &from_claude("Stop", &session, later(2)));

    assert!(
        ended.activities.is_empty(),
        "a call with no reported ending dies with its turn"
    );
    assert_eq!(ended.phase, SessionPhase::Completed);
}

/// Codex reports an interruption outright. Claude does not — there the same fact has to be dug
/// out of the transcript, which is why reading it on silence exists at all.
///
/// What makes the hook worth registering is the landing: `idle`, with nothing running.
/// `completed` would say the work a person stopped had finished, and a green lamp on a turn
/// somebody cancelled states the opposite of what happened.
#[test]
fn an_interrupted_codex_turn_stops_everything_and_settles_idle() {
    // What the hook is read as.
    {
        let interrupted = event(AgentSource::Codex, "Interrupt", &session_only());

        assert_eq!(interrupted.kind, EventKind::TurnInterrupted);
    }

    // What the row makes of it.
    let mut engine = SessionStateEngine::new();
    let session = session_only();
    for event in ["SessionStart", "UserPromptSubmit"] {
        ingest(
            &mut engine,
            &heard(AgentSource::Codex, event, &session, start()),
        );
    }
    let running = ingest(
        &mut engine,
        &heard(
            AgentSource::Codex,
            "PreToolUse",
            &shell_call("id_call"),
            later(1),
        ),
    );
    assert_eq!(running.activities.len(), 1);

    let interrupted = heard(AgentSource::Codex, "Interrupt", &session, later(2));
    let snapshot = ingest(&mut engine, &interrupted);

    assert_eq!(snapshot.phase, SessionPhase::Idle);
    assert!(
        snapshot.activities.is_empty(),
        "the interruption is aimed at the whole turn"
    );
}

/// The reported bug, end to end: a subagent tool call the user refused. Before this the
/// session was left claiming to wait for a subtask that had never started.
#[test]
fn a_refused_subagent_call_does_not_leave_the_session_waiting_for_subtasks() {
    let mut engine = SessionStateEngine::new();
    let call =
        payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Agent"}"#);

    for (index, declared_event) in
        (0..).zip(["UserPromptSubmit", "PreToolUse", "PermissionRequest"])
    {
        ingest(
            &mut engine,
            &from_claude(declared_event, &call, later(index)),
        );
    }

    let denied = from_claude("PermissionDenied", &call, later(3));
    let after_denial = ingest(&mut engine, &denied);

    assert_eq!(after_denial.activities, []);

    let stopped = from_claude("Stop", &session_only(), later(4));
    let after_stop = ingest(&mut engine, &stopped);

    assert_eq!(after_stop.phase, SessionPhase::Completed);
    assert_eq!(after_stop.activities, []);
}

/// Compaction is why a session can go quiet for a while without waiting on anything, so it is
/// shown as work of its own rather than left unexplained. The pair shares one identifier,
/// which is what lets the second close the first.
#[test]
fn compaction_is_shown_as_work_and_ends_with_its_own_event() {
    // What the hook is read as.
    {
        let started = event(AgentSource::Claude, "PreCompact", &session_only());
        let finished = event(AgentSource::Claude, "PostCompact", &session_only());

        assert_eq!(started.kind, EventKind::ActivityStarted);
        assert_eq!(started.activity_kind, Some(ActivityKind::Compaction));
        assert!(
            !started.activity_outlives_turn,
            "a compaction that never reports its end is cleared by the turn"
        );
        assert_eq!(finished.kind, EventKind::ActivityCompleted);
        assert!(started.activity_id.is_some());
        assert_eq!(started.activity_id, finished.activity_id);
    }

    // What the row makes of it.
    let mut engine = SessionStateEngine::new();
    let session = session_only();

    let compacting = ingest(&mut engine, &from_claude("PreCompact", &session, start()));
    assert_eq!(
        compacting
            .activities
            .iter()
            .map(|activity| activity.kind)
            .collect::<Vec<_>>(),
        [ActivityKind::Compaction],
        "the row shows the compaction while it runs"
    );
    let finished = ingest(&mut engine, &from_claude("PostCompact", &session, later(6)));

    assert!(
        finished.activities.is_empty(),
        "the pair shares one identifier, so it closes"
    );
}

/// Compaction can fail, and then no `PostCompact` arrives. The end of the turn is the bound —
/// the same rule that clears any other call nobody reported the end of.
#[test]
fn a_compaction_that_never_reported_its_end_is_cleared_by_the_turn() {
    let mut engine = SessionStateEngine::new();
    let session = session_only();

    ingest(&mut engine, &from_claude("PreCompact", &session, start()));
    let after_stop = ingest(&mut engine, &from_claude("Stop", &session, later(30)));

    assert_eq!(after_stop.activities, []);
    assert_eq!(after_stop.phase, SessionPhase::Completed);
}

/// A background shell outlives the turn that started it. In this project's own event log a
/// task started at 00:08:52 handed back its handle at 00:08:57, `Stop` arrived at 00:09:21,
/// and the script itself only finished at 00:12:16 — so for almost three minutes the widget
/// dropped the row and called the session finished.
///
/// Built from hook events rather than from a hand-made activity: the reducer already kept a
/// background task that said it outlived the turn, and the normalizer never made one, so a
/// test that assembled the activity itself passed while the product was wrong.
#[test]
fn a_background_shell_survives_the_stop_of_its_own_turn() {
    let mut engine = SessionStateEngine::new();
    let call = shell_call("id_background");

    ingest(&mut engine, &background_shell_started(&call, start()));
    // The call reporting success is the handle coming back, not the command ending.
    ingest(&mut engine, &from_claude("PostToolUse", &call, later(5)));
    let after_stop = ingest(
        &mut engine,
        &from_claude("Stop", &session_only(), later(29)),
    );

    assert_eq!(kinds(&after_stop), [ActivityKind::BackgroundTask]);
    assert_eq!(after_stop.phase, SessionPhase::WaitingForChildren);
}

/// The next turn is where background work ends, because the notification of its ending is
/// what starts that turn. A subagent is the opposite case in the same sweep: its own stop
/// reports its end, so a new prompt must not take it away.
///
/// `reducer.rs` holds this for activities made by hand; here they come from the hooks.
#[test]
fn the_next_turn_ends_background_work_but_not_a_subagent_in_the_engine() {
    let mut engine = SessionStateEngine::new();

    ingest(
        &mut engine,
        &background_shell_started(&shell_call("id_background"), start()),
    );
    ingest(
        &mut engine,
        &from_claude(
            "SubagentStart",
            &payload(r#"{"session_id": "id_session", "agent_id": "id_agent"}"#),
            later(1),
        ),
    );
    let after_next_turn = ingest(
        &mut engine,
        &from_claude("UserPromptSubmit", &session_only(), later(180)),
    );

    assert_eq!(kinds(&after_next_turn), [ActivityKind::Subagent]);
    assert_eq!(after_next_turn.phase, SessionPhase::Executing);
}

/// One subagent must be counted once. Its tool call and its own start are two events with
/// different identifiers, so naming both a subagent showed two subagents for the two seconds
/// the call takes to return.
#[test]
fn one_subagent_is_counted_once() {
    let mut engine = SessionStateEngine::new();
    let call =
        payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Agent"}"#);
    let subagent = payload(r#"{"session_id": "id_session", "agent_id": "id_agent"}"#);
    let count_of = |row: &SessionSnapshot, kind: ActivityKind| {
        row.activities
            .iter()
            .filter(|activity| activity.kind == kind)
            .count()
    };

    ingest(&mut engine, &from_claude("PreToolUse", &call, start()));
    let running = ingest(
        &mut engine,
        &from_claude("SubagentStart", &subagent, later(1)),
    );

    assert_eq!(count_of(&running, ActivityKind::Subagent), 1);
    assert_eq!(
        count_of(&running, ActivityKind::Tool),
        1,
        "the call is a call"
    );

    // The call hands back its handle; the subagent runs on.
    let after_call = ingest(&mut engine, &from_claude("PostToolUse", &call, later(2)));

    assert_eq!(kinds(&after_call), [ActivityKind::Subagent]);

    // The parent's turn ends while the subagent is still working.
    let after_stop = ingest(&mut engine, &from_claude("Stop", &session_only(), later(3)));

    assert_eq!(after_stop.phase, SessionPhase::WaitingForChildren);
    assert_eq!(kinds(&after_stop), [ActivityKind::Subagent]);

    let finished = ingest(
        &mut engine,
        &from_claude("SubagentStop", &subagent, later(60)),
    );

    assert_eq!(finished.activities, []);
    assert_eq!(finished.phase, SessionPhase::Completed);
}

#[test]
fn same_raw_session_id_from_different_sources_stays_separate() {
    let mut engine = SessionStateEngine::new();

    let claude = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "id_session",
            EventKind::SessionStarted,
            start(),
        ),
    );
    let codex = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Codex,
            "id_session",
            EventKind::SessionStarted,
            start(),
        ),
    );

    assert_eq!(engine.snapshots().len(), 2);
    assert_ne!(claude.id(), codex.id());
    assert_eq!(claude.source(), AgentSource::Claude);
    assert_eq!(codex.source(), AgentSource::Codex);
}

#[test]
fn rejects_an_unsupported_envelope_schema_version() {
    let mut engine = SessionStateEngine::new();
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "id_session",
        EventKind::SessionStarted,
        start(),
    );
    event.schema_version = EventEnvelope::CURRENT_SCHEMA_VERSION + 1;

    assert_eq!(
        engine.receive(&event),
        Err(EventIngestionError::UnsupportedSchemaVersion(
            EventEnvelope::CURRENT_SCHEMA_VERSION + 1
        ))
    );
}

#[test]
fn local_control_rejects_an_unsupported_schema_version() {
    let request = HookIngressRequest {
        schema_version: 0,
        ..HookIngressRequest::new(
            AgentSource::Codex,
            control::REVEAL_EXISTING_INSTANCE_EVENT,
            JsonValue::object([]),
        )
    };

    assert!(!control::is_reveal_existing_instance(&request));
}

#[test]
fn ingress_keeps_declared_claude_process_identity_outside_redacted_payload() {
    // What the hook is read as.
    {
        let mut request = HookIngressRequest::new(
            AgentSource::Claude,
            "UserPromptSubmit",
            payload(r#"{"session_id": "session-secret", "prompt": "private prompt"}"#),
        );
        request.agent_process_id = Some(4_242);

        let event = normalize_request(&request, start()).unwrap();

        assert_eq!(event.agent_process_id, Some(4_242));
    }

    // What the row makes of it.
    let mut request = HookIngressRequest::new(
        AgentSource::Claude,
        "UserPromptSubmit",
        payload(r#"{"session_id": "session-secret", "prompt": "private prompt"}"#),
    );
    request.agent_process_id = Some(4_242);

    let event = normalize_request(&request, start()).unwrap();
    let mut engine = SessionStateEngine::new();
    let snapshot = ingest(&mut engine, &event);

    assert_eq!(snapshot.agent_process_id, Some(4_242));
}

#[test]
fn closing_known_session_preserves_fact_that_its_agent_process_exited() {
    let mut engine = SessionStateEngine::new();
    let mut turn = EventEnvelope::new(
        AgentSource::Claude,
        "id_session",
        EventKind::TurnStarted,
        start(),
    );
    turn.agent_process_id = Some(4_242);
    let started = ingest(&mut engine, &turn);

    let closed = engine
        .mark_session_closed(started.id(), later(1))
        .expect("the session was known and not yet closed");

    assert_eq!(closed.phase, SessionPhase::SessionClosed);
    assert_eq!(closed.agent_process_id, Some(4_242));
    assert_eq!(closed.activities, []);
}

#[test]
fn removing_a_closed_session_removes_it_from_the_engine() {
    let mut engine = SessionStateEngine::new();
    let started = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "id_session",
            EventKind::SessionStarted,
            start(),
        ),
    );
    engine.mark_session_closed(started.id(), later(1));

    assert_eq!(
        engine
            .remove_session(started.id())
            .as_ref()
            .map(SessionSnapshot::id),
        Some(started.id())
    );
    assert_eq!(engine.snapshots(), &BTreeMap::new());
    assert_eq!(engine.remove_session(started.id()), None);
}

#[test]
fn session_start_reopens_a_closed_session_with_its_new_process_identity() {
    let mut engine = SessionStateEngine::new();
    let mut turn = EventEnvelope::new(
        AgentSource::Claude,
        "id_session",
        EventKind::TurnStarted,
        start(),
    );
    turn.agent_process_id = Some(4_242);
    let started = ingest(&mut engine, &turn);
    engine.mark_session_closed(started.id(), later(1));

    let mut restart = EventEnvelope::new(
        AgentSource::Claude,
        "id_session",
        EventKind::SessionStarted,
        later(2),
    );
    restart.mode = Some(SessionMode::Plan);
    restart.agent_process_id = Some(5_555);
    let reopened = ingest(&mut engine, &restart);

    assert_eq!(reopened.phase, SessionPhase::Idle);
    assert_eq!(reopened.mode, SessionMode::Plan);
    assert_eq!(reopened.activities, []);
    assert_eq!(reopened.agent_process_id, Some(5_555));
}

// MARK: - BackgroundWorkTests
//
// Work a session leaves running when its turn ends. The turn really is over — `completed` is
// the honest phase for it — but the session is not free: a command it started is still
// running, and its ending is what will wake the session for the next turn.

/// The list is a fact about the session, not about the call that happens to carry it, so it
/// reaches the snapshot whole and the row decides what to say about it.
#[test]
fn a_completed_session_remembers_what_is_still_running() {
    let mut engine = SessionStateEngine::new();

    let completed = ingest(
        &mut engine,
        &stop_reporting(
            vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Monitor],
            start(),
        ),
    );

    assert_eq!(completed.phase, SessionPhase::Completed, "the turn did end");
    assert_eq!(
        completed.background_work,
        Some(vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Monitor])
    );
}

/// The end of a turn is the only hook that carries the list, so silence must not be read as
/// an answer. Were it, the session's next event would quietly clear work that is still
/// running.
#[test]
fn an_event_that_says_nothing_leaves_the_known_work_alone() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &stop_reporting(vec![BackgroundWorkKind::Shell], start()),
    );

    let after_silent_event = ingest(&mut engine, &from_claude("Stop", &session_only(), later(1)));

    assert_eq!(
        after_silent_event.background_work,
        Some(vec![BackgroundWorkKind::Shell])
    );
}

/// The end of the background work is what wakes the session, so the next turn starting is the
/// moment the list stops being true. The same bound the reducer already uses to sweep a
/// background shell — in this project's own event log a session begins a turn within a second
/// of its background task reporting in.
///
/// Back to nothing reported, and not to an empty list: only the end of a turn ever states
/// what is running, and an empty list is a statement. Emptied here, the row read it as the
/// session saying nothing was running and stopped counting a shell started in that very turn.
#[test]
fn the_next_turn_clears_the_work_the_last_one_left() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &stop_reporting(vec![BackgroundWorkKind::Shell], start()),
    );

    let working = ingest(
        &mut engine,
        &from_claude("UserPromptSubmit", &session_only(), later(30)),
    );

    assert_eq!(working.background_work, None);
}

/// An end of a turn with an empty list is an answer, and the opposite one: the work has ended
/// and the session really has nothing left running.
#[test]
fn a_stop_with_nothing_running_clears_what_the_last_one_left() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &stop_reporting(vec![BackgroundWorkKind::Shell], start()),
    );

    let second = ingest(&mut engine, &stop_reporting(Vec::new(), later(60)));

    assert_eq!(second.background_work, Some(Vec::new()));
}

// MARK: - RateLimitTests

/// When the limited session's hooks are heard.
fn limit_start() -> Moment {
    moment(1_000)
}

/// One hook of the limited session, `seconds_later` after its start, through both redactions:
/// the sender's, and the one the app applies to whatever arrives.
///
/// `fields` is the JSON object the hook carries beside the session's identifier.
fn limit_hook(name: &str, fields: &str, seconds_later: u64) -> EventEnvelope {
    let JsonValue::Object(mut fields) = payload(fields) else {
        panic!("the fields of a hook are an object");
    };
    fields.insert(
        "session_id".to_owned(),
        JsonValue::string("limited-session"),
    );
    let captured = redact(name, &JsonValue::Object(fields)).unwrap();
    normalize_request(
        &HookIngressRequest::new(
            AgentSource::Claude,
            &captured.declared_event,
            captured.payload,
        ),
        limit_start().after(seconds(seconds_later)),
    )
    .unwrap()
}

const RATE_LIMIT: &str = r#"{"error": "rate_limit"}"#;

#[test]
fn rate_limit_arrives_as_inactivity_through_both_redactions() {
    // What the hook is read as.
    {
        let limited = received(
            "StopFailure",
            r#"{"session_id": "limited-session", "error": "rate_limit"}"#,
        );

        assert_eq!(limited.kind, EventKind::TurnRateLimited);
    }

    // What the row makes of it.
    let event = limit_hook("StopFailure", RATE_LIMIT, 0);

    let mut engine = SessionStateEngine::new();
    let snapshot = ingest(&mut engine, &event);

    assert_eq!(snapshot.phase, SessionPhase::RateLimited);
    assert!(snapshot.has_worked());
    assert_eq!(snapshot.phase.attention(), SessionAttention::Quiet);
    assert_eq!(
        SessionBlock::of(&snapshot, limit_start()),
        SessionBlock::Inactive
    );
}

#[test]
fn other_errors_and_malformed_reasons_remain_failures() {
    // What the hook is read as.
    {
        for reason in [
            r#""authentication_failed""#,
            r#""server_error""#,
            r#""billing_error""#,
            r#""unknown""#,
            r#""You've hit your limit""#,
            "null",
            "429",
            r#"{"error": "rate_limit"}"#,
        ] {
            let failed = received(
                "StopFailure",
                &format!(r#"{{"session_id": "limited-session", "error": {reason}}}"#),
            );
            assert_eq!(failed.kind, EventKind::TurnFailed, "{reason}");
        }
        assert_eq!(
            received("StopFailure", r#"{"session_id": "limited-session"}"#).kind,
            EventKind::TurnFailed
        );
        assert_eq!(
            event(
                AgentSource::Codex,
                "StopFailure",
                &payload(r#"{"session_id": "id_session", "error": "rate_limit"}"#)
            )
            .kind,
            EventKind::TurnFailed,
            "only Claude names a limit this way"
        );
    }

    // What the row makes of it.
    for reason in [
        r#""authentication_failed""#,
        r#""server_error""#,
        r#""billing_error""#,
        r#""unknown""#,
        r#""You've hit your limit""#,
        "null",
        "429",
        r#"{"error": "rate_limit"}"#,
    ] {
        let event = limit_hook("StopFailure", &format!(r#"{{"error": {reason}}}"#), 0);
        let mut engine = SessionStateEngine::new();
        assert_eq!(
            ingest(&mut engine, &event).phase,
            SessionPhase::Failed,
            "{reason}"
        );
    }
    let mut engine = SessionStateEngine::new();
    assert_eq!(
        ingest(&mut engine, &limit_hook("StopFailure", "{}", 0)).phase,
        SessionPhase::Failed
    );
}

#[test]
fn telemetry_does_not_clear_the_limit_but_a_new_prompt_does() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &limit_hook("UserPromptSubmit", "{}", 0));
    let limited = ingest(&mut engine, &limit_hook("StopFailure", RATE_LIMIT, 1));

    let updated = engine.apply_signals(
        &TranscriptSignals {
            context_input_tokens: Some(42_000),
            ..TranscriptSignals::default()
        },
        limited.id(),
    );
    assert_eq!(
        updated.map(|row| row.phase),
        Some(SessionPhase::RateLimited)
    );

    let resumed = ingest(&mut engine, &limit_hook("UserPromptSubmit", "{}", 3));
    assert_eq!(resumed.phase, SessionPhase::Executing);
    assert_eq!(
        SessionBlock::of(&resumed, resumed.last_observed_at),
        SessionBlock::Active
    );
}

#[test]
fn limit_clears_the_main_dialog_and_session_can_close() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &limit_hook("PermissionRequest", "{}", 0));

    let limited = ingest(&mut engine, &limit_hook("StopFailure", RATE_LIMIT, 1));
    assert_eq!(limited.phase, SessionPhase::RateLimited);
    assert_eq!(limited.unanswered_dialogs(), []);

    let closed = ingest(&mut engine, &limit_hook("SessionEnd", "{}", 2));
    assert_eq!(closed.phase, SessionPhase::SessionClosed);

    let late = ingest(&mut engine, &limit_hook("StopFailure", RATE_LIMIT, 3));
    assert_eq!(late.phase, SessionPhase::SessionClosed);
}

#[test]
fn limit_does_not_become_stale_while_waiting() {
    let mut engine = SessionStateEngine::new();
    let limited = ingest(&mut engine, &limit_hook("StopFailure", RATE_LIMIT, 0));

    assert_eq!(
        freshness::evaluate(
            &limited,
            limited.last_observed_at.after(seconds(3600)),
            DEFAULT_QUIET_AFTER,
            DEFAULT_STALE_AFTER,
        ),
        SessionFreshness::Current
    );
    assert!(silence::is_expected(&limited));
    assert_eq!(
        SessionAttentionCounts::of(&[limited]),
        SessionAttentionCounts {
            needs_person: 0,
            working: 0,
            done: 0,
            quiet: 1,
        }
    );
}

/// The half of the Swift case `reducer.rs` leaves to the session memory: a limit is not
/// remembered across a launch. The endings that clear it are held there, under the case's own
/// name.
#[test]
fn another_ending_or_loss_of_state_clears_the_limit_in_what_is_remembered() {
    let now = limit_start();
    let limited = reduce(
        claude_session(SessionPhase::Executing, now),
        SessionEvent::RateLimited {
            at: now.after(seconds(1)),
        },
    );

    let remembered = history::remembered(&limited, None);

    assert_eq!(remembered.rate_limit_reached_at, None);
    assert_eq!(remembered.phase, SessionPhase::Disconnected);
}
