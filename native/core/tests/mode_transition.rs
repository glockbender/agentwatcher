//! What the mode a hook states does to the session it reaches: every hook that names one
//! moves a running session, a hook that names none leaves the mode alone, and neither answers
//! a call it is not about nor reopens a closed session.
//!
//! The cases of `HookModeTransitionTests` on the Swift side, under the same names. Each hook
//! goes the way a request off the channel does, redaction included.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::{
    AgentSource, EventEnvelope, HookIngressRequest, JsonValue, Moment, SessionMode, SessionPhase,
    SessionStateEngine, UserInputRequestKind, normalize_request,
};
use support::{ingest, moment};

fn now() -> Moment {
    moment(10_000)
}

/// The event a Claude hook about the call `call` reports, stating `mode` or no mode at all.
fn hook(declared_event: &str, mode: Option<&str>) -> EventEnvelope {
    hook_about("call", declared_event, mode)
}

fn hook_about(activity_id: &str, declared_event: &str, mode: Option<&str>) -> EventEnvelope {
    let mut fields = BTreeMap::from([
        ("session_id".to_owned(), JsonValue::string("session")),
        ("tool_use_id".to_owned(), JsonValue::string(activity_id)),
        ("tool_name".to_owned(), JsonValue::string("Bash")),
    ]);
    if let Some(mode) = mode {
        fields.insert("permission_mode".to_owned(), JsonValue::string(mode));
    }
    normalize_request(
        &HookIngressRequest::new(
            AgentSource::Claude,
            declared_event,
            JsonValue::Object(fields),
        ),
        now(),
    )
    .unwrap()
}

#[test]
fn every_explicit_hook_mode_reaches_the_running_session() {
    let mut engine = SessionStateEngine::new();
    assert_eq!(
        ingest(&mut engine, &hook("UserPromptSubmit", Some("plan"))).phase,
        SessionPhase::Planning
    );

    let standard = ingest(&mut engine, &hook("PreToolUse", Some("default")));
    assert_eq!(standard.mode, SessionMode::Standard);
    assert_eq!(standard.phase, SessionPhase::Executing);

    let planning = ingest(&mut engine, &hook("PreToolUse", Some("plan")));
    assert_eq!(planning.mode, SessionMode::Plan);
    assert_eq!(planning.phase, SessionPhase::Planning);

    let unstated = ingest(&mut engine, &hook("PostToolUse", None));
    assert_eq!(unstated.mode, SessionMode::Plan);
    assert_eq!(unstated.phase, SessionPhase::Planning);
}

/// The two kinds that state the mode themselves, each with its own rule. The engine skips
/// its own mode step for exactly these two, so what they do with a missing mode is the whole
/// of the answer.
#[test]
fn a_start_without_a_mode_forgets_the_old_one_and_a_turn_without_a_mode_keeps_it() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", Some("plan")));

    let started = ingest(&mut engine, &hook("SessionStart", None));
    assert_eq!(
        started.mode,
        SessionMode::Unknown,
        "a start is a new session, and nobody has said"
    );

    ingest(&mut engine, &hook("UserPromptSubmit", Some("plan")));
    let turned = ingest(&mut engine, &hook("UserPromptSubmit", None));
    assert_eq!(
        turned.mode,
        SessionMode::Plan,
        "a turn keeps what the session already knows"
    );
    assert_eq!(turned.phase, SessionPhase::Planning);
}

#[test]
fn mode_changes_while_waiting_without_answering_the_wrong_call() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", Some("plan")));
    ingest(&mut engine, &hook_about("awaited", "PreToolUse", None));
    ingest(
        &mut engine,
        &hook_about("awaited", "PermissionRequest", None),
    );

    let waiting = ingest(
        &mut engine,
        &hook_about("unrelated", "PostToolUse", Some("default")),
    );
    assert_eq!(waiting.mode, SessionMode::Standard);
    assert_eq!(waiting.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        waiting.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );

    let answered = ingest(&mut engine, &hook_about("awaited", "PostToolUse", None));
    assert_eq!(answered.mode, SessionMode::Standard);
    assert_eq!(answered.phase, SessionPhase::Executing);
}

#[test]
fn a_late_mode_does_not_reopen_a_closed_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", Some("plan")));
    ingest(&mut engine, &hook("SessionEnd", None));
    let late = ingest(&mut engine, &hook("PreToolUse", Some("default")));
    assert_eq!(late.phase, SessionPhase::SessionClosed);
    assert_eq!(late.mode, SessionMode::Plan);
}
