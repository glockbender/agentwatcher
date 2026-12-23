//! A hook request read as the event it reports, written as JSON for the Swift app.
//!
//! The answer is one object: `{"event": {...}}` with the keys of Swift's `EventEnvelope`, or
//! `{"refused": {"kind": ...}}` with the reason no event came out, both written by the core's
//! `event_bridge`. The time an event was heard is left out: the core only carries it through,
//! and the app keeps its own reading of the clock rather than one rounded to nanoseconds and
//! back.

use agent_watch_core::event::{self, RequestFacts};
use agent_watch_core::event_bridge::{event_fields, normalization_refusal_fields, refusal_fields};
use agent_watch_core::time::Moment;
use agent_watch_core::wire::HookIngressRequest;
use serde_json::json;

/// The event a request off the socket reports, as `event::normalize_request` reads it.
pub fn from_request(message: &[u8]) -> Option<Vec<u8>> {
    let request = HookIngressRequest::from_message(message).ok()?;
    let answer = match event::normalize_request(&request, Moment::from_unix_nanoseconds(0)) {
        Ok(event) => json!({ "event": event_fields(&event) }),
        Err(error) => json!({ "refused": refusal_fields(&error) }),
    };
    serde_json::to_vec(&answer).ok()
}

/// The event the request's payload reports, as `event::normalize` reads it, with what the
/// request says beside the payload passed through untouched.
pub fn from_payload(message: &[u8]) -> Option<Vec<u8>> {
    let request = HookIngressRequest::from_message(message).ok()?;
    let facts = RequestFacts {
        agent_process_id: request.agent_process_id,
        shared_host_process_id: request.shared_host_process_id,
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
        Err(error) => json!({ "refused": normalization_refusal_fields(&error) }),
    };
    serde_json::to_vec(&answer).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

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
