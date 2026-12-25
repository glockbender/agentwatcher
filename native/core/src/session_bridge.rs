//! What a shell asks of the engine about its rows beyond the engine's own methods, for one that
//! asks through the bridge: an event with everything it did, the transcripts' updates, the end of
//! an agent, and which session each agent process runs (`session_reach`, `transcript_updates`,
//! `supervisor_log`). Every answer carries the event log's lines, so the shell chooses no words.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{EventIngestionError, SessionStateEngine};
use crate::engine_bridge::{moment, optional, row_change};
use crate::event::EventEnvelope;
use crate::memory_files::{DiscoveredProcess, ProcessPairing};
use crate::process::DiscoveredAgentProcess;
use crate::session_reach::{
    AgentProcessPairs, ViewerQuestion, event_asks_for_viewer, recognised_rows, terminal_to_ask,
    viewer_question, watched_process,
};
use crate::supervisor_log::{agent_end_note, arrival_notes, unheard_agent_note, withdrawn_note};
use crate::transcript_updates;
use crate::transcript_watcher_bridge::UpdateForm;

/// One question or change, named by `call`.
#[derive(Deserialize)]
#[serde(tag = "call")]
pub(crate) enum Call {
    /// What a read of the transcripts found: `{"changed": …, "notes": […]}`.
    #[serde(rename = "applyTranscript")]
    ApplyTranscript { updates: Vec<UpdateForm> },
    /// The agent's process ended: `{"notes": […]}`, empty when there was nothing to end.
    #[serde(rename = "agentProcessEnded")]
    AgentProcessEnded { id: String, at: f64 },
    /// What finding the viewer of a background session needs, or `null` when it is not worth
    /// asking.
    #[serde(rename = "viewerQuestion")]
    ViewerQuestion {
        id: String,
        #[serde(rename = "evenIfKnown")]
        even_if_known: bool,
    },
    /// The rows built from a process whose session is known, by identifier, in order.
    #[serde(rename = "recognisedRows")]
    RecognisedRows,
    /// The rows whose terminal is worth asking the system about, in order, with the process that
    /// holds it.
    #[serde(rename = "terminalsToAsk")]
    TerminalsToAsk,
    /// The remembered waits whose session no read was started for are given up.
    #[serde(rename = "giveUpUnreadWaits")]
    GiveUpUnreadWaits { read: BTreeSet<String> },
    /// The pairings the last launch wrote down.
    #[serde(rename = "setAgentProcesses")]
    SetAgentProcesses { pairings: Vec<ProcessPairing> },
    /// The row's session runs in its agent process. `{"ask": number}` while the process's start
    /// is wanted, which `started` then answers, and `null` when it is done.
    #[serde(rename = "rememberAgentProcess")]
    RememberAgentProcess {
        id: String,
        #[serde(default)]
        started: Option<Started>,
    },
}

/// When a process started, `null` when there is none under its number.
#[derive(Deserialize)]
pub(crate) struct Started {
    #[serde(default)]
    at: Option<f64>,
}

