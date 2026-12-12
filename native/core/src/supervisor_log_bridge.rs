//! What the event log says about sessions, for a shell that asks through the bridge
//! (`supervisor_log`).
//!
//! Every line here names its session by the label alone, so a session crosses as its identifier
//! and the bridge stands a snapshot up around it: a note that read more of the row would need the
//! row itself sent, and would say so here.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::capture::HookCaptureError;
use crate::engine::{EventIngestionError, Withholding};
use crate::engine_bridge::Fact;
use crate::event::{EventEnvelope, EventKind, EventNormalizationError, HookIngressError};
use crate::memory_files::Fault;
use crate::session::{MonitoringFault, SessionSnapshot};
use crate::supervisor_log::{
    UNREADABLE, continued_note, fault_note, ingestion_refusal, label_of_id, refusal,
    refused_fact_note, refused_note, release_note, terminal_closed_note, transcript_fact_note,
    unnamed_copy_note, viewer_found_note, viewer_gone_note, withheld_note,
};
use crate::time::Moment;
use crate::wire::AgentSource;

/// One line about a session, named by what it tells.
#[derive(Deserialize)]
#[serde(tag = "kind")]
pub(crate) enum Note {
    #[serde(rename = "withheld")]
    Withheld {
        source: AgentSource,
        #[serde(rename = "sessionLabel")]
        session_label: String,
        #[serde(default)]
        withheld: Option<String>,
    },
    #[serde(rename = "continued")]
    Continued {
        id: String,
        #[serde(rename = "inBackground")]
        in_background: bool,
        #[serde(rename = "foldedOwnRow")]
        folded_own_row: bool,
    },
    #[serde(rename = "released")]
    Released {
        id: String,
        #[serde(rename = "copyCount")]
        copy_count: usize,
        #[serde(rename = "rowWasClosed")]
        row_was_closed: bool,
    },
    #[serde(rename = "unnamedCopy")]
    UnnamedCopy { id: String },
    #[serde(rename = "terminalClosed")]
    TerminalClosed { id: String },
    #[serde(rename = "viewerGone")]
    ViewerGone { id: String },
    #[serde(rename = "viewerFound")]
    ViewerFound { id: String },
    #[serde(rename = "refused")]
    Refused {
        source: AgentSource,
        refusal: Refusal,
    },
    #[serde(rename = "transcriptFact")]
    TranscriptFact { id: String, fact: Fact },
    #[serde(rename = "refusedFact")]
    RefusedFact {
        #[serde(rename = "sessionID")]
        session_id: String,
        fact: Fact,
    },
    #[serde(rename = "fault")]
    Fault {
        id: String,
        #[serde(default)]
        fault: Option<Fault>,
        #[serde(default)]
        detail: Option<String>,
    },
}

/// Why an event was refused, in the form the core's refused answer spells it
/// (`core-ffi/src/event.rs`), plus `ingestion` for the engine's own refusal. Any other kind is an
/// error neither side can name.
#[derive(Deserialize)]
pub(crate) struct Refusal {
    kind: String,
    #[serde(default)]
    version: Option<i64>,
    #[serde(default)]
    source: Option<AgentSource>,
    #[serde(default)]
    name: Option<String>,
}

impl Refusal {
    fn words(self) -> String {
        let error = match (self.kind.as_str(), self.version, self.source) {
            ("unsupportedSchemaVersion", Some(version), _) => {
                HookIngressError::UnsupportedSchemaVersion(version)
            }
            ("ingestion", Some(version), _) => {
                return ingestion_refusal(&EventIngestionError::UnsupportedSchemaVersion(version));
            }
            ("expectedJSONObject", ..) => {
                HookIngressError::Capture(HookCaptureError::ExpectedJsonObject)
            }
            ("unsupportedDeclaredEvent", ..) => {
                HookIngressError::Capture(HookCaptureError::UnsupportedDeclaredEvent)
            }
            ("unsupportedEvent", _, Some(source)) => {
                HookIngressError::Normalization(EventNormalizationError::UnsupportedEvent {
                    source,
                    name: self.name.unwrap_or_default(),
                })
            }
            ("missingSessionID", ..) => {
                HookIngressError::Normalization(EventNormalizationError::MissingSessionId)
            }
            ("missingActivityID", ..) => {
                HookIngressError::Normalization(EventNormalizationError::MissingActivityId)
            }
            _ => return UNREADABLE.to_owned(),
        };
        refusal(&error)
    }
}

/// A snapshot standing for the session named `id`: all a line reads of it is its label.
fn session(id: &str) -> SessionSnapshot {
    let source =
        AgentSource::named(id.split(':').next().unwrap_or(id)).unwrap_or(AgentSource::Claude);
    SessionSnapshot::new(id, source, 0, Moment::from_unix_seconds(0))
}

fn withholding(name: &str) -> Option<Withholding> {
    match name {
        "announcedItself" => Some(Withholding::AnnouncedItself),
        "endedWithoutWorking" => Some(Withholding::EndedWithoutWorking),
        "endedAfterItsRowWasDismissed" => Some(Withholding::EndedAfterItsRowWasDismissed),
        _ => None,
    }
}

/// The name every line about the session `id` starts with.
pub(crate) fn label(id: &str) -> Value {
    json!(label_of_id(id))
}

/// The line a note tells, or `None` when it names a kind of fact or withholding the core does not
/// know.
pub(crate) fn note(note: Note) -> Option<Value> {
    let line = match note {
        Note::Withheld {
            source,
            session_label,
            withheld,
        } => {
            let withheld = match withheld {
                Some(name) => Some(withholding(&name)?),
                None => None,
            };
            let event = EventEnvelope::new(
                source,
                &session_label,
                EventKind::SessionStarted,
                Moment::from_unix_seconds(0),
            );
            withheld_note(&event, withheld)
        }
        Note::Continued {
            id,
            in_background,
            folded_own_row,
        } => continued_note(&session(&id), in_background, folded_own_row),
        Note::Released {
            id,
            copy_count,
            row_was_closed,
        } => release_note(&session(&id), copy_count, row_was_closed),
        Note::UnnamedCopy { id } => unnamed_copy_note(&session(&id)),
        Note::TerminalClosed { id } => terminal_closed_note(&session(&id)),
        Note::ViewerGone { id } => viewer_gone_note(&session(&id)),
        Note::ViewerFound { id } => viewer_found_note(&session(&id)),
        Note::Refused { source, refusal } => refused_note(source, &refusal.words()),
        Note::TranscriptFact { id, fact } => transcript_fact_note(&session(&id), &fact.fact()?),
        Note::RefusedFact { session_id, fact } => refused_fact_note(&session_id, &fact.fact()?),
        Note::Fault { id, fault, detail } => fault_note(
            &session(&id),
            fault.map(MonitoringFault::from),
            detail.as_deref(),
        ),
    };
    Some(json!(line))
}
