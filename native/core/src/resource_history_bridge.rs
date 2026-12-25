//! What sessions used while they were watched (`resource_history`), kept for the Swift app
//! (ADR-0032). The records live on the engine bridge, one bridge for the app's file; the app
//! reads and writes `session-resources.json` and says when.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::memory_files::{read_resource_history, resource_history_file};
use crate::resource_bridge::kept_report;
use crate::resource_history::KeptResources;

/// One thing that happened, with its arguments under the labels Swift gives them.
#[derive(Deserialize)]
#[serde(tag = "call", rename_all = "camelCase")]
pub(crate) enum Call {
    /// What the file held when the app started; text that is not the file is no records.
    Start { file: String },
    /// A reading, by the text the resource report answered as `previous`.
    Add { report: String },
    /// The sessions that are open now, by identifier.
    OpenSessionsChanged { open: BTreeSet<String> },
    /// The app quits: open sessions keep what they have gathered.
    Save,
}

impl Call {
    /// `file`, the text to write now or `null`, and `awaitsAnEnd`, whether the next change of the
    /// open sessions has to be told. `None` for a report this core did not write.
    pub(crate) fn run(self, kept: &mut KeptResources) -> Option<Value> {
        let writes = match self {
            Self::Start { file } => {
                *kept = KeptResources::new(read_resource_history(file.as_bytes()));
                false
            }
            Self::Add { report } => {
                kept.add(&kept_report(&report)?);
                false
            }
            Self::OpenSessionsChanged { open } => kept.open_sessions_changed(&open),
            Self::Save => true,
        };
        let file = writes
            .then(|| resource_history_file(kept.records()))
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        Some(json!({ "file": file, "awaitsAnEnd": kept.awaits_an_end() }))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::{EngineBridge, query};

    fn ask(engine: &mut EngineBridge, call: &Value) -> Option<Value> {
        let mut command = json!({ "op": "resourceHistory" });
        for (name, value) in call.as_object()? {
            command[name] = value.clone();
        }
        let bytes = engine.call(command.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&bytes).ok()?["result"].take())
    }

    /// The whole report of one Claude that takes `footprint`, as the app hands it back.
    fn report(footprint: u64) -> Value {
        let question = json!({
            "op": "resourceReport",
            "table": {
                "sampledAt": 1000.0, "hosts": [], "applications": [],
                "processes": [{
                    "processID": 20, "parentProcessID": 1, "name": "claude", "resident": 0,
                    "footprint": footprint, "cpuTime": 0.0, "finishedChildrenCPUTime": 0.0,
                    "markers": [],
                }],
            },
            "sessions": [{
                "id": "claude:a", "source": "claude", "arrivalIndex": 0, "mode": "unknown",
                "phase": "executing", "activities": [], "lastObservedAt": 1000.0,
                "agentProcessID": 20,
            }],
        });
        let bytes = query(question.to_string().as_bytes()).expect("a report");
        serde_json::from_slice::<Value>(&bytes).unwrap()["result"]["previous"].take()
    }

    #[test]
    fn what_one_launch_writes_the_next_goes_on_from() {
        let mut engine = EngineBridge::new();
        let nothing = json!({ "file": null, "awaitsAnEnd": false });
        let start = |file: &str| json!({ "call": "start", "file": file });
        assert_eq!(
            ask(&mut engine, &start("not the file")),
            Some(nothing.clone())
        );
        let add = json!({ "call": "add", "report": report(612) });
        assert_eq!(
            ask(&mut engine, &add),
            Some(json!({ "file": null, "awaitsAnEnd": true }))
        );
        let ended = json!({ "call": "openSessionsChanged", "open": [] });
        let answer = ask(&mut engine, &ended).unwrap();
        let file = answer["file"]
            .as_str()
            .expect("an end is written")
            .to_owned();
        assert_eq!(answer["awaitsAnEnd"], json!(false));

        let mut next = EngineBridge::new();
        assert_eq!(ask(&mut next, &start(&file)), Some(nothing));
        ask(&mut next, &json!({ "call": "add", "report": report(5) })).unwrap();
        let saved = ask(&mut next, &json!({ "call": "save" })).unwrap();
        let saved: Value = serde_json::from_str(saved["file"].as_str().unwrap()).unwrap();
        assert_eq!(saved["sessions"]["claude:a"]["peakFootprint"], json!(612));
    }

    #[test]
    fn a_text_that_is_no_report_is_refused() {
        let mut engine = EngineBridge::new();
        let add = json!({ "call": "add", "report": "not a report" });
        assert_eq!(ask(&mut engine, &add), None);
    }
}
