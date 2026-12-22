//! Where a lifecycle fact in a Claude transcript may come from: only the record the agent
//! itself writes for it. Text that quotes such a record — an assistant explaining the marker, a
//! person pasting a notification — is text, and must never end a turn or a piece of work.
//!
//! The cases of `TranscriptLifecycleProvenanceTests` in the Swift package. Each record is built
//! as a value and serialised, the way the Swift cases build theirs with `JSONSerialization`, so
//! what is checked is the shape of the record and not one spelling of it.

mod support;

use agent_watch_core::transcript_reader;
use agent_watch_core::{
    ActivityKind, AgentSource, EventEnvelope, EventKind, Moment, SessionPhase, SessionStateEngine,
    TranscriptFact, label_for_raw_identifier,
};
use serde_json::{Map, Value, json};
use support::{ingest, moment, seconds};

const MARKER: &str = "[Request interrupted by user]";
const NOTIFICATION: &str = "<task-notification>\n<task-id>task-1</task-id>\n<tool-use-id>call-1</tool-use-id>\n<status>completed</status>\n</task-notification>";

fn now() -> Moment {
    moment(10_000)
}

/// The facts read from one record said by `role` with `content`, and nothing else in it.
fn read(role: &str, content: Value) -> Vec<TranscriptFact> {
    read_with(role, content, json!({}))
}

/// The same with `metadata`, the fields that sit beside the message in the record.
fn read_with(role: &str, content: Value, metadata: Value) -> Vec<TranscriptFact> {
    let Value::Object(mut record) = metadata else {
        panic!("the metadata of a record is an object");
    };
    let mut message = Map::new();
    message.insert("role".to_owned(), Value::from(role));
    message.insert("content".to_owned(), content);
    record.insert("type".to_owned(), Value::from(role));
    record.insert("message".to_owned(), Value::Object(message));
    let mut bytes = serde_json::to_vec(&record).expect("a record of strings and objects");
    bytes.push(b'\n');
    transcript_reader::read(&bytes, AgentSource::Claude, now())
        .expect("an increment of one short line")
        .facts
}

/// The metadata Claude Code puts on the record of an interrupted turn.
fn interrupted() -> Value {
    json!({"interruptedMessageId": "message-1"})
}

/// The metadata Claude Code puts on a notification that background work has ended.
fn task_notification() -> Value {
    json!({"promptSource": "system", "origin": {"kind": "task-notification"}})
}

fn text_parts<const N: usize>(texts: [&str; N]) -> Value {
    Value::Array(
        texts
            .into_iter()
            .map(|text| json!({"type": "text", "text": text}))
            .collect(),
    )
}

#[test]
fn assistant_explanations_and_user_quotations_never_become_lifecycle_facts() {
    for role in ["assistant", "user"] {
        for text in [
            MARKER.to_owned(),
            format!("{MARKER} is the diagnostic string."),
            format!("Quoted: {MARKER}"),
            NOTIFICATION.to_owned(),
        ] {
            let facts = read(role, text_parts([&text]));
            assert_eq!(facts, [], "{role}: {text}");
            assert_eq!(read(role, Value::from(text.as_str())), []);
        }
    }
}

/// Claude Code writes a launch in the background into the result of the call, with the identifier
/// the subagent's own hooks carry. A subagent the turn waits for has no `isAsync`, and one that a
/// subagent launched is not the session's. Measured on Claude Code 2.1.354.
#[test]
fn a_launch_in_the_background_names_the_subagent_its_hooks_name() {
    let result = |metadata| {
        read_with(
            "user",
            json!([{"type": "tool_result", "tool_use_id": "call-1", "content": "launched"}]),
            metadata,
        )
    };
    let returned = TranscriptFact::CallReturned {
        activity_id: label_for_raw_identifier("call-1"),
        at: now(),
    };
    let launch = json!({"isAsync": true, "status": "async_launched", "agentId": "agent-1"});

    // The second is a finished subagent sent a message: it starts again in the background.
    for metadata in [
        json!({"toolUseResult": launch}),
        json!({"toolUseResult": {"success": true, "resumedAgentId": "agent-1"}}),
    ] {
        assert_eq!(
            result(metadata),
            [
                returned.clone(),
                TranscriptFact::CallStarted {
                    activity_id: label_for_raw_identifier("agent-1"),
                    kind: ActivityKind::Subagent,
                    at: now(),
                }
            ]
        );
    }
    for metadata in [
        json!({"toolUseResult": launch, "isSidechain": true}),
        json!({"toolUseResult": {"agentId": "agent-1", "status": "completed"}}),
        json!({"toolUseResult": {"isAsync": true, "agentId": ""}}),
        json!({"toolUseResult": {"resumedAgentId": "agent-1"}, "isSidechain": true}),
        json!({"toolUseResult": "launched"}),
    ] {
        assert_eq!(result(metadata), std::slice::from_ref(&returned));
    }
}

#[test]
fn an_interruption_requires_the_exact_service_record() {
    for text in [MARKER, "[Request interrupted by user for tool use]"] {
        assert_eq!(
            read_with("user", text_parts([text]), interrupted()),
            [TranscriptFact::TurnInterrupted { at: now() }]
        );
    }
    for text in [
        format!("{MARKER} quoted"),
        format!("> {MARKER}"),
        "[Request interrupted by user unexpectedly]".to_owned(),
    ] {
        assert_eq!(read_with("user", text_parts([&text]), interrupted()), []);
    }
    assert_eq!(
        read_with("assistant", text_parts([MARKER]), interrupted()),
        []
    );
    assert_eq!(
        read_with("user", text_parts([MARKER, "Explanation"]), interrupted()),
        []
    );
}

