//! A permission dialog that belongs to a subagent, from the raw hooks to the row's phase.
//!
//! The reducer is covered on its own in `reducer.rs`; what this file adds is the path between
//! — that `agent_id` survives redaction, reaches the activity as its parent, and so lets the
//! wait tell one agent's events from another's. The sequence is the one recorded on the
//! evening the row was wrong.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::{
    AgentSource, EventEnvelope, HookIngressRequest, JsonValue, Moment, SessionPhase,
    SessionStateEngine, UserInputRequestKind, normalize_request,
};
use support::{ingest, moment};

fn start() -> Moment {
    moment(3_000)
}

/// A hook about a `Bash` call, or about no call at all when `tool_use_id` is `None`.
fn hook(event: &str, agent_id: Option<&str>, tool_use_id: Option<&str>) -> EventEnvelope {
    hook_about_tool(event, agent_id, tool_use_id, "Bash")
}

/// Through the ingress, so `agent_id` goes through the redaction the socket applies.
fn hook_about_tool(
    event: &str,
    agent_id: Option<&str>,
    tool_use_id: Option<&str>,
    tool: &str,
) -> EventEnvelope {
    let mut payload = BTreeMap::from([
        ("session_id".to_owned(), JsonValue::string("session")),
        ("permission_mode".to_owned(), JsonValue::string("default")),
    ]);
    if let Some(agent_id) = agent_id {
        payload.insert("agent_id".to_owned(), JsonValue::string(agent_id));
    }
    if let Some(tool_use_id) = tool_use_id {
        payload.insert("tool_use_id".to_owned(), JsonValue::string(tool_use_id));
        payload.insert("tool_name".to_owned(), JsonValue::string(tool));
    }
    normalize_request(
        &HookIngressRequest::new(AgentSource::Claude, event, JsonValue::Object(payload)),
        start(),
    )
    .expect("a hook this app handles")
}

/// The same hook, heard once a person had the time to answer: a call the agent sent together
/// with the one it asks about comes at once and is no answer (`dialog_on_screen.rs`).
fn hook_after_an_answer(
    event: &str,
    agent_id: Option<&str>,
    tool_use_id: Option<&str>,
) -> EventEnvelope {
    EventEnvelope {
        observed_at: moment(3_005),
        ..hook(event, agent_id, tool_use_id)
    }
}

#[test]
fn a_subagents_dialog_survives_everything_the_rest_of_the_session_does() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-b"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-a"), Some("a-bash")),
    );

    let asked = ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );
    assert_eq!(asked.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        asked.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );

    let elsewhere = ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-b"), Some("b-bash")),
    );
    assert_eq!(
        elsewhere.phase,
        SessionPhase::WaitingForUser,
        "the other subagent's call is not an answer to this dialog"
    );

    let main_turn_ended = ingest(&mut engine, &hook("Stop", None, None));
    assert_eq!(
        main_turn_ended.phase,
        SessionPhase::WaitingForUser,
        "`Stop` belongs to the main thread"
    );

    let next_prompt = ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    assert_eq!(
        next_prompt.phase,
        SessionPhase::WaitingForUser,
        "so does the next prompt"
    );

    let answered = ingest(
        &mut engine,
        &hook("PostToolUse", Some("reviewer-a"), Some("a-bash")),
    );
    assert_eq!(
        answered.phase,
        SessionPhase::Executing,
        "the call the dialog was about has run"
    );
    assert!(!answered.is_awaiting_answer());
}

/// Two subagents asking at once, which Claude Code allows: Claude Code 2.1.272 delivered two
/// `PermissionRequest` hooks a second apart with neither of them answered. Answering one of
/// them leaves the other still on screen, so the session is still waiting for its person.
#[test]
fn one_answer_does_not_end_a_second_subagents_dialog() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-b"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-a"), Some("a-bash")),
    );
    ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-b"), Some("b-bash")),
    );
    ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-b"), None),
    );

    let one_answered = ingest(
        &mut engine,
        &hook("PostToolUse", Some("reviewer-b"), Some("b-bash")),
    );

    assert_eq!(
        one_answered.phase,
        SessionPhase::WaitingForUser,
        "the first subagent's dialog is still unanswered"
    );
}

