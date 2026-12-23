//! An event and a refusal written as the Swift app reads them, for `core-ffi`'s answer to a hook
//! request.
//!
//! The readers are elsewhere: `engine_bridge::Event` takes an event back in, and
//! `supervisor_log_bridge::Refusal` a refusal. The tests here hold each writer to its reader.

use serde_json::{Map, Value, json};

use crate::capture::HookCaptureError;
use crate::event::{EventEnvelope, EventNormalizationError, HookIngressError};
use crate::session::{ActivityKind, SessionMode, UserInputRequestKind};

/// The event under the keys Swift's synthesized `Codable` gives `EventEnvelope`. A key whose
/// value is absent is left out, as Swift leaves out a `nil`. The time it was heard is left out
/// too: the app keeps its own reading of the clock.
pub fn event_fields(event: &EventEnvelope) -> Value {
    let EventEnvelope {
        schema_version,
        source,
        session_id,
        description,
        activity_id,
        observed_at: _,
        kind,
        mode,
        activity_kind,
        activity_outlives_turn,
        activity_outlives_its_call,
        user_input_request_kind,
        agent_id,
        agent_process_id,
        shared_host_process_id,
        client_kind,
        forked_from_session_id,
        started_as_copy,
        background_work,
    } = event;
    let mut fields = Map::new();
    let mut put = |key: &str, value: Value| {
        if !value.is_null() {
            fields.insert(key.to_owned(), value);
        }
    };
    put("schemaVersion", json!(schema_version));
    put("source", json!(source));
    put("sessionID", json!(session_id));
    put("description", json!(description));
    put("activityID", json!(activity_id));
    put("kind", json!(kind.name()));
    put("mode", json!(mode.map(SessionMode::name)));
    put("activityKind", json!(activity_kind.map(ActivityKind::name)));
    put("activityOutlivesTurn", json!(activity_outlives_turn));
    put("activityOutlivesItsCall", json!(activity_outlives_its_call));
    put(
        "userInputRequestKind",
        json!(user_input_request_kind.map(UserInputRequestKind::name)),
    );
    put("agentID", json!(agent_id));
    put("agentProcessID", json!(agent_process_id));
    put("sharedHostProcessID", json!(shared_host_process_id));
    put("clientKind", json!(client_kind));
    put("forkedFromSessionID", json!(forked_from_session_id));
    put("startedAsCopy", json!(started_as_copy));
    put("backgroundWork", json!(background_work));
    Value::Object(fields)
}

/// Why a request became no event, as `{"kind": …}` with what the kind needs beside it.
pub fn refusal_fields(error: &HookIngressError) -> Value {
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
        HookIngressError::Normalization(error) => normalization_refusal_fields(error),
    }
}

