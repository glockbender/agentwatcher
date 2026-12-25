//! What the event log says about sessions, against `Fixtures/SupervisorLog/notes.json`:
//! `SupervisorLogFixtureTests` records it on a Mac from this core's answers and holds the app to it.

mod support;

use agent_watch_core::engine::EventIngestionError;
use agent_watch_core::supervisor_log::{
    UNREADABLE, beacon_reset_note, desktop_app_closed_note, dialog_gone_note, ended_as_asked_note,
    ingestion_refusal, label_of_id, no_signal_note, refusal, refused_note, removed_note,
    restored_note, settings_kept_note, terminal_closed_note, viewer_found_note, viewer_gone_note,
};
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::{
    EventNormalizationError, HookCaptureError, HookIngressError, SessionSnapshot,
};
use serde_json::Value;

fn notes() -> Value {
    let path = support::fixture("SupervisorLog/notes.json");
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).expect("JSON")
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a text: {value:?}"))
}

fn source(value: &Value) -> AgentSource {
    serde_json::from_value(value.clone()).expect("source")
}

fn session(id: &str) -> SessionSnapshot {
    let source = if id.starts_with("codex") {
        AgentSource::Codex
    } else {
        AgentSource::Claude
    };
    SessionSnapshot::new(id, source, 0, Moment::from_unix_seconds(0))
}

/// Each line of one kind against the line the core writes for its input.
fn each(notes: &Value, kind: &str, count: usize, write: impl Fn(&Value) -> String) {
    let lines = notes[kind]
        .as_array()
        .unwrap_or_else(|| panic!("no {kind}"));
    assert_eq!(lines.len(), count, "{kind}");
    for line in lines {
        let input = &line["input"];
        assert_eq!(write(input), text(&line["line"]), "{kind}: {input}");
    }
}

/// The words for a refusal in the form the core's refused answer spells it.
fn refusal_words(refused: &Value) -> String {
    let version = || refused["version"].as_i64().expect("version");
    let error = match text(&refused["kind"]) {
        "unsupportedSchemaVersion" => HookIngressError::UnsupportedSchemaVersion(version()),
        "ingestion" => {
            return ingestion_refusal(&EventIngestionError::UnsupportedSchemaVersion(version()));
        }
        "expectedJSONObject" => HookIngressError::Capture(HookCaptureError::ExpectedJsonObject),
        "unsupportedDeclaredEvent" => {
            HookIngressError::Capture(HookCaptureError::UnsupportedDeclaredEvent)
        }
        "unsupportedEvent" => {
            HookIngressError::Normalization(EventNormalizationError::UnsupportedEvent {
                source: source(&refused["source"]),
                name: text(&refused["name"]).to_owned(),
            })
        }
        "missingSessionID" => {
            HookIngressError::Normalization(EventNormalizationError::MissingSessionId)
        }
        "missingActivityID" => {
            HookIngressError::Normalization(EventNormalizationError::MissingActivityId)
        }
        _ => return UNREADABLE.to_owned(),
    };
    refusal(&error)
}

#[test]
fn every_line_about_a_session_is_what_was_recorded() {
    let notes = notes();
    each(&notes, "labels", 11, |input| {
        label_of_id(text(&input["id"]))
    });
    each(&notes, "terminalsClosed", 1, |input| {
        terminal_closed_note(&session(text(&input["id"])))
    });
    each(&notes, "viewersGone", 1, |input| {
        viewer_gone_note(&session(text(&input["id"])))
    });
    each(&notes, "viewersFound", 1, |input| {
        viewer_found_note(&session(text(&input["id"])))
    });
    each(&notes, "refused", 62, |input| {
        refused_note(source(&input["source"]), &refusal_words(&input["refusal"]))
    });
    let row = |input: &Value| session(text(&input["id"]));
    each(&notes, "removed", 1, |input| removed_note(&row(input)));
    each(&notes, "endedAsAsked", 1, |input| {
        ended_as_asked_note(&row(input))
    });
    each(&notes, "beaconsReset", 1, |input| {
        beacon_reset_note(&row(input))
    });
    each(&notes, "dialogsGone", 1, |input| {
        dialog_gone_note(&row(input))
    });
    each(&notes, "silent", 1, |input| no_signal_note(&row(input)));
    let count = |value: &Value| usize::try_from(value.as_u64().expect("a count")).expect("count");
    each(&notes, "desktopAppsClosed", 2, |input| {
        desktop_app_closed_note(source(&input["source"]), count(&input["sessions"]))
    });
    each(&notes, "restored", 2, |input| {
        restored_note(count(&input["restored"]), count(&input["remembered"]))
    });
    each(&notes, "settingsKept", 1, |input| {
        settings_kept_note(text(&input["id"]))
    });
}
