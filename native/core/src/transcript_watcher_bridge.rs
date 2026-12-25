//! The transcript watcher's bookkeeping (`transcript_watcher`) driven by JSON calls from the
//! Swift app (ADR-0032).
//!
//! The watcher remembers its rows, its reads and its timer between calls, so it lives on the
//! engine bridge, one bridge for each watcher, as the resource monitor's schedule does. A call
//! names a method of `TranscriptWatcher` under `call`; the answer is what the caller has to do,
//! in order, and what it keeps a copy of: the file found for each row, the newest quota read
//! from the default Codex folder, the armed timer and whether a read is under way. The last two
//! are for a caller that lost an answer: the watcher moved on, and the caller learns where to.
//!
//! A row the core cannot read — a moment it does not hold — is left out of the rows, rather
//! than refusing the call: the other rows are still watched.
//!
//! A found file crosses as its path. Finding, reading and asking a file stay with the caller,
//! which hands each job's result back to `finish`. A result that does not convert is left out,
//! as one a cancelled read never produced: `finish` still ends the read, so a result this
//! version cannot take does not leave the watcher waiting on a read for good.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::engine_bridge::{Evidence, Fact, Limits, Signals, Unconverted, Wait, moment, optional};
use crate::memory_files::{SessionRecord, Swift, file_seconds};
use crate::session::{MonitoringFault, SessionSnapshot};
use crate::transcript_watch_bridge::evidence_value;
use crate::transcript_watcher::{
    ReadJob, ReadKind, ReadResult, TranscriptUpdate, TranscriptWatcher, WatcherStep,
};
use crate::wire::SessionDescription;

/// One method of the watcher, with its arguments under the labels Swift gives them. A moment is
/// seconds since 2001; an interval is seconds, or none while reading is off.
#[derive(Deserialize)]
#[serde(tag = "call")]
pub(crate) enum Call {
    /// A new watcher in place of the one the bridge held.
    #[serde(rename = "new")]
    New { interval: Option<f64> },
    #[serde(rename = "noteHook")]
    NoteHook { at: f64, now: f64 },
    #[serde(rename = "update")]
    Update {
        sessions: Vec<SessionRecord>,
        now: f64,
    },
    #[serde(rename = "stop")]
    Stop { now: f64 },
    /// The agents' folders changed. `stillListed` names the rows whose found file lies under
    /// one of its agent's folders now: only the caller can resolve a path on the disk.
    #[serde(rename = "foldersChanged")]
    FoldersChanged {
        #[serde(rename = "stillListed")]
        still_listed: BTreeSet<String>,
        now: f64,
    },
    #[serde(rename = "setPollInterval")]
    SetPollInterval { interval: Option<f64>, now: f64 },
    #[serde(rename = "timerFired")]
    TimerFired { generation: u64, now: f64 },
    #[serde(rename = "poll")]
    Poll { now: f64 },
    /// `taken` in the answer names the rows a read was started for.
    #[serde(rename = "catchUp")]
    CatchUp {
        sessions: Vec<SessionRecord>,
        waits: BTreeMap<String, Wait>,
        now: f64,
    },
    #[serde(rename = "finish")]
    Finish {
        generation: u64,
        results: Vec<Value>,
        now: f64,
    },
    /// Nothing changes: only what the caller keeps a copy of.
    #[serde(rename = "state")]
    State,
}