/// Claude Code 2.1.354 names no message when a person refuses a permission question with Escape;
/// the record says only that Claude Code itself wrote it. Measured on Claude Code 2.1.354.
#[test]
fn a_refused_question_interrupts_the_turn_by_the_harness_record() {
    let refused = || json!({"rowSource": "harness"});
    let marker = "[Request interrupted by user for tool use]";
    assert_eq!(
        read_with("user", text_parts([marker]), refused()),
        [TranscriptFact::TurnInterrupted { at: now() }]
    );
    assert_eq!(
        read_with("user", text_parts([&format!("{marker} quoted")]), refused()),
        []
    );
    for typed in [
        json!({"promptSource": "typed"}),
        json!({"rowSource": "local", "promptSource": "sdk"}),
        json!({"rowSource": ""}),
    ] {
        assert_eq!(read_with("user", text_parts([marker]), typed), []);
    }
}

/// The end of what `NOTIFICATION` names: the call, and the task, which is a subagent's own name.
fn ended() -> [TranscriptFact; 2] {
    ["call-1", "task-1"].map(|raw| TranscriptFact::WorkEnded {
        activity_id: label_for_raw_identifier(raw),
        at: now(),
    })
}

/// A task that ends while the agent works is told to the running turn, in an attachment. Measured
/// on Claude Code 2.1.354.
#[test]
fn a_task_notification_handed_to_the_running_turn_ends_the_work_too() {
    let read = |attachment: Value, is_sidechain: bool| {
        let record = json!({
            "type": "attachment", "isSidechain": is_sidechain, "attachment": attachment
        });
        let mut bytes = serde_json::to_vec(&record).expect("a record of strings and objects");
        bytes.push(b'\n');
        transcript_reader::read(&bytes, AgentSource::Claude, now())
            .expect("an increment of one short line")
            .facts
    };
    let queued = |kind: &str, prompt: &str| json!({"type": "queued_command", "prompt": prompt, "origin": {"kind": kind}});
    assert_eq!(
        read(queued("task-notification", NOTIFICATION), false),
        ended()
    );
    // Work that did not finish may name no call.
    let stopped = NOTIFICATION
        .replace("completed", "stopped")
        .replace("<tool-use-id>call-1</tool-use-id>\n", "");
    assert_eq!(
        read(queued("task-notification", &stopped), false),
        ended()[1..]
    );
    assert_eq!(read(queued("human", NOTIFICATION), false), []);
    assert_eq!(read(queued("task-notification", NOTIFICATION), true), []);
    assert_eq!(
        read(
            queued(
                "task-notification",
                &NOTIFICATION.replace("completed", "running")
            ),
            false
        ),
        []
    );
}

#[test]
fn only_a_system_task_notification_can_end_background_work() {
    assert_eq!(
        read_with("user", Value::from(NOTIFICATION), task_notification()),
        ended()
    );
    assert_eq!(
        read_with("assistant", Value::from(NOTIFICATION), task_notification()),
        []
    );
    assert_eq!(
        read_with(
            "user",
            Value::from(NOTIFICATION),
            json!({"promptSource": "system"})
        ),
        []
    );
    assert_eq!(
        read_with(
            "user",
            Value::from(NOTIFICATION),
            json!({"origin": {"kind": "task-notification"}})
        ),
        []
    );
    assert_eq!(
        read_with(
            "user",
            Value::from(format!("Example: {NOTIFICATION}")),
            task_notification()
        ),
        []
    );
    assert_eq!(
        read_with(
            "user",
            Value::from(NOTIFICATION.replace("completed", "running")),
            task_notification()
        ),
        []
    );
}

#[test]
fn an_assistant_explanation_leaves_the_live_session_working() {
    let mut engine = SessionStateEngine::new();
    let snapshot = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "session",
            EventKind::TurnStarted,
            now(),
        ),
    );
    for fact in read(
        "assistant",
        text_parts([&format!("{MARKER} is the diagnostic string.")]),
    ) {
        engine.apply_fact(&fact, snapshot.id());
    }
    assert_eq!(
        engine.snapshot(snapshot.id()).map(|row| row.phase),
        Some(SessionPhase::Executing)
    );
}

#[test]
fn a_failed_background_launch_ends_through_the_transcript_without_a_failure_hook() {
    let mut engine = SessionStateEngine::new();
    let session = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "session",
            EventKind::TurnStarted,
            now(),
        ),
    );
    let call_id = label_for_raw_identifier("call-1");
    let mut launched = EventEnvelope::new(
        AgentSource::Claude,
        "session",
        EventKind::ActivityStarted,
        now(),
    );
    launched.activity_id = Some(call_id.clone());
    launched.activity_kind = Some(ActivityKind::Shell);
    launched.activity_outlives_turn = true;
    launched.activity_outlives_its_call = true;
    ingest(&mut engine, &launched);
    let facts = read(
        "user",
        json!([{"type": "tool_result", "tool_use_id": "call-1", "is_error": true}]),
    );
    assert_eq!(
        facts,
        [TranscriptFact::CallFailed {
            activity_id: call_id,
            at: now(),
        }]
    );
    for fact in &facts {
        engine.apply_fact(fact, session.id());
    }
    let stopped = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "session",
            EventKind::TurnCompleted,
            now().after(seconds(1)),
        ),
    );
    assert_eq!(stopped.activities, []);
    assert_eq!(stopped.phase, SessionPhase::Completed);
}
