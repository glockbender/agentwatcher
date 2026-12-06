//! The redaction, held to the same cases as `HookCaptureRedactorTests` in the Swift package:
//! the two are one rule in two languages, and a case that exists on one side only is a case
//! in which they may already disagree.

use std::fs;
use std::path::PathBuf;

use agent_watch_core::{HookCaptureError, JsonValue, Redacted, label_for_raw_identifier, redact};

/// From raw text, the way the socket does it: parsed, then redacted.
fn redacted(declared_event: &str, input: &str) -> Result<Redacted, HookCaptureError> {
    redact(
        declared_event,
        &serde_json::from_str::<JsonValue>(input).expect("the test's own JSON"),
    )
}

fn field<'a>(event: &'a Redacted, key: &str) -> Option<&'a JsonValue> {
    event
        .payload
        .as_object()
        .expect("an object payload")
        .get(key)
}

/// What `field(..).cloned()` gives for a field that holds this text.
#[allow(clippy::unnecessary_wraps)]
fn text(value: &str) -> Option<JsonValue> {
    Some(JsonValue::string(value))
}

fn fixture(path: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures")
        .join(path);
    fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

/// Pins the two ways an identifier can reach a snapshot to the same string: across the socket,
/// where it is redacted twice, and off disk, through `label_for_raw_identifier`. If they drift
/// apart, every correlation made from a transcript stops matching, and it fails as "found
/// nothing" rather than as an error.
#[test]
fn an_identifier_off_disk_lands_on_the_same_label_as_one_off_the_socket() {
    let raw = "toolu_01CePmLevgH5XrWyBCgawVe9";

    let from_the_hook = redact(
        "PostToolUse",
        &JsonValue::object([("tool_use_id", JsonValue::string(raw))]),
    )
    .unwrap();
    let from_the_app = redact(&from_the_hook.declared_event, &from_the_hook.payload).unwrap();

    assert_eq!(
        field(&from_the_app, "tool_use_id").cloned(),
        Some(JsonValue::String(label_for_raw_identifier(raw)))
    );
}

/// The vectors were computed outside both implementations, with Python's `hashlib`, so they
/// are an answer neither language wrote for itself. `WireFixtureTests` in the Swift package
/// reads the same file.
#[test]
fn a_label_is_spelled_as_the_vectors_both_languages_read_spell_it() {
    let vectors = fixture("Wire/labels.jsonl");
    assert!(vectors.lines().count() >= 5);
    for line in vectors.lines() {
        let vector: JsonValue = serde_json::from_str(line).unwrap();
        let vector = vector.as_object().unwrap();
        let raw = vector["raw"].as_str().unwrap();

        assert_eq!(
            label_for_raw_identifier(raw),
            vector["label"].as_str().unwrap(),
            "{raw}"
        );

        let once = redact(
            "Stop",
            &JsonValue::object([("session_id", JsonValue::string(raw))]),
        )
        .unwrap();
        assert_eq!(
            field(&once, "session_id").and_then(JsonValue::as_str),
            vector["acrossTheSocket"].as_str(),
            "{raw}"
        );
    }
}

/// The original a fork was copied from has to land on the very label its own row already
/// carries, or the two can never be matched — and the documented `source` of such a start,
/// `fork`, is kept as a word rather than redacted.
#[test]
fn the_session_a_fork_continues_is_labelled_like_any_session_identifier() {
    let original = "ab007d7a-9ae2-4888-8b57-2920b3cc1bb9";
    let from_the_hook = redact(
        "SessionStart",
        &JsonValue::object([
            (
                "session_id",
                JsonValue::string("b95a16c1-8449-41f9-8487-5b3e0ad5e052"),
            ),
            ("forked_from_session_id", JsonValue::string(original)),
            ("source", JsonValue::string("fork")),
        ]),
    )
    .unwrap();
    let from_the_app = redact(&from_the_hook.declared_event, &from_the_hook.payload).unwrap();

    assert_eq!(
        field(&from_the_app, "forked_from_session_id").cloned(),
        Some(JsonValue::String(label_for_raw_identifier(original)))
    );
    assert_eq!(field(&from_the_app, "source").cloned(), text("fork"));
}

#[test]
fn redacts_sensitive_content_and_keeps_safe_technical_values() {
    let event = redacted(
        "PreToolUse",
        r#"{
          "session_id": "session-secret",
          "hook_event_name": "PreToolUse",
          "tool_name": "Bash",
          "tool_input": {"command": "cat .env"},
          "tool_response": {"stdout": "secret result"},
          "toolInput": {"command": "also secret"},
          "input_tokens": 42,
          "this-key-contains-arbitrary-user-text": "do not retain me",
          "user_prompt": "read a secret",
          "permission_mode": "plan",
          "duration_ms": 15,
          "success": true
        }"#,
    )
    .unwrap();

    assert_eq!(event.declared_event, "PreToolUse");
    assert_eq!(
        field(&event, "hook_event_name").cloned(),
        text("PreToolUse")
    );
    assert_eq!(field(&event, "tool_name").cloned(), text("Bash"));
    assert_eq!(field(&event, "tool_input").cloned(), text("<redacted>"));
    assert_eq!(field(&event, "tool_response").cloned(), text("<redacted>"));
    assert_eq!(field(&event, "toolInput"), None);
    assert_eq!(field(&event, "input_tokens"), None);
    assert_eq!(field(&event, "user_prompt").cloned(), text("<redacted>"));
    assert_eq!(field(&event, "permission_mode").cloned(), text("plan"));
    assert_eq!(
        field(&event, "duration_ms").cloned(),
        Some(JsonValue::Number(15.0))
    );
    assert_eq!(
        field(&event, "success").cloned(),
        Some(JsonValue::Bool(true))
    );
    assert_eq!(
        field(&event, "redacted_sensitive_field_count").cloned(),
        Some(JsonValue::Number(1.0))
    );
    assert_eq!(
        field(&event, "unknown_field_count").cloned(),
        Some(JsonValue::Number(1.0))
    );
    assert_eq!(field(&event, "this-key-contains-arbitrary-user-text"), None);

    let session = field(&event, "session_id")
        .and_then(JsonValue::as_str)
        .expect("a redacted session identifier");
    assert!(session.starts_with("id_"));
    assert_ne!(session, "session-secret");
}