impl Call {
    pub(crate) fn run(
        self,
        engine: &mut SessionStateEngine,
        pairs: &mut AgentProcessPairs,
    ) -> Option<Value> {
        Some(match self {
            Self::ApplyTranscript { updates } => {
                // One update that cannot be read costs its session alone: the reader has moved
                // past all of them, and none is read again.
                let updates: Vec<_> = updates.into_iter().filter_map(UpdateForm::update).collect();
                let mut notes = Vec::new();
                let changed = transcript_updates::apply(engine, &updates, &mut notes);
                json!({ "changed": changed, "notes": notes })
            }
            Self::AgentProcessEnded { id, at } => {
                let end = engine.agent_process_ended(&id, moment(at)?);
                json!({ "notes": end.iter().map(agent_end_note).collect::<Vec<_>>() })
            }
            Self::ViewerQuestion { id, even_if_known } => {
                viewer_value(viewer_question(engine.snapshots(), &id, even_if_known).as_ref())
            }
            Self::RecognisedRows => json!(
                recognised_rows(engine.snapshots())
                    .iter()
                    .map(|row| row.id())
                    .collect::<Vec<_>>()
            ),
            Self::TerminalsToAsk => {
                let mut asked: Vec<_> = engine
                    .snapshots()
                    .values()
                    .filter_map(|row| Some((row, terminal_to_ask(row)?)))
                    .collect();
                asked.sort_by_key(|(row, _)| row.arrival_index);
                asked
                    .iter()
                    .map(|(row, process_id)| json!({ "id": row.id(), "processID": process_id }))
                    .collect()
            }
            Self::GiveUpUnreadWaits { read } => {
                engine.give_up_unread_waits(&read);
                Value::Null
            }
            Self::SetAgentProcesses { pairings } => {
                *pairs = AgentProcessPairs::remembered(
                    pairings.into_iter().filter_map(ProcessPairing::pairing),
                );
                Value::Null
            }
            Self::RememberAgentProcess { id, started } => {
                let mut asked = None;
                let answered = started.is_some();
                let at = optional(started.and_then(|started| started.at), moment).ok()?;
                if let Some(row) = engine.snapshot(&id) {
                    pairs.remember(row, |process_id| {
                        asked = Some(process_id);
                        at
                    });
                }
                match asked {
                    Some(process_id) if !answered => json!({ "ask": process_id }),
                    _ => Value::Null,
                }
            }
        })
    }
}

/// An event and everything it did: `{"change": …, "notes": […], "viewer": …}`, the last what
/// finding the terminal of its row needs, or `null` when it is not to be looked for. Beside them
/// `watchedProcessID`, the process its row is watched by, and `newPair`, the process whose start
/// `rememberAgentProcess` wants, so that a hook that changes neither costs no more questions. A
/// refused event answers `{"unsupportedSchemaVersion": …}`.
pub(crate) fn receive(
    engine: &mut SessionStateEngine,
    pairs: &AgentProcessPairs,
    event: &EventEnvelope,
) -> Option<Value> {
    let change = match engine.receive(event) {
        Ok(change) => change,
        Err(EventIngestionError::UnsupportedSchemaVersion(version)) => {
            return Some(json!({ "unsupportedSchemaVersion": version }));
        }
    };
    let viewer = change
        .row
        .as_ref()
        .filter(|_| event_asks_for_viewer(event))
        .and_then(|row| viewer_question(engine.snapshots(), row.id(), false));
    Some(json!({
        "change": row_change(&change)?,
        "notes": arrival_notes(event, &change),
        "viewer": viewer_value(viewer.as_ref()),
        "watchedProcessID": change.row.as_ref().and_then(watched_process),
        "newPair": change.row.as_ref().and_then(|row| pairs.new_pair(row)),
    }))
}

/// The live agents against the rows: `{"added": …, "removedIDs": …, "notes": […]}`. The pairings
/// of the processes that are gone go with them.
pub(crate) fn reconcile(
    engine: &mut SessionStateEngine,
    pairs: &mut AgentProcessPairs,
    processes: Vec<DiscoveredProcess>,
) -> Option<Value> {
    let live = processes
        .into_iter()
        .map(DiscoveredProcess::process)
        .collect::<Option<Vec<_>>>()?;
    pairs.keep_live(
        &live
            .iter()
            .map(DiscoveredAgentProcess::process_label)
            .collect(),
    );
    let live: Vec<_> = live
        .iter()
        .map(|process| pairs.recognised(process))
        .collect();
    let change = engine.reconcile_discovered_processes(&live);
    let notes: Vec<String> = change
        .removed_ids
        .iter()
        .map(|id| withdrawn_note(id))
        .chain(change.added.iter().map(unheard_agent_note))
        .collect();
    let mut answer = crate::engine_bridge::process_change(&change)?;
    answer
        .as_object_mut()?
        .insert("notes".to_owned(), json!(notes));
    Some(answer)
}

/// Every pairing, as `sessions-remembered.json` spells them.
pub(crate) fn pairings(pairs: &AgentProcessPairs) -> Option<Value> {
    let pairings = pairs
        .records()
        .map(ProcessPairing::of)
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_value(pairings).ok()
}

