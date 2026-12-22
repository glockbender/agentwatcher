//! A dialog is on screen until the person answers, whatever the calls beside it do (ADR-0066).
//!
//! Claude Code runs the calls of one message side by side, so while it asks about one of them
//! another starts or ends. Neither is an answer; what tells is the record Claude Code keeps of
//! its own process and, before that could be read, how soon the call came.

mod support;

use std::time::Duration;

use agent_watch_core::process::{ClaudeSessionState, ClaudeSessionStatus};
use agent_watch_core::{
    AgentSource, JsonValue, Moment, RedactedRequest, SessionFacts, SessionPhase,
    SessionStateEngine, TranscriptFact, label_for_raw_identifier, normalize_request,
};
use support::moment;

const ROW: &str = "claude:";

fn at(milliseconds: u64) -> Moment {
    moment(3_000).after(Duration::from_millis(milliseconds))
}

/// One hook of the session's main thread, through the ingress.
fn hear(engine: &mut SessionStateEngine, milliseconds: u64, event: &str, call: Option<&str>) {
    hear_about(engine, milliseconds, event, "Bash", call);
}

fn hear_about(
    engine: &mut SessionStateEngine,
    milliseconds: u64,
    event: &str,
    tool: &str,
    call: Option<&str>,
) {
    let mut payload = serde_json::json!({ "session_id": "session", "tool_name": tool });
    if let Some(call) = call {
        payload["tool_use_id"] = call.into();
    }
    let payload: JsonValue = serde_json::from_value(payload).expect("a payload");
    let sent = RedactedRequest::make(
        AgentSource::Claude,
        event,
        &payload,
        SessionFacts::default(),
    )
    .expect("a hook the sender sends");
    let event =
        normalize_request(sent.request(), at(milliseconds)).expect("a hook this app handles");
    engine.receive(&event).expect("an event the engine takes");
}

fn row_id(engine: &SessionStateEngine) -> String {
    let id = engine.snapshots().keys().next().expect("one row");
    assert!(id.starts_with(ROW));
    id.clone()
}

/// What Claude Code's record says, in force since `milliseconds`.
fn record(engine: &mut SessionStateEngine, state: ClaudeSessionState, milliseconds: u64) {
    let status = ClaudeSessionStatus {
        state,
        updated_at: at(milliseconds),
    };
    engine.apply_status(status, &row_id(engine));
}

fn returned(engine: &mut SessionStateEngine, call: &str, milliseconds: u64) {
    let fact = TranscriptFact::CallReturned {
        activity_id: label_for_raw_identifier(call),
        at: at(milliseconds),
    };
    engine.apply_fact(&fact, &row_id(engine));
}

fn phase(engine: &SessionStateEngine) -> SessionPhase {
    engine.snapshot(&row_id(engine)).expect("the row").phase
}

/// A turn that asks about its call `asked` a second after it began.
fn asking() -> SessionStateEngine {
    let mut engine = SessionStateEngine::new();
    hear(&mut engine, 0, "UserPromptSubmit", None);
    hear(&mut engine, 900, "PreToolUse", Some("asked"));
    hear(&mut engine, 1_000, "PermissionRequest", None);
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
    engine
}

/// The order of `Fixtures/Recorded/permission-beside-a-search.jsonl`.
#[test]
fn a_call_sent_together_with_the_asked_one_is_not_an_answer() {
    let mut engine = asking();
    hear(&mut engine, 1_015, "PreToolUse", Some("beside"));
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
    let row = engine.snapshot(&row_id(&engine)).unwrap();
    assert_eq!(row.activities.len(), 2, "the call itself is counted");
    assert_eq!(row.unanswered_dialogs().len(), 1);
}

/// A call with a long input is sent together too, and starts whole seconds later.
#[test]
fn a_later_call_is_not_an_answer_while_the_record_says_waiting() {
    let mut engine = asking();
    record(&mut engine, ClaudeSessionState::Waiting, 1_020);
    hear(&mut engine, 9_000, "PreToolUse", Some("beside"));
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
}

/// With no record to ask, a call that comes later is an answer, as it has always been.
#[test]
fn with_no_record_a_later_call_is_the_answer() {
    let mut engine = asking();
    hear(&mut engine, 2_000, "PreToolUse", Some("next"));
    assert_eq!(phase(&engine), SessionPhase::Executing);
}

/// A permission request names no call and is taken to be about the last one. Asked about the
/// first of two, the end of the second used to end the wait with the dialog open.
#[test]
fn the_end_of_another_call_is_not_an_answer_while_the_record_says_waiting() {
    let mut engine = SessionStateEngine::new();
    hear(&mut engine, 0, "UserPromptSubmit", None);
    hear(&mut engine, 900, "PreToolUse", Some("asked"));
    hear(&mut engine, 910, "PreToolUse", Some("beside"));
    hear(&mut engine, 1_000, "PermissionRequest", None);
    record(&mut engine, ClaudeSessionState::Waiting, 1_020);
    returned(&mut engine, "beside", 3_000);
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
    let row = engine.snapshot(&row_id(&engine)).unwrap();
    assert_eq!(row.activities.len(), 1, "the call that ended is gone");
}

/// The answer is older than what the row has heard from other calls since, and still an answer:
/// the record was seen waiting on this very dialog.
#[test]
fn the_answer_counts_however_much_the_row_has_heard_since() {
    let mut engine = asking();
    record(&mut engine, ClaudeSessionState::Waiting, 1_020);
    hear(&mut engine, 5_100, "PreToolUse", Some("beside"));
    record(&mut engine, ClaudeSessionState::Busy, 5_000);
    assert_eq!(phase(&engine), SessionPhase::Executing);
}

/// What the record said of one dialog is nothing about the next.
#[test]
fn the_answer_to_one_dialog_is_not_the_answer_to_the_next() {
    let mut engine = asking();
    record(&mut engine, ClaudeSessionState::Waiting, 1_020);
    hear(&mut engine, 6_000, "PermissionRequest", None);
    record(&mut engine, ClaudeSessionState::Busy, 5_000);
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
}

/// The end of the turn is the main thread's own word, and needs no record.
#[test]
fn the_end_of_the_turn_ends_the_wait_whatever_the_record_says() {
    let mut engine = asking();
    record(&mut engine, ClaudeSessionState::Waiting, 1_020);
    hear(&mut engine, 6_000, "Stop", None);
    assert_eq!(phase(&engine), SessionPhase::Completed);
}

/// Claude tells of its own question twice within milliseconds. A record read between the two says
/// `waiting` once, and the watch does not repeat it.
#[test]
fn a_question_told_twice_keeps_what_the_record_said_between() {
    let mut engine = SessionStateEngine::new();
    hear(&mut engine, 0, "UserPromptSubmit", None);
    let question = "AskUserQuestion";
    hear_about(&mut engine, 1_000, "PreToolUse", question, Some("asked"));
    record(&mut engine, ClaudeSessionState::Waiting, 1_010);
    hear_about(&mut engine, 1_030, "PermissionRequest", question, None);
    hear(&mut engine, 6_000, "PreToolUse", Some("beside"));
    assert_eq!(phase(&engine), SessionPhase::WaitingForUser);
}
