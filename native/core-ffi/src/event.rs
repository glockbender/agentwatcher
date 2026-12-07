//! A hook request read as the event it reports, written as JSON for the Swift app.
//!
//! The answer is one object: `{"event": {...}}` with the keys of Swift's `EventEnvelope`, or
//! `{"refused": {"kind": ...}}` with the reason no event came out. The time an event was heard
//! is left out: the core only carries it through, and the app keeps its own reading of the
//! clock rather than one rounded to nanoseconds and back.

use agent_watch_core::HookCaptureError;
use agent_watch_core::event::{
    self, EventEnvelope, EventNormalizationError, HookIngressError, RequestFacts,
};
use agent_watch_core::session::{ActivityKind, SessionMode, UserInputRequestKind};
use agent_watch_core::time::Moment;
use agent_watch_core::wire::HookIngressRequest;
use serde_json::{Map, Value, json};

/// The event a request off the socket reports, as `event::normalize_request` reads it.
pub fn from_request(message: &[u8]) -> Option<Vec<u8>> {
    let request = HookIngressRequest::from_message(message).ok()?;
    let answer = match event::normalize_request(&request, Moment::from_unix_nanoseconds(0)) {
        Ok(event) => json!({ "event": event_fields(&event) }),
        Err(error) => json!({ "refused": refusal(&error) }),
    };
    serde_json::to_vec(&answer).ok()
}

/// The event the request's payload reports, as `event::normalize` reads it, with what the
/// request says beside the payload passed through untouched.
pub fn from_payload(message: &[u8]) -> Option<Vec<u8>> {
    let request = HookIngressRequest::from_message(message).ok()?;
    let facts = RequestFacts {
        agent_process_id: request.agent_process_id,
        client_kind: request.client_kind,
        description: request.description,
        tool_runs_in_background: request.tool_runs_in_background,
        background_work: request.background_work,
    };
    let answer = match event::normalize(
        request.source,
        &request.declared_event,
        &request.payload,
        Moment::from_unix_nanoseconds(0),
        facts,
    ) {
        Ok(event) => json!({ "event": event_fields(&event) }),
        Err(error) => json!({ "refused": normalization_refusal(&error) }),
    };
    serde_json::to_vec(&answer).ok()
}

/// The event under the keys Swift's synthesized `Codable` gives `EventEnvelope`. A key whose
/// value is absent is left out, as Swift leaves out a `nil`.
fn event_fields(event: &EventEnvelope) -> Value {
    let mut fields = Map::new();
    let mut put = |key: &str, value: Value| {
        if !value.is_null() {
            fields.insert(key.to_owned(), value);
        }
    };
    put("schemaVersion", json!(event.schema_version));
    put("source", json!(event.source));
    put("sessionID", json!(event.session_id));
    put("description", json!(event.description));
    put("activityID", json!(event.activity_id));
    put("kind", json!(event.kind.name()));
    put("mode", json!(event.mode.map(mode_name)));
    put(
        "activityKind",
        json!(event.activity_kind.map(ActivityKind::name)),
    );
    put("activityOutlivesTurn", json!(event.activity_outlives_turn));
    put(
        "activityOutlivesItsCall",
        json!(event.activity_outlives_its_call),
    );
    put(
        "userInputRequestKind",
        json!(event.user_input_request_kind.map(request_kind_name)),
    );
    put("agentID", json!(event.agent_id));
    put("agentProcessID", json!(event.agent_process_id));
    put("clientKind", json!(event.client_kind));
    put("forkedFromSessionID", json!(event.forked_from_session_id));
    put("startedAsCopy", json!(event.started_as_copy));
    put("backgroundWork", json!(event.background_work));
    Value::Object(fields)
}

/// Spelled here because the core has no spelling of its own for these two; a value added there
/// breaks this match rather than crossing unnamed.
fn mode_name(mode: SessionMode) -> &'static str {
    match mode {
        SessionMode::Standard => "standard",
        SessionMode::Plan => "plan",
        SessionMode::Unknown => "unknown",
    }
}

fn request_kind_name(kind: UserInputRequestKind) -> &'static str {
    match kind {
        UserInputRequestKind::Approval => "approval",
        UserInputRequestKind::Selection => "selection",
        UserInputRequestKind::Elicitation => "elicitation",
    }
}

fn refusal(error: &HookIngressError) -> Value {
    match error {
        HookIngressError::UnsupportedSchemaVersion(version) => {
            json!({ "kind": "unsupportedSchemaVersion", "version": version })
        }
        HookIngressError::Capture(HookCaptureError::ExpectedJsonObject) => {
            json!({ "kind": "expectedJSONObject" })
        }
        HookIngressError::Capture(HookCaptureError::UnsupportedDeclaredEvent) => {
            json!({ "kind": "unsupportedDeclaredEvent" })
        }
        HookIngressError::Normalization(error) => normalization_refusal(error),
    }
}

/// The name an unsupported event declared goes back raw: the app sanitises it where it writes
/// it, as it always has.
fn normalization_refusal(error: &EventNormalizationError) -> Value {
    match error {
        EventNormalizationError::UnsupportedEvent { source, name } => {
            json!({ "kind": "unsupportedEvent", "source": source, "name": name })
        }
        EventNormalizationError::MissingSessionId => json!({ "kind": "missingSessionID" }),
        EventNormalizationError::MissingActivityId => json!({ "kind": "missingActivityID" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    #[test]
    fn an_event_carries_swifts_keys_and_no_time() {
        let message = br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Stop","payload":{"session_id":"s"},"agentProcessID":42}"#;
        let event = &answer(&from_payload(message).unwrap())["event"];
        assert_eq!(event["sessionID"], "s");
        assert_eq!(event["kind"], "turnCompleted");
        assert_eq!(event["agentProcessID"], 42);
        assert_eq!(event["source"], "codex");
        assert!(event.get("observedAt").is_none());
        assert!(event.get("mode").is_none());
    }

    #[test]
    fn a_request_is_redacted_before_it_becomes_an_event() {
        let message = br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Stop","payload":{"session_id":"s"}}"#;
        let event = &answer(&from_request(message).unwrap())["event"];
        assert_ne!(event["sessionID"], "s");
    }

    #[test]
    fn each_refusal_names_its_kind() {
        let cases: [(&[u8], &str); 3] = [
            (
                br#"{"schemaVersion":2,"source":"codex","declaredEvent":"Stop","payload":{}}"#,
                "unsupportedSchemaVersion",
            ),
            (
                br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Nope","payload":{}}"#,
                "unsupportedDeclaredEvent",
            ),
            (
                br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Stop","payload":{}}"#,
                "missingSessionID",
            ),
        ];
        for (message, kind) in cases {
            assert_eq!(
                answer(&from_request(message).unwrap())["refused"]["kind"],
                kind
            );
        }
        let unsupported = br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Nope","payload":{"session_id":"s"}}"#;
        let refused = &answer(&from_payload(unsupported).unwrap())["refused"];
        assert_eq!(refused["kind"], "unsupportedEvent");
        assert_eq!(refused["name"], "Nope");
    }

    #[test]
    fn what_is_not_a_request_gives_no_answer() {
        assert!(from_request(b"{").is_none());
        assert!(from_payload(b"").is_none());
    }
}
