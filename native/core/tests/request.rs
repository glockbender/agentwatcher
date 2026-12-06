//! The request a sender builds from one hook: what is lifted out of the payload before the
//! redaction closes over it, and what the machine adds beside it.
//!
//! The cases are the ones `BackgroundWorkReportTests` and the sender half of
//! `UnixSocketIngressTests` hold on the Swift side, without the socket between: what arrives is
//! read back out of the message a sender would write.

use agent_watch_core::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, JsonValue, RedactedRequest,
    SessionClientKind, SessionDescription, SessionFacts, background_work, label_for_raw_identifier,
    redact,
};

fn payload(json: &str) -> JsonValue {
    serde_json::from_str(json).unwrap()
}

/// The request as the app would read it off the socket.
fn received(request: &RedactedRequest) -> HookIngressRequest {
    HookIngressRequest::from_message(&request.to_message().unwrap()).unwrap()
}

fn field<'a>(request: &'a HookIngressRequest, name: &str) -> Option<&'a JsonValue> {
    request.payload.as_object().unwrap().get(name)
}

#[test]
fn stop_reports_the_kind_of_each_task_still_running() {
    let payload = payload(
        r#"{"session_id": "s1", "hook_event_name": "Stop", "background_tasks": [
            {"id": "b2x71w2yx", "type": "shell", "status": "running",
             "description": "Wait for the review round to finish",
             "command": "python3 review.py --mr 67 wait"}]}"#,
    );

    assert_eq!(
        background_work(&payload),
        Some(vec![BackgroundWorkKind::Shell])
    );
}

