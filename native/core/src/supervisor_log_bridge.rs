//! What the event log says about sessions, for a shell that asks through the bridge
//! (`supervisor_log`).
//!
//! Every line here names its session by the label alone, so a session crosses as its identifier
//! and the bridge stands a snapshot up around it: a note that read more of the row would need the
//! row itself sent, and would say so here.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::capture::HookCaptureError;
use crate::engine::EventIngestionError;
use crate::event::{EventNormalizationError, HookIngressError};
use crate::session::SessionSnapshot;
use crate::supervisor_log::{
    UNREADABLE, beacon_reset_note, desktop_app_closed_note, dialog_gone_note, ended_as_asked_note,
    ingestion_refusal, label_of_id, no_signal_note, refusal, refused_note, removed_note,
    restored_note, settings_kept_note, terminal_closed_note, viewer_found_note, viewer_gone_note,
};
use crate::time::Moment;
use crate::wire::AgentSource;

/// One line about a session, named by what it tells.
#[derive(Deserialize)]
#[serde(tag = "kind")]
pub(crate) enum Note {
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
    /// The person took the row away.
    #[serde(rename = "removed")]
    Removed { id: String },
    #[serde(rename = "endedAsAsked")]
    EndedAsAsked { id: String },
    #[serde(rename = "beaconReset")]
    BeaconReset { id: String },
    #[serde(rename = "dialogGone")]
    DialogGone { id: String },
    #[serde(rename = "noSignal")]
    NoSignal { id: String },
    #[serde(rename = "desktopAppClosed")]
    DesktopAppClosed {
        source: AgentSource,
        sessions: usize,
    },
    #[serde(rename = "restored")]
    Restored { restored: usize, remembered: usize },
    /// The name an unreadable settings file was kept under.
    #[serde(rename = "settingsKept")]
    SettingsKept { name: String },
}

/// Why an event was refused, in the form the core's refused answer spells it
/// (`event_bridge`), plus `ingestion` for the engine's own refusal. Any other kind is an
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
    pub(crate) fn words(self) -> String {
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

/// The name every line about the session `id` starts with.
pub(crate) fn label(id: &str) -> Value {
    json!(label_of_id(id))
}

/// The line a note tells.
pub(crate) fn note(note: Note) -> Value {
    json!(match note {
        Note::TerminalClosed { id } => terminal_closed_note(&session(&id)),
        Note::ViewerGone { id } => viewer_gone_note(&session(&id)),
        Note::ViewerFound { id } => viewer_found_note(&session(&id)),
        Note::Refused { source, refusal } => refused_note(source, &refusal.words()),
        Note::Removed { id } => removed_note(&session(&id)),
        Note::EndedAsAsked { id } => ended_as_asked_note(&session(&id)),
        Note::BeaconReset { id } => beacon_reset_note(&session(&id)),
        Note::DialogGone { id } => dialog_gone_note(&session(&id)),
        Note::NoSignal { id } => no_signal_note(&session(&id)),
        Note::DesktopAppClosed { source, sessions } => desktop_app_closed_note(source, sessions),
        Note::Restored {
            restored,
            remembered,
        } => restored_note(restored, remembered),
        Note::SettingsKept { name } => settings_kept_note(&name),
    })
}