impl Call {
    /// `{"steps": […], "files": {id: path}, "defaultCodexUsage"}`, and `taken` for a catch-up;
    /// or `None` when an argument does not convert.
    pub(crate) fn run(self, watcher: &mut TranscriptWatcher<String>) -> Option<Value> {
        let mut taken = None;
        let steps = match self {
            Self::New { interval } => {
                *watcher = TranscriptWatcher::new(poll_interval(interval).ok()?);
                Vec::new()
            }
            Self::NoteHook { at, now } => watcher.note_hook(moment(at)?, moment(now)?),
            Self::Update { sessions, now } => watcher.update(readable(sessions), moment(now)?),
            Self::Stop { now } => watcher.stop(moment(now)?),
            Self::FoldersChanged { still_listed, now } => {
                watcher.folders_changed(moment(now)?, |row, _| still_listed.contains(row.id()))
            }
            Self::SetPollInterval { interval, now } => {
                watcher.set_poll_interval(poll_interval(interval).ok()?, moment(now)?)
            }
            Self::TimerFired { generation, now } => watcher.timer_fired(generation, moment(now)?),
            Self::Poll { now } => watcher.poll(moment(now)?),
            Self::CatchUp {
                sessions,
                waits,
                now,
            } => {
                let waits = waits
                    .into_iter()
                    .map(|(id, wait)| Some((id, wait.wait()?)))
                    .collect::<Option<_>>()?;
                let catch_up = watcher.catch_up(&readable(sessions), &waits, moment(now)?);
                taken = Some(catch_up.taken);
                catch_up.steps
            }
            Self::Finish {
                generation,
                results,
                now,
            } => {
                let results = results.into_iter().filter_map(result).collect();
                watcher.finish(generation, results, moment(now)?)
            }
            Self::State => Vec::new(),
        };
        let mut answer = Map::new();
        answer.insert(
            "steps".to_owned(),
            Value::Array(steps.iter().map(step).collect::<Option<_>>()?),
        );
        answer.insert(
            "files".to_owned(),
            json!(watcher.transcript_files().collect::<BTreeMap<_, _>>()),
        );
        answer.insert(
            "defaultCodexUsage".to_owned(),
            json!(optional(watcher.default_codex_usage(), Limits::of).ok()?),
        );
        let timer = match watcher.armed_timer() {
            Some((at, generation)) => json!({ "at": file_seconds(at)?, "generation": generation }),
            None => Value::Null,
        };
        answer.insert("timer".to_owned(), timer);
        answer.insert(
            "readUnderWay".to_owned(),
            json!(watcher.is_read_under_way()),
        );
        answer.insert(
            "readGeneration".to_owned(),
            json!(watcher.read_generation()),
        );
        if let Some(taken) = taken {
            answer.insert("taken".to_owned(), json!(taken));
        }
        Some(Value::Object(answer))
    }
}

/// The rows the core can read, in their order.
fn readable(records: Vec<SessionRecord>) -> Vec<SessionSnapshot> {
    records
        .into_iter()
        .filter_map(SessionRecord::snapshot)
        .collect()
}

/// A number of seconds as an interval, or none while reading is off.
fn poll_interval(seconds: Option<f64>) -> Result<Option<Duration>, Unconverted> {
    optional(seconds, |seconds| Duration::try_from_secs_f64(seconds).ok())
}

/// A step as Swift reads it, under `step`.
fn step(step: &WatcherStep<String>) -> Option<Value> {
    Some(match step {
        WatcherStep::StartTimer { at, generation } => json!({
            "step": "startTimer", "at": file_seconds(*at)?, "generation": generation,
        }),
        WatcherStep::StopTimer => json!({ "step": "stopTimer" }),
        WatcherStep::Read(request) => json!({
            "step": "read",
            "generation": request.generation,
            "isCatchUp": request.kind == ReadKind::CatchUp,
            "jobs": request.jobs.iter().map(job).collect::<Option<Vec<_>>>()?,
        }),
        WatcherStep::CancelRead => json!({ "step": "cancelRead" }),
        WatcherStep::Updates(updates) => json!({
            "step": "updates",
            "updates": updates.iter().map(update).collect::<Option<Vec<_>>>()?,
        }),
    })
}

fn job(job: &ReadJob<String>) -> Option<Value> {
    Some(json!({
        "sessionID": job.session_id,
        "source": job.source,
        "sessionLabel": job.session_label,
        "file": job.file,
        "offset": job.offset,
        "reportsNotFound": job.reports_not_found,
        "liveSince": optional(job.live_since, file_seconds).ok()?,
        "rememberedWait": optional(job.remembered_wait.as_ref(), Wait::of).ok()?,
        "isFinalRead": job.is_final_read,
        "askingSubagents": job.asking_subagents,
    }))
}