/// The question, the server's name, what it asks for and what the person answered all stay in
/// the hook process (ADR-0001). The payloads are the ones Claude Code 2.1.293 sent, with the
/// paths replaced; a link question carries `url` and `elicitation_id` too.
#[test]
fn an_mcp_servers_question_and_its_answer_stay_on_this_side_of_the_socket() {
    let question = redacted(
        "Elicitation",
        r#"{"session_id": "5c1e0b7a-2d4f-4e8a-9b36-7f0a1c2d3e4f",
            "transcript_path": "/Users/someone/.claude/projects/p/5c1e0b7a.jsonl",
            "cwd": "/Users/someone/project", "hook_event_name": "Elicitation",
            "mcp_server_name": "probe", "message": "Which colour?", "mode": "form",
            "url": "https://example.com/connect?token=abc", "elicitation_id": "e-1",
            "requested_schema": {"type": "object", "properties": {"colour": {"type": "string"}}}}"#,
    )
    .unwrap();
    let answer = redacted(
        "ElicitationResult",
        r#"{"session_id": "5c1e0b7a-2d4f-4e8a-9b36-7f0a1c2d3e4f", "hook_event_name": "ElicitationResult",
            "mcp_server_name": "probe", "mode": "form", "action": "accept",
            "content": {"colour": "blue"}}"#,
    )
    .unwrap();

    for event in [question, answer] {
        for key in [
            "mcp_server_name",
            "mode",
            "elicitation_id",
            "requested_schema",
            "action",
        ] {
            assert_eq!(
                field(&event, key),
                None,
                "{} kept {key}",
                event.declared_event
            );
        }
        for key in ["message", "url", "content"] {
            if let Some(value) = field(&event, key) {
                assert_eq!(
                    value,
                    &JsonValue::string("<redacted>"),
                    "{} kept {key}",
                    event.declared_event
                );
            }
        }
        let encoded = serde_json::to_string(&event.payload).unwrap();
        for word in ["probe", "colour", "Which", "blue", "example.com"] {
            assert!(
                !encoded.contains(word),
                "{} carries {word}",
                event.declared_event
            );
        }
    }
}

#[test]
fn produces_the_same_identifier_label_for_the_same_raw_identifier() {
    let input = r#"{"session_id":"same-session"}"#;

    assert_eq!(
        redacted("Stop", input).unwrap().payload,
        redacted("Stop", input).unwrap().payload
    );
}

#[test]
fn rejects_payloads_that_are_not_objects_and_events_not_on_the_allowlist() {
    assert_eq!(
        redacted("Stop", "[]"),
        Err(HookCaptureError::ExpectedJsonObject)
    );
    assert_eq!(
        redacted("SensitiveEvent123", "{}"),
        Err(HookCaptureError::UnsupportedDeclaredEvent)
    );
    // The event is looked at first: a name that is not a hook's says nothing about its payload.
    assert_eq!(
        redacted("SensitiveEvent123", "[]"),
        Err(HookCaptureError::UnsupportedDeclaredEvent)
    );
}

#[test]
fn rejects_unknown_enum_like_values() {
    let event = redacted(
        "PreToolUse",
        r#"{"hook_event_name": "SecretEvent123", "tool_name": "SensitiveValue123", "permission_mode": "SensitiveMode123"}"#,
    )
    .unwrap();

    assert_eq!(
        field(&event, "hook_event_name").cloned(),
        text("<redacted>")
    );
    assert_eq!(field(&event, "tool_name").cloned(), text("<redacted>"));
    assert_eq!(
        field(&event, "permission_mode").cloned(),
        text("<redacted>")
    );
}

