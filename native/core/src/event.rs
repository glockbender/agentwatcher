//! What a hook means: one request, read as one event about one session.
//!
//! The request arrives over a channel that anything running as this user can write to, so
//! nothing in it is believed further than its shape: the payload is redacted again
//! (`capture`), the text beside it is sanitised (`text`), and a list is capped. What comes out
//! is an `EventEnvelope` — a fact with a kind, and no words of the agent's in it.

use std::collections::BTreeMap;

use crate::capture::{self, HookCaptureError};
use crate::hook_event::HookEventName;
use crate::json::JsonValue;
use crate::session::{ActivityKind, SessionMode, UserInputRequestKind, source_name};
use crate::text::{
    MAXIMUM_BACKGROUND_TASK_COUNT, MAXIMUM_SHORT_FIELD_LENGTH, sanitized_description,
    sanitized_text,
};
use crate::time::Moment;
use crate::wire::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, SessionClientKind, SessionDescription,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    SessionStarted,
    SessionEnded,
    TurnStarted,
    ActivityStarted,
    ActivityCompleted,
    /// The call failed or was refused. Told apart from a completion because a completion can
    /// leave work behind and a refusal cannot.
    ActivityFailed,
    UserInputRequired,
    TurnCompleted,
    /// The turn ended in an API error rather than an answer.
    TurnFailed,
    TurnRateLimited,
    /// A person stopped the turn. Only Codex reports this; for Claude the same fact is
    /// readable only from the transcript.
    TurnInterrupted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventEnvelope {
    pub schema_version: i64,
    pub source: AgentSource,
    pub session_id: String,
    pub description: Option<SessionDescription>,
    pub activity_id: Option<String>,
    pub observed_at: Moment,
    pub kind: EventKind,
    pub mode: Option<SessionMode>,
    pub activity_kind: Option<ActivityKind>,
    /// Set only for a call that can still be running after its turn ends.
    pub activity_outlives_turn: bool,
    /// Set for a call whose own completion does not end the work it started — a background
    /// shell.
    pub activity_outlives_its_call: bool,
    pub user_input_request_kind: Option<UserInputRequestKind>,
    /// The subagent this hook fired from inside, or `None` for the session's main thread. On
    /// every event, because every hook carries it.
    pub agent_id: Option<String>,
    pub agent_process_id: Option<i32>,
    pub client_kind: Option<SessionClientKind>,
    /// The session this one was copied from, when it is a copy. Labelled like `session_id`,
    /// so it can be matched against the row the original already has. On every event, not
    /// only the start: the app may hear of a copy for the first time mid-conversation.
    pub forked_from_session_id: Option<String>,
    /// Whether a start said the session is a copy. Only a start carries it. Kept so that a
    /// copy whose original the sender could not name is said out loud rather than drawn as a
    /// second row in silence.
    pub started_as_copy: bool,
    /// What the session still has running now that its turn has ended, one entry per task.
    ///
    /// Only the end of a turn carries it. `None` is not an empty list: it means this event
    /// said nothing on the subject, which every other event does.
    pub background_work: Option<Vec<BackgroundWorkKind>>,
}

impl EventEnvelope {
    pub const CURRENT_SCHEMA_VERSION: i64 = 1;