fn update(update: &TranscriptUpdate) -> Option<Value> {
    Some(json!({
        "sessionID": update.session_id,
        "facts": update.facts.iter().map(Fact::of).collect::<Option<Vec<_>>>()?,
        "fault": update.fault.map(Swift),
        "faultDetail": update.fault_detail,
        "newestRecordAt": optional(update.newest_record_at, file_seconds).ok()?,
        "signals": Signals::of(&update.signals),
        "description": update.description,
        "waitEvidence": optional(update.wait_evidence.as_ref(), evidence_value).ok()?,
    }))
}

/// An update as `update` writes it, handed back to be applied (`session_bridge`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateForm {
    #[serde(rename = "sessionID")]
    session_id: String,
    facts: Vec<Fact>,
    #[serde(default)]
    fault: Option<Swift<MonitoringFault>>,
    #[serde(default)]
    fault_detail: Option<String>,
    #[serde(default)]
    newest_record_at: Option<f64>,
    signals: Signals,
    #[serde(default)]
    description: Option<SessionDescription>,
    #[serde(default)]
    wait_evidence: Option<Evidence>,
}

impl UpdateForm {
    pub(crate) fn update(self) -> Option<TranscriptUpdate> {
        Some(TranscriptUpdate {
            session_id: self.session_id,
            facts: self
                .facts
                .into_iter()
                .map(Fact::fact)
                .collect::<Option<_>>()?,
            fault: self.fault.map(|fault| fault.0),
            fault_detail: self.fault_detail,
            newest_record_at: optional(self.newest_record_at, moment).ok()?,
            signals: self.signals.signals(),
            description: self.description,
            wait_evidence: optional(self.wait_evidence, Evidence::evidence).ok()?,
        })
    }
}

/// One job's result as Swift writes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultForm {
    #[serde(rename = "sessionID")]
    session_id: String,
    #[serde(default)]
    file: Option<String>,
    offset: u64,
    facts: Vec<Fact>,
    #[serde(default)]
    fault: Option<Swift<MonitoringFault>>,
    #[serde(default)]
    fault_detail: Option<String>,
    #[serde(default)]
    newest_record_at: Option<f64>,
    signals: Signals,
    #[serde(default)]
    codex_usage: Option<Limits>,
    #[serde(default)]
    description: Option<SessionDescription>,
    #[serde(default)]
    wait_evidence: Option<Evidence>,
}