#[test]
fn an_empty_array_is_reported_as_no_background_work() {
    assert_eq!(
        background_work(&payload(r#"{"session_id": "s1", "background_tasks": []}"#)),
        Some(vec![])
    );
}

/// A hook that says nothing about background work is not a hook saying there is none: every
/// event other than `Stop` carries no such field.
#[test]
fn a_hook_that_never_mentions_background_work_reports_nothing_at_all() {
    assert_eq!(background_work(&payload(r#"{"session_id": "s1"}"#)), None);
    assert_eq!(
        background_work(&payload(r#"{"background_tasks": "two"}"#)),
        None
    );
    assert_eq!(background_work(&payload("[]")), None);
}

/// The kind is an open list on the agent's side, so a word this app has never seen is the
/// expected case. It becomes `other`: the word is not carried into a row unread, and the task
/// is still counted.
#[test]
fn a_kind_this_app_has_no_word_for_is_still_counted() {
    assert_eq!(
        background_work(&payload(
            r#"{"background_tasks": [{"type": "shell"}, {"type": "holodeck"}, {"type": "Shell"}]}"#
        )),
        Some(vec![
            BackgroundWorkKind::Shell,
            BackgroundWorkKind::Other,
            BackgroundWorkKind::Other
        ])
    );
}

#[test]
fn an_entry_with_nothing_to_read_is_counted_as_a_task_all_the_same() {
    assert_eq!(
        background_work(&payload(
            r#"{"background_tasks": [{"status": "running"}, "not an object at all", {"type": 7}]}"#
        )),
        Some(vec![
            BackgroundWorkKind::Other,
            BackgroundWorkKind::Other,
            BackgroundWorkKind::Other
        ])
    );
}

#[test]
fn the_camel_case_spelling_is_read_too() {
    assert_eq!(
        background_work(&payload(
            r#"{"backgroundTasks": [{"type": "monitor"}, {"type": "subagent"}, {"type": "workflow"}]}"#
        )),
        Some(vec![
            BackgroundWorkKind::Monitor,
            BackgroundWorkKind::Subagent,
            BackgroundWorkKind::Workflow
        ])
    );
}

#[test]
fn the_payload_is_redacted_before_it_can_be_written() {
    let request = RedactedRequest::make(
        AgentSource::Claude,
        "UserPromptSubmit",
        &payload(r#"{"session_id": "session-secret", "prompt": "private prompt"}"#),
        SessionFacts::default(),
    )
    .unwrap();
    let message = String::from_utf8(request.to_message().unwrap()).unwrap();

    assert!(!message.contains("session-secret"));
    assert!(!message.contains("private prompt"));
    let received = received(&request);
    assert_eq!(received.source, AgentSource::Claude);
    assert_eq!(received.declared_event, "UserPromptSubmit");
    assert_eq!(
        field(&received, "prompt"),
        Some(&JsonValue::string("<redacted>"))
    );
    assert_eq!(&received, request.request());
}

/// The original a fork was copied from travels inside the payload, so that it is redacted on
/// the way out exactly as `session_id` is and lands on the label the original row already
/// carries. The sender puts it there; no hook field names it.
#[test]
fn the_continued_session_goes_into_the_payload_redacted() {
    let original = "ab007d7a-9ae2-4888-8b57-2920b3cc1bb9";
    let request = RedactedRequest::make(
        AgentSource::Claude,
        "SessionStart",
        &payload(r#"{"session_id": "b95a16c1-8449-41f9-8487-5b3e0ad5e052"}"#),
        SessionFacts {
            forked_from_session_id: Some(original.to_owned()),
            ..SessionFacts::default()
        },
    )
    .unwrap();
    let received = received(&request);

    let once_redacted = redact(
        "SessionStart",
        &JsonValue::object([("session_id", JsonValue::string(original))]),
    )
    .unwrap();
    assert_eq!(
        field(&received, "forked_from_session_id"),
        once_redacted.payload.as_object().unwrap().get("session_id"),
        "labelled exactly like a session id"
    );
    assert_ne!(
        field(&received, "forked_from_session_id"),
        Some(&JsonValue::string(original)),
        "never raw across the socket"
    );
}

/// What `Stop` says is still running travels beside the payload, not inside it: the entries
/// hold the command line, and the redaction keeps that door shut.
#[test]
fn the_kinds_stop_reported_are_carried_and_not_the_commands() {
    let request = RedactedRequest::make(
        AgentSource::Claude,
        "Stop",
        &payload(
            r#"{"session_id": "session", "background_tasks": [
                {"id": "b2x71w2yx", "type": "shell", "status": "running",
                 "command": "python3 review.py --mr 67 wait"}]}"#,
        ),
        SessionFacts::default(),
    )
    .unwrap();
    let message = String::from_utf8(request.to_message().unwrap()).unwrap();
    let received = received(&request);

    assert_eq!(
        received.background_work,
        Some(vec![BackgroundWorkKind::Shell])
    );
    assert_eq!(
        field(&received, "background_tasks"),
        Some(&JsonValue::string("<redacted>"))
    );
    assert!(!message.contains("review.py"));
}

#[test]
fn the_background_flag_is_carried_without_the_command_it_sat_next_to() {
    let request = RedactedRequest::make(
        AgentSource::Claude,
        "PreToolUse",
        &payload(
            r#"{"session_id": "session", "tool_use_id": "call", "tool_name": "Bash",
                "tool_input": {"command": "tail -f /var/log/secret.log", "run_in_background": true}}"#,
        ),
        SessionFacts::default(),
    )
    .unwrap();
    let message = String::from_utf8(request.to_message().unwrap()).unwrap();

    assert_eq!(received(&request).tool_runs_in_background, Some(true));
    assert!(
        !message.contains("secret.log"),
        "the command must not cross"
    );
    assert!(!message.contains("tail -f"), "the command must not cross");
}

/// Only a real boolean counts, under either spelling of either key.
#[test]
fn the_background_flag_is_a_boolean_or_it_is_nothing() {
    let flag = |json: &str| {
        RedactedRequest::make(
            AgentSource::Claude,
            "PreToolUse",
            &payload(json),
            SessionFacts::default(),
        )
        .unwrap()
        .request()
        .tool_runs_in_background
    };

    assert_eq!(
        flag(r#"{"tool_input": {"run_in_background": false}}"#),
        Some(false)
    );
    assert_eq!(
        flag(r#"{"toolInput": {"runInBackground": true}}"#),
        Some(true)
    );
    assert_eq!(
        flag(r#"{"tool_input": {"run_in_background": "true"}}"#),
        None
    );
    assert_eq!(flag(r#"{"tool_input": {"run_in_background": 1}}"#), None);
    assert_eq!(flag(r#"{"tool_input": {"command": "ls"}}"#), None);
    assert_eq!(flag(r#"{"tool_input": "ls"}"#), None);
    assert_eq!(flag(r#"{"session_id": "s"}"#), None);
}

/// What the machine says is written beside the payload as it was given — the label of the
/// agent's folder among it, so the app can tell a folder apart without being handed a path.
#[test]
fn what_the_machine_says_is_carried_beside_the_payload() {
    let label = label_for_raw_identifier("/Users/someone/.codex-work");
    let description = SessionDescription {
        title: Some("Port the sender".to_owned()),
        project_name: Some("agentwatcher".to_owned()),
        git_branch: Some("claude/rust-sender".to_owned()),
    };
    let request = RedactedRequest::make(
        AgentSource::Codex,
        "SessionStart",
        &payload(r#"{"session_id": "session"}"#),
        SessionFacts {
            agent_process_id: Some(4_242),
            client_kind: Some(SessionClientKind::Cli),
            description: Some(description.clone()),
            forked_from_session_id: None,
            agent_folder_label: Some(label.clone()),
        },
    )
    .unwrap();
    let received = received(&request);

    assert_eq!(received.source, AgentSource::Codex);
    assert_eq!(received.agent_process_id, Some(4_242));
    assert_eq!(received.client_kind, Some(SessionClientKind::Cli));
    assert_eq!(received.description, Some(description));
    assert_eq!(received.agent_folder_label, Some(label));
    assert_eq!(field(&received, "forked_from_session_id"), None);
}

#[test]
fn nothing_is_made_of_a_hook_this_app_cannot_redact() {
    let facts = || SessionFacts {
        forked_from_session_id: Some("original".to_owned()),
        ..SessionFacts::default()
    };

    assert_eq!(
        RedactedRequest::make(
            AgentSource::Claude,
            "StatusLine",
            &payload(r#"{"session_id": "old-session"}"#),
            facts()
        ),
        None,
        "an event this app has no name for"
    );
    for not_an_object in ["[]", r#""session""#, "7", "null"] {
        assert_eq!(
            RedactedRequest::make(
                AgentSource::Claude,
                "SessionStart",
                &payload(not_an_object),
                facts()
            ),
            None,
            "a payload that is {not_an_object}"
        );
    }
}