/// Not a case of `HookCaptureRedactorTests`: the three other keys whose words are on a list.
/// Each keeps a word the list names and nothing else.
#[test]
fn a_word_no_list_names_is_redacted_under_every_listed_key() {
    let event = redacted(
        "SessionStart",
        r#"{"source": "SecretSource123", "tool_use_type": "SecretType123", "error": "SecretError123"}"#,
    )
    .unwrap();
    for key in ["source", "tool_use_type", "error"] {
        assert_eq!(field(&event, key).cloned(), text("<redacted>"), "{key}");
    }

    let event = redacted(
        "SessionStart",
        r#"{"source": "resume", "tool_use_type": "shell", "error": "rate_limit"}"#,
    )
    .unwrap();
    assert_eq!(field(&event, "source").cloned(), text("resume"));
    assert_eq!(field(&event, "tool_use_type").cloned(), text("shell"));
    assert_eq!(field(&event, "error").cloned(), text("rate_limit"));
}

#[test]
fn redacts_unsupported_types_for_identifiers_and_enums() {
    let event = redacted(
        "Stop",
        r#"{"session_id": 987654321, "hook_event_name": true, "tool_name": 42,
            "permission_mode": false, "duration_ms": "15", "success": []}"#,
    )
    .unwrap();

    for key in [
        "session_id",
        "hook_event_name",
        "tool_name",
        "permission_mode",
        "duration_ms",
        "success",
    ] {
        assert_eq!(
            field(&event, key).cloned(),
            text("<redacted:invalid-type>"),
            "{key}"
        );
    }
}

/// The app redacts what the sender already redacted, and the marker has to come through that
/// as itself. Under the key of an identifier it would be hashed into a label nothing tells
/// from a session's own.
#[test]
fn the_marker_of_a_value_of_the_wrong_type_survives_a_second_redaction() {
    let once = redacted(
        "PreToolUse",
        r#"{"session_id": 7, "tool_use_id": [], "agent_id": {}, "permission_mode": 1, "duration_ms": "15"}"#,
    )
    .unwrap();

    let twice = redact(&once.declared_event, &once.payload).unwrap();

    assert_eq!(twice.payload, once.payload);
    for key in [
        "session_id",
        "tool_use_id",
        "agent_id",
        "permission_mode",
        "duration_ms",
    ] {
        assert_eq!(
            field(&twice, key).cloned(),
            text("<redacted:invalid-type>"),
            "{key}"
        );
    }
}

/// Nothing an object or a list holds gets through under a key that names a single value, and
/// an absent value is not a value of the right type either.
#[test]
fn a_value_of_another_shape_never_stands_in_for_the_one_a_key_names() {
    let event = redacted(
        "Stop",
        r#"{"session_id": ["a", "b"], "tool_name": {"name": "Bash"}, "duration_ms": null,
            "stop_hook_active": "false", "agent_id": null, "cwd": ["/somewhere"]}"#,
    )
    .unwrap();

    for key in [
        "session_id",
        "tool_name",
        "duration_ms",
        "stop_hook_active",
        "agent_id",
    ] {
        assert_eq!(
            field(&event, key).cloned(),
            text("<redacted:invalid-type>"),
            "{key}"
        );
    }
    assert_eq!(field(&event, "cwd").cloned(), text("<redacted>"));
}

/// The payloads the Swift tests replay were recorded after the sender's redaction. The app
/// redacts them again, so that second pass has to accept each one and keep what the first kept.
#[test]
fn a_recorded_payload_survives_the_apps_own_redaction() {
    for name in [
        "claude-basic-lifecycle.jsonl",
        "codex-basic-lifecycle.jsonl",
    ] {
        let lines = fixture(&format!("HookPayloads/{name}"));
        assert_eq!(lines.lines().count(), 5, "{name}");
        for line in lines.lines() {
            let recorded: JsonValue = serde_json::from_str(line).unwrap();
            let recorded = recorded.as_object().unwrap();
            let declared_event = recorded["declaredEvent"].as_str().unwrap();

            let event = redact(declared_event, &recorded["payload"])
                .unwrap_or_else(|error| panic!("{name}: {error:?}"));

            assert_eq!(
                field(&event, "hook_event_name").and_then(JsonValue::as_str),
                Some(declared_event)
            );
            assert_eq!(field(&event, "cwd").cloned(), text("<redacted>"));
            let session = field(&event, "session_id")
                .and_then(JsonValue::as_str)
                .unwrap();
            assert!(
                session.len() == 19 && session.starts_with("id_") && session != "id_session_alpha",
                "{session}"
            );
        }
    }
}