    /// An event with nothing but what every event has.
    pub fn new(
        source: AgentSource,
        session_id: &str,
        kind: EventKind,
        observed_at: Moment,
    ) -> Self {
        Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            source,
            session_id: session_id.to_owned(),
            description: None,
            activity_id: None,
            observed_at,
            kind,
            mode: None,
            activity_kind: None,
            activity_outlives_turn: false,
            activity_outlives_its_call: false,
            user_input_request_kind: None,
            agent_id: None,
            agent_process_id: None,
            client_kind: None,
            forked_from_session_id: None,
            started_as_copy: false,
            background_work: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventNormalizationError {
    UnsupportedEvent { source: AgentSource, name: String },
    MissingSessionId,
    MissingActivityId,
}

impl EventNormalizationError {
    /// Why the event was refused, in a form safe to write into a local log.
    ///
    /// Built here rather than at the log because the interesting part — the event's declared
    /// name — arrives over a channel that any process running as this user can write to. Left
    /// raw it could put a line break into a file whose whole structure is one entry per line,
    /// or an override that makes everything after it read backwards. The same sanitiser the
    /// description fields go through handles both.
    pub fn safe_description(&self) -> String {
        match self {
            Self::UnsupportedEvent { source, name } => {
                let named = sanitized_text(Some(name), MAXIMUM_SHORT_FIELD_LENGTH).map_or_else(
                    || "an event with no name".to_owned(),
                    |name| format!("\"{name}\""),
                );
                format!(
                    "{} sent {named}, which this app does not handle",
                    source_name(*source)
                )
            }
            Self::MissingSessionId => "an event with no session it belongs to".to_owned(),
            Self::MissingActivityId => "a tool event with no call it belongs to".to_owned(),
        }
    }
}

/// Why a request off the channel became no event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookIngressError {
    UnsupportedSchemaVersion(i64),
    Capture(HookCaptureError),
    Normalization(EventNormalizationError),
}

impl From<HookCaptureError> for HookIngressError {
    fn from(error: HookCaptureError) -> Self {
        Self::Capture(error)
    }
}

impl From<EventNormalizationError> for HookIngressError {
    fn from(error: EventNormalizationError) -> Self {
        Self::Normalization(error)
    }
}

/// What a request says beside its payload, as far as an event is concerned.
///
/// Grouped rather than passed one by one: every branch of the normalizer has to carry these
/// through untouched, and a list of optional values threaded through a dozen places is where
/// one quietly stops being copied.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestFacts {
    pub agent_process_id: Option<i32>,
    pub client_kind: Option<SessionClientKind>,
    pub description: Option<SessionDescription>,
    pub tool_runs_in_background: Option<bool>,
    pub background_work: Option<Vec<BackgroundWorkKind>>,
}

/// The event a request off the channel reports, heard at `observed_at`.
///
/// # Errors
///
/// When the request is of a version this app does not read, its payload cannot be redacted, or
/// what is left is not an event this app handles.
pub fn normalize_request(
    request: &HookIngressRequest,
    observed_at: Moment,
) -> Result<EventEnvelope, HookIngressError> {
    if request.schema_version != HookIngressRequest::CURRENT_SCHEMA_VERSION {
        return Err(HookIngressError::UnsupportedSchemaVersion(
            request.schema_version,
        ));
    }

    let captured = capture::redact(&request.declared_event, &request.payload)?;

    Ok(normalize(
        request.source,
        &captured.declared_event,
        &captured.payload,
        observed_at,
        RequestFacts {
            agent_process_id: request.agent_process_id,
            client_kind: request.client_kind,
            // Sanitised here and not where the request is read: the reader is a plain
            // decoder, and a cap applied anywhere before it would guard only what the app
            // produced itself and never what actually arrives.
            description: sanitized_description(request.description.as_ref()),
            tool_runs_in_background: request.tool_runs_in_background,
            background_work: request.background_work.clone(),
        },
    )?)
}

/// A session compacts one context at a time, so its compaction needs no identifier of its own
/// to be told apart from anything else in the same session.
pub const COMPACTION_ACTIVITY_ID: &str = "compaction";

/// What an MCP server's question is waited on as. No call of that name exists, so its answer
/// ends this one dialog and touches nothing in the session's list of calls.
pub const ELICITATION_ACTIVITY_ID: &str = "elicitation";

