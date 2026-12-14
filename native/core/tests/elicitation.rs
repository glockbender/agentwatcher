//! An MCP server asking the person something, from the raw hooks to the row's phase.
//!
//! The order is the one Claude Code 2.1.293 sends for a server whose tool asks a question:
//! `PreToolUse` for the server's tool, `Elicitation`, `ElicitationResult`, then the tool's own
//! `PostToolUse`. Before the two hooks were asked for, the row read `working` with a wrench
//! for the whole time the person was being asked.
//!
//! The cases of `ElicitationTests` on the Swift side, under the same names.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::{
    ActivityKind, AgentSource, EventEnvelope, HookIngressRequest, JsonValue, Moment, SessionPhase,
    SessionSnapshot, SessionStateEngine, UserInputRequestKind, normalize_request,
};
use support::{ingest, moment};

fn start() -> Moment {
    moment(3_000)
}

/// One hook of the session, fired from inside `agent_id` when one is named.
///
/// Through the ingress, so the payload goes through the redaction the channel applies.
fn hook_from(event: &str, agent_id: Option<&str>) -> EventEnvelope {
    received(event, agent_id, None)
}

/// A hook of the main thread.
fn hook(event: &str) -> EventEnvelope {
    hook_from(event, None)
}

/// A hook about one call: its identifier and the tool it calls.
fn call_hook(event: &str, agent_id: Option<&str>, tool_use_id: &str, tool: &str) -> EventEnvelope {
    received(event, agent_id, Some((tool_use_id, tool)))
}

fn received(event: &str, agent_id: Option<&str>, call: Option<(&str, &str)>) -> EventEnvelope {
    let mut payload = BTreeMap::from([("session_id".to_owned(), JsonValue::string("session"))]);
    if let Some(agent_id) = agent_id {
        payload.insert("agent_id".to_owned(), JsonValue::string(agent_id));
    }
    if let Some((tool_use_id, tool)) = call {
        payload.insert("tool_use_id".to_owned(), JsonValue::string(tool_use_id));
        payload.insert("tool_name".to_owned(), JsonValue::string(tool));
    }
    normalize_request(
        &HookIngressRequest::new(AgentSource::Claude, event, JsonValue::Object(payload)),
        start(),
    )
    .unwrap()
}

fn kinds(row: &SessionSnapshot) -> Vec<ActivityKind> {
    row.activities
        .iter()
        .map(|activity| activity.kind)
        .collect()
}

#[test]
fn the_row_waits_for_the_person_while_an_mcp_server_asks() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit"));
    ingest(
        &mut engine,
        &call_hook("PreToolUse", None, "mcp-call", "mcp__probe__ask"),
    );

    let asked = ingest(&mut engine, &hook("Elicitation"));
    assert_eq!(asked.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        asked.user_input_request_kind(),
        Some(UserInputRequestKind::Elicitation)
    );
    assert_eq!(
        kinds(&asked),
        [ActivityKind::Tool],
        "the question is not a call of its own"
    );

    let answered = ingest(&mut engine, &hook("ElicitationResult"));
    assert_eq!(
        answered.phase,
        SessionPhase::Executing,
        "the server's tool runs on with the answer"
    );
    assert!(!answered.is_awaiting_answer());
    assert_eq!(kinds(&answered), [ActivityKind::Tool]);

    let returned = ingest(
        &mut engine,
        &call_hook("PostToolUse", None, "mcp-call", "mcp__probe__ask"),
    );
    assert_eq!(returned.activities, []);
}

/// The answer names no agent and no call, so it must end the server's question and nothing
/// else: a subagent's permission dialog open at the same time is still on screen.
#[test]
fn the_servers_answer_leaves_a_subagents_dialog_open() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit"));
    ingest(&mut engine, &hook_from("SubagentStart", Some("reviewer")));
    ingest(
        &mut engine,
        &call_hook("PreToolUse", Some("reviewer"), "reviewer-bash", "Bash"),
    );
    ingest(
        &mut engine,
        &hook_from("PermissionRequest", Some("reviewer")),
    );
    ingest(
        &mut engine,
        &call_hook("PreToolUse", None, "mcp-call", "mcp__probe__ask"),
    );
    ingest(&mut engine, &hook("Elicitation"));

    let answered = ingest(&mut engine, &hook("ElicitationResult"));

    assert_eq!(answered.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        answered.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );
    assert_eq!(answered.unanswered_dialogs().len(), 1);
    assert!(
        answered
            .unanswered_dialogs()
            .first()
            .is_some_and(|dialog| dialog.agent_id.is_some()),
        "the one left is the subagent's"
    );
}

/// Another hook can answer the question for the person, and then Claude Code sends no
/// `ElicitationResult` — read in its code, 2.1.293. The end of the turn still ends the wait.
#[test]
fn a_question_nothing_reports_answered_ends_with_the_turn() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit"));
    ingest(
        &mut engine,
        &call_hook("PreToolUse", None, "mcp-call", "mcp__probe__ask"),
    );
    ingest(&mut engine, &hook("Elicitation"));

    let ended = ingest(&mut engine, &hook("Stop"));

    assert_eq!(ended.phase, SessionPhase::Completed);
    assert!(!ended.is_awaiting_answer());
}