fn viewer_value(question: Option<&ViewerQuestion>) -> Value {
    question.map_or(Value::Null, |question| {
        json!({
            "processID": question.process_id,
            "runningOtherRows": question.running_other_rows,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::EngineBridge;

    const NOW: f64 = 800_000_000.0;

    fn ask(bridge: &mut EngineBridge, command: &Value) -> Value {
        serde_json::from_slice(&bridge.call(command.to_string().as_bytes()).unwrap()).unwrap()
    }

    fn event(session: &str, kind: &str, process_id: i32, at: f64) -> Value {
        json!({ "op": "receive", "event": {
            "schemaVersion": 1, "source": "claude", "sessionID": session, "observedAt": at,
            "kind": kind, "activityOutlivesTurn": false, "activityOutlivesItsCall": false,
            "startedAsCopy": false, "agentProcessID": process_id, "clientKind": "background",
        }})
    }

    fn session(call: &str, mut arguments: Value) -> Value {
        arguments["op"] = json!("session");
        arguments["call"] = json!(call);
        arguments
    }

    fn live(process_id: i32) -> Value {
        json!({ "op": "reconcileDiscoveredProcesses", "processes": [
            { "source": "claude", "processID": process_id, "startedAt": NOW - 100.0 },
        ] })
    }

    /// The row of a background session and another session's, which names a process of its own.
    fn background() -> (EngineBridge, Value) {
        let mut bridge = EngineBridge::new();
        ask(&mut bridge, &event("other", "turnStarted", 51, NOW));
        let landed = ask(&mut bridge, &event("job", "turnStarted", 50, NOW));
        (bridge, landed["result"].clone())
    }

    #[test]
    fn an_event_says_whose_viewer_to_look_for() {
        let (mut bridge, landed) = background();
        assert_eq!(
            landed["viewer"],
            json!({ "processID": 50, "runningOtherRows": [51] })
        );
        let question = |even: bool| {
            session(
                "viewerQuestion",
                json!({ "id": "claude:job", "evenIfKnown": even }),
            )
        };
        ask(
            &mut bridge,
            &json!({ "op": "setViewer", "id": "claude:job", "processID": 60 }),
        );
        assert_eq!(ask(&mut bridge, &question(false))["result"], Value::Null);
        assert_eq!(
            ask(&mut bridge, &question(true))["result"]["processID"],
            50,
            "asked again on restore"
        );
        let mut start = event("fresh", "sessionStarted", 52, NOW);
        start["event"]["clientKind"] = json!("cli");
        let started = ask(&mut bridge, &start);
        assert_eq!(started["result"]["viewer"], Value::Null);
    }

    /// What the app does after every hook comes with the event, so a hook that brings nothing new
    /// asks nothing more.
    #[test]
    fn an_event_says_which_process_to_watch_and_whether_its_pairing_is_new() {
        let (mut bridge, landed) = background();
        assert_eq!(landed["watchedProcessID"], 50);
        assert_eq!(landed["newPair"], 50);
        let started = json!({ "id": "claude:job", "started": { "at": NOW - 100.0 } });
        ask(&mut bridge, &session("rememberAgentProcess", started));
        let again = ask(&mut bridge, &event("job", "turnCompleted", 50, NOW + 1.0));
        assert_eq!(again["result"]["watchedProcessID"], 50);
        assert_eq!(again["result"]["newPair"], Value::Null);
        let mut thread = event("thread", "turnStarted", 70, NOW);
        thread["event"]["source"] = json!("codex");
        thread["event"]["clientKind"] = json!("desktop");
        let app = ask(&mut bridge, &thread);
        assert_eq!(
            app["result"]["watchedProcessID"],
            Value::Null,
            "the app is watched instead"
        );
        assert_eq!(app["result"]["newPair"], Value::Null);
    }

    #[test]
    fn a_pairing_asks_for_the_start_once_and_names_the_next_scans_row() {
        let (mut bridge, _) = background();
        let remember = |started: Value| {
            session(
                "rememberAgentProcess",
                json!({ "id": "claude:job", "started": started }),
            )
        };
        let asked = ask(&mut bridge, &remember(Value::Null));
        assert_eq!(asked["result"], json!({ "ask": 50 }));
        assert!(asked.get("agentProcesses").is_none(), "nothing paired yet");
        let paired = ask(&mut bridge, &remember(json!({ "at": NOW - 100.0 })));
        assert_eq!(paired["result"], Value::Null);
        assert_eq!(paired["agentProcesses"][0]["sessionLabel"], "job");
        let again = ask(&mut bridge, &remember(Value::Null));
        assert_eq!(again["result"], Value::Null, "known already");

        ask(
            &mut bridge,
            &json!({ "op": "removeSession", "id": "claude:job" }),
        );
        let found = ask(&mut bridge, &live(50));
        assert_eq!(found["result"]["added"][0]["id"], "claude:job");
        assert_eq!(
            found["result"]["notes"][0],
            "Claude · claude:job · agent running, nothing heard from it"
        );
        let rows = ask(&mut bridge, &session("recognisedRows", json!({})));
        assert_eq!(rows["result"], json!(["claude:job"]));

        let gone = ask(
            &mut bridge,
            &json!({ "op": "reconcileDiscoveredProcesses", "processes": [] }),
        );
        assert_eq!(gone["agentProcesses"], json!([]));
        assert_eq!(gone["result"]["removedIDs"], json!(["claude:job"]));
        assert_eq!(
            gone["result"]["notes"][0],
            "Claude · claude:job · agent gone; row withdrawn"
        );
    }

    #[test]
    fn the_pairings_of_the_last_launch_are_known_to_the_first_scan() {
        let mut bridge = EngineBridge::new();
        let pairing = json!({ "source": "claude", "processID": 70, "startedAt": NOW - 100.0,
            "sessionLabel": "known" });
        ask(
            &mut bridge,
            &session("setAgentProcesses", json!({ "pairings": [pairing] })),
        );
        let found = ask(&mut bridge, &live(70));
        assert_eq!(found["result"]["added"][0]["id"], "claude:known");
        assert!(found.get("agentProcesses").is_none(), "none was forgotten");
    }

    #[test]
    fn what_a_transcript_says_answers_with_its_lines() {
        let (mut bridge, _) = background();
        let update = |id: &str| {
            json!({ "sessionID": id, "facts": [{ "turnInterrupted": { "at": NOW + 5.0 } }],
                "fault": null, "faultDetail": null, "newestRecordAt": NOW + 5.0,
                "signals": { "gitBranch": "main" }, "description": null, "waitEvidence": null })
        };
        let applied = ask(
            &mut bridge,
            &session(
                "applyTranscript",
                json!({ "updates": [update("claude:job"), update("claude:gone")] }),
            ),
        );
        assert_eq!(applied["result"]["changed"], true);
        assert_eq!(applied["changed"][0]["gitBranch"], "main");
        assert_eq!(
            applied["result"]["notes"],
            json!([
                "Claude · claude:job · transcript · turn interrupted",
                "claude:gone · transcript · refused turn interrupted — no such session",
            ])
        );
    }

    #[test]
    fn the_end_of_an_agent_closes_its_session_and_says_so() {
        let (mut bridge, _) = background();
        let end = session(
            "agentProcessEnded",
            json!({ "id": "claude:job", "at": NOW + 1.0 }),
        );
        let ended = ask(&mut bridge, &end);
        assert_eq!(
            ended["result"]["notes"],
            json!(["Claude · claude:job · session closed"])
        );
        assert_eq!(
            ask(&mut bridge, &end)["result"]["notes"],
            json!([]),
            "closed already"
        );
    }

    #[test]
    fn only_a_terminal_not_marked_yet_is_asked_about() {
        let mut bridge = EngineBridge::new();
        let mut in_terminal = event("s", "turnStarted", 80, NOW);
        in_terminal["event"]["clientKind"] = json!("cli");
        ask(&mut bridge, &in_terminal);
        ask(&mut bridge, &event("job", "turnStarted", 81, NOW));
        let question = session("terminalsToAsk", json!({}));
        assert_eq!(
            ask(&mut bridge, &question)["result"],
            json!([{ "id": "claude:s", "processID": 80 }])
        );
        ask(
            &mut bridge,
            &json!({ "op": "markTerminalClosed", "id": "claude:s" }),
        );
        assert_eq!(ask(&mut bridge, &question)["result"], json!([]));
    }
}
