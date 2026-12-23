//! The only request a sender can send: one whose payload went through the redaction.
//!
//! `HookIngressRequest` is what crosses to the app, and anything can build one. This type is
//! what a sender is handed instead: there is no way to make it except `make`, which redacts,
//! so a transport that takes it cannot be given a payload as the agent wrote it (ADR-0001).

use std::borrow::Cow;

use crate::capture::redact;
use crate::json::JsonValue;
use crate::wire::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, SessionClientKind, SessionDescription,
};

/// What the machine says about the session a hook is about.
///
/// None of it is in the hook's payload: it is read from the process table, the agent's own
/// files and the environment, by whoever calls `make`. This crate reads none of those.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFacts {
    pub agent_process_id: Option<i32>,
    /// The process that holds the session among others, when it has none of its own.
    pub shared_host_process_id: Option<i32>,
    pub client_kind: Option<SessionClientKind>,
    pub description: Option<SessionDescription>,
    /// The session this one was copied from, raw, as the process's own arguments name it.
    /// It goes into the payload rather than beside it, so that the redaction labels it exactly
    /// as it labels `session_id` — the only way it can be matched against the original's row
    /// on the other side.
    pub forked_from_session_id: Option<String>,
    /// The folder the agent was started with, already a label: a path does not come this far.
    pub agent_folder_label: Option<String>,
}

/// A request that has been redacted before it can enter a transport.
#[derive(Debug, Clone, PartialEq)]
pub struct RedactedRequest {
    request: HookIngressRequest,
}

impl RedactedRequest {
    /// The request for one hook, or `None` for a payload that is not a JSON object or an event
    /// this app has no name for.
    pub fn make(
        source: AgentSource,
        declared_event: &str,
        payload: &JsonValue,
        facts: SessionFacts,
    ) -> Option<Self> {
        let payload = match (&facts.forked_from_session_id, payload) {
            (Some(original), JsonValue::Object(fields)) => {
                let mut fields = fields.clone();
                fields.insert(
                    "forked_from_session_id".to_owned(),
                    JsonValue::String(original.clone()),
                );
                Cow::Owned(JsonValue::Object(fields))
            }
            _ => Cow::Borrowed(payload),
        };
        let captured = redact(declared_event, &payload).ok()?;

        Some(Self {
            request: HookIngressRequest {
                agent_process_id: facts.agent_process_id,
                shared_host_process_id: facts.shared_host_process_id,
                client_kind: facts.client_kind,
                description: facts.description,
                tool_runs_in_background: runs_in_background(&payload),
                background_work: background_work(&payload),
                agent_folder_label: facts.agent_folder_label,
                ..HookIngressRequest::new(source, &captured.declared_event, captured.payload)
            },
        })
    }

    pub fn request(&self) -> &HookIngressRequest {
        &self.request
    }

    /// The request as it is written to the app: its JSON, then a line feed.
    ///
    /// # Errors
    ///
    /// When the payload holds a number that is not finite, which no parsed payload can.
    pub fn to_message(&self) -> Result<Vec<u8>, serde_json::Error> {
        self.request.to_message()
    }
}

/// Reads `background_tasks` off the payload the hook was given: one kind per piece of work
/// the session still has in flight. Measured on Claude Code 2.1.272 with a `Stop` hook that
/// wrote its payload to a file: a command the agent asked to run in the background and one
/// Claude Code moved there after its timeout both arrive in this array, described alike.
///
/// The kind and nothing else. The entry also carries the command line, which is why the
/// redaction replaces the whole array; a kind is one word from a fixed list, and a list of
/// them is a count, not content.
///
/// `None` rather than an empty list when the field is absent, and the difference is
/// load-bearing: only `Stop` carries this array, so reading its absence as "nothing is
/// running" would clear the session's background work on its very next hook.
pub fn background_work(payload: &JsonValue) -> Option<Vec<BackgroundWorkKind>> {
    let fields = payload.as_object()?;
    let JsonValue::Array(tasks) = fields
        .get("background_tasks")
        .or_else(|| fields.get("backgroundTasks"))?
    else {
        return None;
    };
    Some(
        tasks
            .iter()
            .map(|task| {
                task.as_object()
                    .and_then(|fields| fields.get("type"))
                    .and_then(JsonValue::as_str)
                    .and_then(BackgroundWorkKind::named)
                    .unwrap_or(BackgroundWorkKind::Other)
            })
            .collect(),
    )
}

/// Reads `tool_input.run_in_background` off the payload the hook was given.
///
/// Here rather than in the redaction, which replaces `tool_input` whole — it holds the shell
/// command — and one boolean is not worth opening that door. Only a real boolean counts: a
/// string `"true"` is a payload shape nobody promised, and guessing at it would be inventing
/// a fact.
fn runs_in_background(payload: &JsonValue) -> Option<bool> {
    let fields = payload.as_object()?;
    let tool_input = fields
        .get("tool_input")
        .or_else(|| fields.get("toolInput"))?
        .as_object()?;
    match tool_input
        .get("run_in_background")
        .or_else(|| tool_input.get("runInBackground"))?
    {
        JsonValue::Bool(value) => Some(*value),
        _ => None,
    }
}