/// Why a payload became no event. The name an unsupported event declared goes back raw: the app
/// sanitises it where it writes it, as it always has.
pub fn normalization_refusal_fields(error: &EventNormalizationError) -> Value {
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
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::{event_fields, refusal_fields};
    use crate::capture::HookCaptureError;
    use crate::engine_bridge::Event;
    use crate::event::{EventEnvelope, EventKind, EventNormalizationError, HookIngressError};
    use crate::session::{ActivityKind, SessionMode, UserInputRequestKind};
    use crate::supervisor_log::refusal;
    use crate::supervisor_log_bridge::Refusal;
    use crate::time::Moment;
    use crate::wire::{AgentSource, BackgroundWorkKind, SessionClientKind, SessionDescription};

    /// Seconds from 2001 to 1970, the moment every envelope here was heard at: whole in both
    /// the seconds Swift sends and the nanoseconds the core keeps.
    const HEARD: f64 = -978_307_200.0;

    fn bare(source: AgentSource) -> EventEnvelope {
        EventEnvelope {
            schema_version: 1,
            source,
            session_id: "s".to_owned(),
            description: None,
            activity_id: None,
            observed_at: Moment::from_unix_seconds(0),
            kind: EventKind::TurnCompleted,
            mode: None,
            activity_kind: None,
            activity_outlives_turn: false,
            activity_outlives_its_call: false,
            user_input_request_kind: None,
            agent_id: None,
            agent_process_id: None,
            shared_host_process_id: None,
            client_kind: None,
            forked_from_session_id: None,
            started_as_copy: false,
            background_work: None,
        }
    }

    fn full(source: AgentSource) -> EventEnvelope {
        EventEnvelope {
            description: Some(SessionDescription {
                title: Some("t".to_owned()),
                project_name: Some("p".to_owned()),
                git_branch: Some("b".to_owned()),
            }),
            activity_id: Some("a".to_owned()),
            mode: Some(SessionMode::ALL[0]),
            activity_kind: Some(ActivityKind::ALL[0]),
            activity_outlives_turn: true,
            activity_outlives_its_call: true,
            user_input_request_kind: Some(UserInputRequestKind::ALL[0]),
            agent_id: Some("g".to_owned()),
            agent_process_id: Some(42),
            shared_host_process_id: Some(43),
            client_kind: Some(SessionClientKind::Cli),
            forked_from_session_id: Some("f".to_owned()),
            started_as_copy: true,
            background_work: Some(BackgroundWorkKind::ALL.to_vec()),
            ..bare(source)
        }
    }

    /// The event as the app reads back what the core wrote, with the time the app adds.
    fn read_back(event: &EventEnvelope) -> Option<EventEnvelope> {
        let mut written = event_fields(event);
        written["observedAt"] = json!(HEARD);
        Event::deserialize(written).ok()?.envelope()
    }

    #[test]
    fn every_event_the_core_writes_reads_back_as_itself() {
        let mut events = Vec::new();
        for source in AgentSource::ALL {
            events.push(bare(source));
            events.push(full(source));
        }
        let base = full(AgentSource::Claude);
        events.extend(EventKind::ALL.map(|kind| EventEnvelope {
            kind,
            ..base.clone()
        }));
        events.extend(SessionMode::ALL.map(|mode| EventEnvelope {
            mode: Some(mode),
            ..base.clone()
        }));
        events.extend(ActivityKind::ALL.map(|kind| EventEnvelope {
            activity_kind: Some(kind),
            ..base.clone()
        }));
        events.extend(UserInputRequestKind::ALL.map(|kind| EventEnvelope {
            user_input_request_kind: Some(kind),
            ..base.clone()
        }));
        let clients = [
            SessionClientKind::Desktop,
            SessionClientKind::Cli,
            SessionClientKind::Background,
            SessionClientKind::Headless,
        ];
        events.extend(clients.map(|kind| EventEnvelope {
            client_kind: Some(kind),
            ..base.clone()
        }));
        events.push(EventEnvelope {
            background_work: Some(Vec::new()),
            ..base.clone()
        });
        for event in events {
            assert_eq!(read_back(&event).as_ref(), Some(&event), "{event:?}");
        }
    }

    /// The wire spells a source by serde and the rest of the core by `name()`; an event carries
    /// the first and a row's identifier the second.
    #[test]
    fn a_source_and_a_background_task_are_spelled_alike_both_ways() {
        for source in AgentSource::ALL {
            assert_eq!(json!(source), json!(source.name()));
        }
        for kind in BackgroundWorkKind::ALL {
            assert_eq!(json!(kind), json!(kind.name()));
        }
    }

    #[test]
    fn every_refusal_the_core_writes_reads_back_in_the_same_words() {
        let refusals = [
            HookIngressError::UnsupportedSchemaVersion(2),
            HookIngressError::Capture(HookCaptureError::ExpectedJsonObject),
            HookIngressError::Capture(HookCaptureError::UnsupportedDeclaredEvent),
            HookIngressError::Normalization(EventNormalizationError::UnsupportedEvent {
                source: AgentSource::Codex,
                name: "Nope".to_owned(),
            }),
            HookIngressError::Normalization(EventNormalizationError::MissingSessionId),
            HookIngressError::Normalization(EventNormalizationError::MissingActivityId),
        ];
        for error in refusals {
            let written: Value = refusal_fields(&error);
            let read = Refusal::deserialize(written).expect("a refusal reads back");
            assert_eq!(read.words(), refusal(&error), "{error:?}");
        }
    }
}
