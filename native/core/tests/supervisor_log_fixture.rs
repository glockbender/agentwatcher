//! What the event log says about sessions, against what the Swift app wrote:
//! `Fixtures/SupervisorLog/notes.json`, recorded by `SupervisorLogFixtureTests` on macOS 27.2
//! by the app's own rules before they moved to the core (step 3.6 of the Windows plan). Every line
//! is compared as Swift left it, except the differences listed in `KNOWN`.

mod support;

use std::cell::RefCell;

use agent_watch_core::engine::{EventIngestionError, Withholding};
use agent_watch_core::event::{EventEnvelope, EventKind};
use agent_watch_core::session::ActivityKind;
use agent_watch_core::supervisor_log::{
    UNREADABLE, continued_note, fault_note, ingestion_refusal, label_of_id, refusal,
    refused_fact_note, refused_note, release_note, terminal_closed_note, transcript_fact_note,
    unnamed_copy_note, viewer_found_note, viewer_gone_note, withheld_note,
};
use agent_watch_core::time::Moment;
use agent_watch_core::wire::AgentSource;
use agent_watch_core::{
    EventNormalizationError, HookCaptureError, HookIngressError, MonitoringFault, SessionSnapshot,
    TranscriptFact,
};
use serde_json::Value;

/// Lines where the core and Swift differ on purpose, by the identifier they name: a prefix that
/// names no agent. Swift capitalizes whatever stands before the colon; the core writes an
/// agent's name and leaves anything else as it is. No identifier the app makes looks like these.
const KNOWN: &[(&str, &str, &str)] = &[
    ("nocolon", "Nocolon · nocolon", "nocolon · nocolon"),
    ("gemini:x", "Gemini · gemini:x", "gemini · gemini:x"),
    ("CLAUDE:x", "Claude · CLAUDE:x", "CLAUDE · CLAUDE:x"),
    ("über:x", "Über · über:x", "über · über:x"),
];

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

/// Each line of one kind, with the line the core writes for its input beside the recorded one.
fn each(
    notes: &Value,
    kind: &str,
    count: usize,
    used: &RefCell<Vec<&str>>,
    write: impl Fn(&Value) -> String,
) {
    let lines = notes[kind]
        .as_array()
        .unwrap_or_else(|| panic!("no {kind}"));
    assert_eq!(lines.len(), count, "{kind}");
    for line in lines {
        let input = &line["input"];
        let recorded = text(&line["line"]);
        let expected = match KNOWN
            .iter()
            .find(|(id, swift, _)| input["id"].as_str() == Some(id) && *swift == recorded)
        {
            Some((id, _, core)) => {
                used.borrow_mut().push(id);
                *core
            }
            None => recorded,
        };
        assert_eq!(write(input), expected, "{kind}: {input}");
    }
}

fn withholding(name: Option<&str>) -> Option<Withholding> {
    match name? {
        "announcedItself" => Some(Withholding::AnnouncedItself),
        "endedWithoutWorking" => Some(Withholding::EndedWithoutWorking),
        "endedAfterItsRowWasDismissed" => Some(Withholding::EndedAfterItsRowWasDismissed),
        other => panic!("a withholding the test does not know: {other}"),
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

fn fact(input: &Value) -> TranscriptFact {
    let at = Moment::from_unix_seconds(0);
    let activity_id = "call_1".to_owned();
    match text(&input["fact"]) {
        "codexQuestionAsked" => TranscriptFact::CodexQuestionAsked { activity_id, at },
        "codexQuestionAnswered" => TranscriptFact::CodexQuestionAnswered { activity_id, at },
        "codexTextSubmitted" => TranscriptFact::CodexTextSubmitted { at },
        "callStarted" => TranscriptFact::CallStarted {
            activity_id,
            kind: ActivityKind::named(text(&input["kind"])).expect("an activity the core spells"),
            at,
        },
        "callReturned" => TranscriptFact::CallReturned { activity_id, at },
        "callFailed" => TranscriptFact::CallFailed { activity_id, at },
        "workEnded" => TranscriptFact::WorkEnded { activity_id, at },
        "turnInterrupted" => TranscriptFact::TurnInterrupted { at },
        "turnRateLimited" => TranscriptFact::TurnRateLimited { at },
        "turnFailed" => TranscriptFact::TurnFailed { at },
        other => panic!("a fact the test does not know: {other}"),
    }
}

fn fault(name: Option<&str>) -> Option<MonitoringFault> {
    match name? {
        "transcriptNotFound" => Some(MonitoringFault::TranscriptNotFound),
        "transcriptUnreadable" => Some(MonitoringFault::TranscriptUnreadable),
        "transcriptResynchronized" => Some(MonitoringFault::TranscriptResynchronized),
        "unexplainedSilence" => Some(MonitoringFault::UnexplainedSilence),
        other => panic!("a fault the test does not know: {other}"),
    }
}

#[test]
fn every_line_about_a_session_is_as_in_swift() {
    let notes = notes();
    let used = RefCell::new(Vec::new());
    each(&notes, "labels", 11, &used, |input| {
        label_of_id(text(&input["id"]))
    });
    each(&notes, "withheld", 12, &used, |input| {
        let event = EventEnvelope::new(
            source(&input["source"]),
            text(&input["sessionLabel"]),
            EventKind::SessionStarted,
            Moment::from_unix_seconds(0),
        );
        withheld_note(&event, withholding(input["withheld"].as_str()))
    });
    each(&notes, "continued", 4, &used, |input| {
        continued_note(
            &session(text(&input["id"])),
            input["inBackground"].as_bool().expect("inBackground"),
            input["foldedOwnRow"].as_bool().expect("foldedOwnRow"),
        )
    });
    each(&notes, "releases", 6, &used, |input| {
        release_note(
            &session(text(&input["id"])),
            usize::try_from(input["copyCount"].as_u64().expect("copyCount")).expect("count"),
            input["rowWasClosed"].as_bool().expect("rowWasClosed"),
        )
    });
    each(&notes, "unnamedCopies", 2, &used, |input| {
        unnamed_copy_note(&session(text(&input["id"])))
    });
    each(&notes, "terminalsClosed", 1, &used, |input| {
        terminal_closed_note(&session(text(&input["id"])))
    });
    each(&notes, "viewersGone", 1, &used, |input| {
        viewer_gone_note(&session(text(&input["id"])))
    });
    each(&notes, "viewersFound", 1, &used, |input| {
        viewer_found_note(&session(text(&input["id"])))
    });
    each(&notes, "refused", 62, &used, |input| {
        refused_note(source(&input["source"]), &refusal_words(&input["refusal"]))
    });
    each(&notes, "transcriptFacts", 16, &used, |input| {
        transcript_fact_note(&session(text(&input["id"])), &fact(&input["fact"]))
    });
    each(&notes, "refusedFacts", 16, &used, |input| {
        refused_fact_note(text(&input["id"]), &fact(&input["fact"]))
    });
    each(&notes, "faults", 15, &used, |input| {
        fault_note(
            &session(text(&input["id"])),
            fault(input["fault"].as_str()),
            input["detail"].as_str(),
        )
    });
    assert_eq!(
        ActivityKind::ALL.len() + 9,
        16,
        "a kind of call the fixture does not list"
    );
    let mut used = used.into_inner();
    used.sort_unstable();
    used.dedup();
    let mut known: Vec<&str> = KNOWN.iter().map(|(id, _, _)| *id).collect();
    known.sort_unstable();
    assert_eq!(
        used, known,
        "every known difference turns up, and only those"
    );
}