/// The event a redacted payload reports.
///
/// # Errors
///
/// When the payload names no session, the event is not one this app handles for this source,
/// or a tool event names no call.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per hook, and each is read beside the others"
)]
pub fn normalize(
    source: AgentSource,
    declared_event: &str,
    payload: &JsonValue,
    observed_at: Moment,
    facts: RequestFacts,
) -> Result<EventEnvelope, EventNormalizationError> {
    let Some(fields) = payload.as_object() else {
        return Err(EventNormalizationError::MissingSessionId);
    };
    let Some(session_id) = string("session_id", fields) else {
        return Err(EventNormalizationError::MissingSessionId);
    };
    let unsupported = || EventNormalizationError::UnsupportedEvent {
        source,
        name: declared_event.to_owned(),
    };
    let Some(hook) = HookEventName::from_name(declared_event) else {
        return Err(unsupported());
    };

    // Everything every branch has in common, filled once.
    let mut event = EventEnvelope::new(source, session_id, EventKind::SessionStarted, observed_at);
    event.description = facts.description;
    event.mode = string("permission_mode", fields).map(|mode| {
        if mode == "plan" {
            SessionMode::Plan
        } else {
            SessionMode::Standard
        }
    });
    event.agent_process_id = facts.agent_process_id;
    event.client_kind = facts.client_kind;
    event.forked_from_session_id = string("forked_from_session_id", fields).map(str::to_owned);

    let call = || {
        string("tool_use_id", fields)
            .map(str::to_owned)
            .ok_or(EventNormalizationError::MissingActivityId)
    };
    let subagent = || {
        ["agent_id", "subagent_id", "tool_use_id"]
            .into_iter()
            .find_map(|key| string(key, fields))
            .map(str::to_owned)
            .ok_or(EventNormalizationError::MissingActivityId)
    };

    match hook {
        HookEventName::SessionStart => {
            event.kind = EventKind::SessionStarted;
            event.started_as_copy = string("source", fields) == Some("fork");
        }
        HookEventName::SessionEnd => event.kind = EventKind::SessionEnded,
        HookEventName::UserPromptSubmit => event.kind = EventKind::TurnStarted,
        HookEventName::Stop => {
            event.kind = EventKind::TurnCompleted;
            // Capped here rather than where it was read, for the reason the redaction is run
            // twice: the sender is one way in and the channel is another, and only this side
            // is on both.
            event.background_work = facts.background_work.map(|mut kinds| {
                kinds.truncate(MAXIMUM_BACKGROUND_TASK_COUNT);
                kinds
            });
        }
        HookEventName::StopFailure => {
            let limited =
                source == AgentSource::Claude && string("error", fields) == Some("rate_limit");
            event.kind = if limited {
                EventKind::TurnRateLimited
            } else {
                EventKind::TurnFailed
            };
        }
        HookEventName::Interrupt => event.kind = EventKind::TurnInterrupted,
        HookEventName::PermissionRequest => {
            event.kind = EventKind::UserInputRequired;
            event.user_input_request_kind = Some(UserInputRequestKind::Approval);
        }
        HookEventName::PreToolUse => {
            event.activity_id = Some(call()?);
            let tool_name = string("tool_name", fields).unwrap_or("Tool");
            if tool_name == "AskUserQuestion" {
                event.kind = EventKind::UserInputRequired;
                event.user_input_request_kind = Some(UserInputRequestKind::Selection);
            } else {
                // A shell asked to run in the background is a different kind of work from a
                // shell the agent waits for, and it is the one case where the call's own
                // completion says nothing about whether the work is over.
                let runs_in_background =
                    facts.tool_runs_in_background == Some(true) && tool_name == "Bash";
                event.kind = EventKind::ActivityStarted;
                event.activity_kind = Some(if runs_in_background {
                    ActivityKind::BackgroundTask
                } else {
                    activity_kind_for_tool_named(tool_name)
                });
                event.activity_outlives_turn = runs_in_background;
                event.activity_outlives_its_call = runs_in_background;
            }
        }
        // A tool call ends in one of four ways, and only one of them is a success. A failure
        // and a refusal each report under a name of their own, and an interruption reports
        // nothing at all. All three that do report are the same fact to a monitor — this call
        // is over — so they normalize alike; the interrupted case is what the end of the turn
        // and the next prompt have to clean up.
        HookEventName::PostToolUse => {
            event.activity_id = Some(call()?);
            event.kind = EventKind::ActivityCompleted;
        }
        HookEventName::PostToolUseFailure | HookEventName::PermissionDenied => {
            event.activity_id = Some(call()?);
            event.kind = EventKind::ActivityFailed;
        }
        // Compaction has no tool call and so no identifier of one; one fixed identifier per
        // session is enough. The pair is deliberately not marked as outliving the turn: if
        // the end never arrives — compaction can fail — the end of the turn is what clears it.
        HookEventName::PreCompact => {
            event.kind = EventKind::ActivityStarted;
            event.activity_id = Some(COMPACTION_ACTIVITY_ID.to_owned());
            event.activity_kind = Some(ActivityKind::Compaction);
        }
        HookEventName::PostCompact => {
            event.kind = EventKind::ActivityCompleted;
            event.activity_id = Some(COMPACTION_ACTIVITY_ID.to_owned());
        }
        // An MCP server asking the person something. The hook arrives inside the server's own
        // tool call and names neither the agent nor, for a form, the question. So the dialog
        // is the main thread's, with one fixed identifier per session, as for compaction.
        // When some other hook answers the question instead, no result comes; the session's
        // next call, the end of its turn or its own record (ADR-0010) then ends the wait.
        HookEventName::Elicitation => {
            if source != AgentSource::Claude {
                return Err(unsupported());
            }
            event.kind = EventKind::UserInputRequired;
            event.activity_id = Some(ELICITATION_ACTIVITY_ID.to_owned());
            event.user_input_request_kind = Some(UserInputRequestKind::Elicitation);
        }
        HookEventName::ElicitationResult => {
            if source != AgentSource::Claude {
                return Err(unsupported());
            }
            event.kind = EventKind::ActivityCompleted;
            event.activity_id = Some(ELICITATION_ACTIVITY_ID.to_owned());
        }
        HookEventName::SubagentStart => {
            event.kind = EventKind::ActivityStarted;
            event.activity_id = Some(subagent()?);
            event.activity_kind = Some(ActivityKind::Subagent);
            event.activity_outlives_turn = true;
        }
        HookEventName::SubagentStop => {
            event.kind = EventKind::ActivityCompleted;
            event.activity_id = Some(subagent()?);
        }
    }

    // Every hook fired from inside a subagent names it, and the main thread's name none: read
    // once here rather than in the branches that want it.
    //
    // Nothing is its own parent. A subagent's start and stop report the subagent's own
    // identifier, and that same value is what its activity is identified by — so the one case
    // where the two are equal is the subagent itself, and it belongs to whoever spawned it.
    let declared_agent_id = string("agent_id", fields);
    event.agent_id = declared_agent_id
        .filter(|agent_id| event.activity_id.as_deref() != Some(agent_id))
        .map(str::to_owned);

    Ok(event)
}

/// What kind of work a tool call is, from its name alone.
///
/// The subagent tool is deliberately absent: a call to it is an ordinary tool call, in flight
/// for the moment it takes to hand back a handle. The subagent itself is described by its own
/// start and stop, which cover its whole life and land on the same session; naming both
/// counted one subagent as two.
///
/// Only a name the redaction lets through ever reaches this function; anything else arrives
/// as `<redacted>` and lands in the default. So a case added here for a name outside that
/// list would be dead code.
fn activity_kind_for_tool_named(tool_name: &str) -> ActivityKind {
    match tool_name {
        "Bash" => ActivityKind::Shell,
        _ => ActivityKind::Tool,
    }
}

fn string<'a>(key: &str, fields: &'a BTreeMap<String, JsonValue>) -> Option<&'a str> {
    fields.get(key).and_then(JsonValue::as_str)
}