/// The row names one question, and once that one is answered it has to name the next.
///
/// Two dialogs of different kinds is the case that shows it: an approval answered while
/// a choice is still on screen used to leave the row reading "approval needed", which is
/// the wrong instruction to give a person.
#[test]
fn the_row_names_whichever_question_is_still_open() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-b"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-a"), Some("a-bash")),
    );
    ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );

    let both = ingest(
        &mut engine,
        &hook_about_tool(
            "PreToolUse",
            Some("reviewer-b"),
            Some("b-question"),
            "AskUserQuestion",
        ),
    );
    assert_eq!(
        both.user_input_request_kind(),
        Some(UserInputRequestKind::Approval),
        "the oldest question is the one the row names, and a new one does not push it aside"
    );

    let approval_answered = ingest(
        &mut engine,
        &hook("PostToolUse", Some("reviewer-a"), Some("a-bash")),
    );

    assert_eq!(approval_answered.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        approval_answered.user_input_request_kind(),
        Some(UserInputRequestKind::Selection),
        "the choice is what is left"
    );
}

/// The mirror of the test above, and the one that makes it mean anything: the *asked*
/// agent issuing a new call does end the wait, because it could only have been issued
/// after an answer. Without it, a rule that simply never let a start end a subagent's
/// wait would pass the test above just as well.
#[test]
fn the_asked_subagents_own_next_call_does_end_its_wait() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-a"), Some("a-bash")),
    );
    ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );

    let resumed = ingest(
        &mut engine,
        &hook_after_an_answer("PreToolUse", Some("reviewer-a"), Some("a-next")),
    );

    assert_eq!(
        resumed.phase,
        SessionPhase::Executing,
        "the agent that was asked has gone on working"
    );
    assert!(!resumed.is_awaiting_answer());
}

/// The degraded path, and the same bug hiding on it. With no awaited call recorded, any
/// ending has to be taken as the answer — a rule written for the main thread, where
/// there is only one agent whose endings could arrive. For a subagent's dialog it hands
/// the answer back to whichever other subagent finished next.
///
/// A dialog reaches this state whenever the call's own `PreToolUse` never arrived: hooks
/// are fail-open, so the app being down for a moment is a designed-for condition.
#[test]
fn a_subagents_dialog_with_no_known_call_is_still_not_answered_by_another_agent() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-b"), None),
    );
    // No `PreToolUse` for the call being asked about — that is the whole point.
    let asked = ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );
    assert_eq!(
        asked
            .unanswered_dialogs()
            .first()
            .and_then(|dialog| dialog.activity_id.as_deref()),
        None,
        "nothing was heard about the call itself"
    );

    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-b"), Some("b-bash")),
    );
    let elsewhere = ingest(
        &mut engine,
        &hook("PostToolUse", Some("reviewer-b"), Some("b-bash")),
    );

    assert_eq!(
        elsewhere.phase,
        SessionPhase::WaitingForUser,
        "another agent's call finishing answers nothing"
    );

    let stopped = ingest(&mut engine, &hook("SubagentStop", Some("reviewer-a"), None));
    assert_ne!(
        stopped.phase,
        SessionPhase::WaitingForUser,
        "its own end still releases it"
    );
}

/// The main thread's own dialog keeps behaving as it always did — which is what makes
/// this change safe for Codex, whose hooks never carry an agent at all.
#[test]
fn the_main_threads_own_dialog_still_ends_at_the_next_call() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(&mut engine, &hook("PreToolUse", None, Some("main-bash")));

    let asked = ingest(&mut engine, &hook("PermissionRequest", None, None));
    assert_eq!(asked.phase, SessionPhase::WaitingForUser);

    let next = ingest(
        &mut engine,
        &hook_after_an_answer("PreToolUse", None, Some("main-next")),
    );
    assert_eq!(next.phase, SessionPhase::Executing);
    assert!(!next.is_awaiting_answer());
}

/// A dialog dismissed rather than answered leaves no ending for the call it was about.
/// The subagent's own end is what releases it — and until this change there was nothing
/// left to, because the main thread's events no longer speak for a child.
#[test]
fn a_subagent_ending_releases_its_own_unanswered_dialog() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("UserPromptSubmit", None, None));
    ingest(
        &mut engine,
        &hook("SubagentStart", Some("reviewer-a"), None),
    );
    ingest(
        &mut engine,
        &hook("PreToolUse", Some("reviewer-a"), Some("a-bash")),
    );
    ingest(
        &mut engine,
        &hook("PermissionRequest", Some("reviewer-a"), None),
    );

    let stopped = ingest(&mut engine, &hook("SubagentStop", Some("reviewer-a"), None));

    assert_ne!(stopped.phase, SessionPhase::WaitingForUser);
    assert!(!stopped.is_awaiting_answer());
}