/// A result, or `None` when any part of it does not convert.
fn result(value: Value) -> Option<ReadResult<String>> {
    let form: ResultForm = serde_json::from_value(value).ok()?;
    Some(ReadResult {
        session_id: form.session_id,
        file: form.file,
        offset: form.offset,
        facts: form
            .facts
            .into_iter()
            .map(Fact::fact)
            .collect::<Option<_>>()?,
        fault: form.fault.map(Into::into),
        fault_detail: form.fault_detail,
        newest_record_at: optional(form.newest_record_at, moment).ok()?,
        signals: form.signals.signals(),
        codex_usage: optional(form.codex_usage, Limits::limits).ok()?,
        description: form.description,
        wait_evidence: optional(form.wait_evidence, Evidence::evidence).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::EngineBridge;

    const NOW: f64 = 800_000_002.0;

    fn result(bridge: &mut EngineBridge, command: &Value) -> Option<Value> {
        let answer = bridge.call(command.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).ok()?["result"].clone())
    }

    /// A row as the engine writes it, its turn under way.
    fn working_row() -> Value {
        let mut engine = EngineBridge::new();
        let event = |kind: &str, at: f64| {
            json!({ "op": "receive", "event": {
                "schemaVersion": 1, "source": "claude", "sessionID": "s",
                "observedAt": at, "kind": kind,
                "activityOutlivesTurn": false, "activityOutlivesItsCall": false,
                "startedAsCopy": false, "agentProcessID": 4242,
            }})
        };
        result(&mut engine, &event("sessionStarted", NOW - 2.0)).unwrap_or_default();
        result(&mut engine, &event("turnStarted", NOW - 1.0)).unwrap_or_default()["change"]["row"]
            .clone()
    }

    fn transcripts(bridge: &mut EngineBridge, mut call: Value) -> Value {
        call["op"] = json!("transcripts");
        result(bridge, &call).unwrap_or_default()
    }

    /// A watcher on one working row, its first read handed out.
    fn reading() -> (EngineBridge, Value) {
        let mut bridge = EngineBridge::new();
        transcripts(&mut bridge, json!({ "call": "new", "interval": 3.0 }));
        let updated = transcripts(
            &mut bridge,
            json!({ "call": "update", "sessions": [working_row()], "now": NOW }),
        );
        assert_eq!(updated["steps"][0]["step"], "startTimer", "{updated}");
        let polled = transcripts(&mut bridge, json!({ "call": "poll", "now": NOW }));
        let read = polled["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["step"] == "read"))
            .cloned()
            .unwrap_or_default();
        assert_eq!(read["jobs"][0]["sessionID"], "claude:s", "{polled}");
        assert_eq!(read["jobs"][0]["file"], Value::Null, "nothing found yet");
        (bridge, read)
    }

    #[test]
    fn a_result_comes_back_as_an_update_and_its_file_is_kept() {
        let (mut bridge, read) = reading();
        let found = json!({
            "sessionID": "claude:s", "file": "/t/s.jsonl", "offset": 10,
            "facts": [{ "callReturned": { "activityID": "a", "at": NOW } }],
            "signals": { "gitBranch": "main" }, "newestRecordAt": NOW,
        });
        let finished = transcripts(
            &mut bridge,
            json!({ "call": "finish", "generation": read["generation"], "results": [found],
                "now": NOW }),
        );
        assert_eq!(finished["files"], json!({ "claude:s": "/t/s.jsonl" }));
        let update = &finished["steps"][0]["updates"][0];
        assert_eq!(update["facts"], found["facts"]);
        assert_eq!(update["signals"]["gitBranch"], "main");
        assert_eq!(update["newestRecordAt"], json!(NOW));
    }

    /// A caller that lost an answer asks where the watcher is: a read it never ran is handed
    /// back under another generation, as a cancelled one, and the read is over.
    #[test]
    fn a_lost_read_is_found_and_ended_as_cancelled() {
        let (mut bridge, read) = reading();
        let state = transcripts(&mut bridge, json!({ "call": "state" }));
        assert_eq!(state["steps"], json!([]));
        assert_eq!(state["readUnderWay"], true, "{state}");
        assert_eq!(state["readGeneration"], read["generation"]);
        assert!(state["timer"]["generation"].is_u64(), "{state}");
        let other = state["readGeneration"].as_u64().unwrap_or_default() + 1;
        transcripts(
            &mut bridge,
            json!({ "call": "finish", "generation": other, "results": [], "now": NOW }),
        );
        let after = transcripts(&mut bridge, json!({ "call": "state" }));
        assert_eq!(after["readUnderWay"], false, "{after}");
    }

    /// A result this version cannot take is left out, and the read still ends: the next poll
    /// hands out another.
    #[test]
    fn a_result_that_does_not_convert_still_ends_the_read() {
        let (mut bridge, read) = reading();
        let finished = transcripts(
            &mut bridge,
            json!({ "call": "finish", "generation": read["generation"],
                "results": [{ "sessionID": "claude:s" }], "now": NOW }),
        );
        assert_eq!(finished["files"], json!({}), "{finished}");
        let polled = transcripts(&mut bridge, json!({ "call": "poll", "now": NOW + 120.0 }));
        assert!(
            polled["steps"]
                .as_array()
                .is_some_and(|steps| steps.iter().any(|step| step["step"] == "read")),
            "{polled}"
        );
    }
}
