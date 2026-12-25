//! Which processes of this machine are the agents', for the Swift app (ADR-0032): every live
//! session (`ClaudeProcessRules::live_sessions`) and whether a Claude started with given words
//! runs (`ClaudeProcessRules::is_running`).
//!
//! The rules ask the system about processes as they go. The app sends what is cheap to know of
//! every process — its parent, name, path and start — with Claude Code's records, once, as bytes
//! beside the question. What is dear and wanted of a few only, the arguments and the folder, the
//! rule asks for: a pass that lacks them answers `{"need": …}` with the processes it wants them of,
//! and the app asks again with the answers added. Unlike a click (ADR-0050) nothing here is asked
//! twice or in an order, so a pass owes all of one kind at once.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine_bridge::moment;
use crate::memory_files::DiscoveredProcess;
use crate::process::{
    ClaudeProcessRules, ClaudeSessionRecord, LiveProcesses, PathSpelling, ProcessSnapshot,
    folder_name,
};
use crate::time::Moment;

/// What is looked for, under `search`.
#[derive(Deserialize)]
#[serde(tag = "search", rename_all = "camelCase")]
pub(crate) enum Search {
    /// Every live session that can be found from its process, whatever agent's.
    #[serde(rename_all = "camelCase")]
    LiveSessions {
        /// The app itself: what it started is no session.
        #[serde(rename = "ownProcessID")]
        own_process_id: i32,
    },
    /// Whether some Claude was started with exactly these words after the program.
    ClaudeRunning { words: Vec<String> },
}

/// What the system said since the first pass.
#[derive(Deserialize)]
pub(crate) struct Answers {
    arguments: Vec<Answered<Vec<String>>>,
    /// The folder a process works in. Its path ends here: only its name goes into a session.
    folders: Vec<Answered<String>>,
}

/// One answer, `null` where the system said nothing.
#[derive(Deserialize)]
struct Answered<T> {
    #[serde(rename = "processID")]
    process_id: i32,
    value: Option<T>,
}

/// The bytes beside the question.
#[derive(Deserialize)]
struct Machine {
    processes: Vec<Listed>,
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(rename = "processID")]
    process_id: i32,
    #[serde(rename = "parentProcessID")]
    parent_process_id: i32,
    /// The name the system keeps, for a process it names no path for.
    name: String,
    path: Option<String>,
    started_at: f64,
}

/// A file of Claude Code's records, by the process its name gives.
#[derive(Deserialize)]
struct Record {
    #[serde(rename = "processID")]
    process_id: i32,
    text: String,
}

struct Known {
    parent: i32,
    snapshot: Option<ProcessSnapshot>,
    started_at: Moment,
}

/// The answers so far, and the processes a pass wanted one of and had none for.
struct Asked<T> {
    answers: BTreeMap<i32, Option<T>>,
    owed: RefCell<BTreeSet<i32>>,
}

impl<T: Clone> Asked<T> {
    fn new(answers: Vec<Answered<T>>) -> Self {
        Self {
            answers: answers
                .into_iter()
                .map(|answered| (answered.process_id, answered.value))
                .collect(),
            owed: RefCell::default(),
        }
    }

    fn of(&self, process_id: i32) -> Option<T> {
        self.answers.get(&process_id).cloned().unwrap_or_else(|| {
            self.owed.borrow_mut().insert(process_id);
            None
        })
    }

    /// `{"need": {kind: […]}}` when the pass lacked an answer, and is thrown away for it.
    fn need(&self, kind: &str) -> Option<Value> {
        let owed = self.owed.borrow();
        (!owed.is_empty()).then(|| json!({ "need": { kind: *owed } }))
    }
}

/// `{"sessions": […]}`, `{"isRunning": …}` or `{"need": …}`; `None` when the bytes are no table of
/// processes or a moment in them is not one this core holds.
pub(crate) fn answer(search: &Search, answers: Answers, bytes: &[u8]) -> Option<Value> {
    let machine: Machine = serde_json::from_slice(bytes).ok()?;
    let mut table = BTreeMap::new();
    for process in machine.processes {
        let known = Known {
            parent: process.parent_process_id,
            snapshot: ProcessSnapshot::from_system(
                process.process_id,
                process.path.as_deref(),
                Some(&process.name),
            ),
            started_at: moment(process.started_at)?,
        };
        table.insert(process.process_id, known);
    }
    let mut records = BTreeMap::new();
    for file in machine.records {
        let start = table.get(&file.process_id).map(|known| known.started_at);
        if let Some(record) =
            ClaudeSessionRecord::live(file.text.as_bytes(), file.process_id, start)
        {
            // The first folder that holds the live process's own record.
            records.entry(file.process_id).or_insert(record);
        }
    }
    let process_ids: Vec<i32> = table.keys().copied().collect();
    let live_record = |process_id: i32| records.get(&process_id).cloned();
    let rules = ClaudeProcessRules::new(&live_record);
    let arguments = Asked::new(answers.arguments);
    let folders = Asked::new(answers.folders);
    let snapshot_of = |process_id: i32| table.get(&process_id)?.snapshot.clone();
    let arguments_of = |process_id: i32| arguments.of(process_id);

    let result = match search {
        Search::ClaudeRunning { words } => json!({
            "isRunning": rules.is_running(&process_ids, words, &snapshot_of, &arguments_of),
        }),
        Search::LiveSessions { own_process_id } => {
            let sessions = rules.live_sessions(
                &process_ids,
                &LiveProcesses {
                    snapshot_of: &snapshot_of,
                    parent_of: &|process_id| table.get(&process_id).map(|known| known.parent),
                    arguments_of: &arguments_of,
                    started_at: &|process_id| table.get(&process_id).map(|known| known.started_at),
                    project_name: &|process_id| {
                        folder_name(&folders.of(process_id)?, PathSpelling::default())
                    },
                    own_process_id: *own_process_id,
                },
            );
            let sessions = sessions
                .iter()
                .map(DiscoveredProcess::of)
                .collect::<Option<Vec<_>>>()?;
            json!({ "sessions": sessions })
        }
    };
    // The arguments first: a process taken for a session until they say it is a helper would have
    // its folder asked for nothing.
    Some(
        arguments
            .need("arguments")
            .or_else(|| folders.need("folders"))
            .unwrap_or(result),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query_about;

    const VERSION: &str = "/Users/me/.local/share/claude/versions/2.1.334";

    /// Asks with the answers given as `(process, value)`.
    fn ask(
        search: &Value,
        arguments: &[(i32, Value)],
        folders: &[(i32, Value)],
        machine: &Value,
    ) -> Value {
        let list = |answers: &[(i32, Value)]| -> Vec<Value> {
            answers
                .iter()
                .map(|(id, value)| json!({ "processID": id, "value": value }))
                .collect()
        };
        let answers = json!({ "arguments": list(arguments), "folders": list(folders) });
        let question = json!({ "op": "searchProcesses", "search": search, "answers": answers });
        let answer = query_about(
            question.to_string().as_bytes(),
            machine.to_string().as_bytes(),
        )
        .expect("the core reads the question");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    fn process(id: i32, parent: i32, path: Option<&str>) -> Value {
        json!({
            "processID": id, "parentProcessID": parent, "name": "2.1.334", "path": path,
            "startedAt": 1000.0,
        })
    }

    #[test]
    fn a_search_asks_for_arguments_then_for_the_folders_of_the_sessions_alone() {
        let machine = json!({
            "processes": [
                process(1, 0, Some("/sbin/launchd")),
                process(10, 1, Some("/bin/zsh")),
                process(20, 10, Some(VERSION)),
                process(30, 1, Some(VERSION)),
                process(40, 10, Some("/usr/bin/vim")),
                // Codex's are no sessions: nothing says which thread a process runs.
                process(50, 10, Some("/usr/local/bin/codex")),
            ],
            "records": [],
        });
        let search = json!({ "search": "liveSessions", "ownProcessID": 42 });

        // What stands above a Claude may be one of its helpers, so its words are asked for too.
        assert_eq!(
            ask(&search, &[], &[], &machine),
            json!({ "need": { "arguments": [10, 20, 30] } })
        );
        let arguments = [
            (10, json!(["zsh"])),
            (20, json!(["claude", "-p", "hello"])),
            (30, json!(["claude", "daemon", "run"])),
        ];
        assert_eq!(
            ask(&search, &arguments, &[], &machine),
            json!({ "need": { "folders": [20] } })
        );
        assert_eq!(
            ask(
                &search,
                &arguments,
                &[(20, json!("/Users/me/orchard"))],
                &machine
            ),
            json!({ "sessions": [{
                "source": "claude", "processID": 20, "startedAt": 1000.0, "projectName": "orchard",
                "clientKind": "headless",
            }] })
        );
    }

    #[test]
    fn a_process_that_says_nothing_is_not_asked_again() {
        let machine = json!({ "processes": [process(20, 1, Some(VERSION))], "records": [] });
        assert_eq!(
            ask(
                &json!({ "search": "liveSessions", "ownProcessID": 42 }),
                &[(20, Value::Null)],
                &[(20, Value::Null)],
                &machine
            ),
            json!({ "sessions": [{
                "source": "claude", "processID": 20, "startedAt": 1000.0, "clientKind": "cli",
            }] })
        );
    }

    /// The live process's own record names its session, whichever folder it lies in: a process
    /// that died without removing its record leaves the file under a number handed out again.
    #[test]
    fn a_record_names_the_session_only_of_the_process_that_wrote_it() {
        // `startedAt` is Unix milliseconds in a record and seconds from 2001 in the table.
        let record = |session: &str, seconds: i64| {
            let text = json!({
                "pid": 20, "sessionId": session, "entrypoint": "cli",
                "startedAt": (978_307_200 + seconds) * 1000,
            });
            json!({ "processID": 20, "text": text.to_string() })
        };
        let label = |records: Value| {
            let machine = json!({ "processes": [process(20, 1, None)], "records": records });
            ask(
                &json!({ "search": "liveSessions", "ownProcessID": 42 }),
                &[(20, json!(["claude"]))],
                &[(20, Value::Null)],
                &machine,
            )["sessions"][0]["knownSessionLabel"]
                .clone()
        };
        let live = crate::capture::label_for_raw_identifier("live");
        assert_eq!(label(json!([record("live", 1000)])), json!(live));
        assert_eq!(
            label(json!([record("dead", 90_000), record("live", 1000)])),
            json!(live)
        );
        // With no record of its own, a process with no path is nobody's session.
        assert_eq!(label(json!([record("dead", 90_000)])), Value::Null);
        assert_eq!(
            label(json!([{ "processID": 20, "text": "{" }])),
            Value::Null
        );
    }

    #[test]
    fn a_viewer_is_found_by_the_words_it_was_started_with() {
        let machine = json!({
            "processes": [
                process(10, 1, Some("/bin/zsh")),
                process(20, 10, Some(VERSION)),
                process(30, 10, Some(VERSION)),
            ],
            "records": [],
        });
        let search = json!({ "search": "claudeRunning", "words": ["attach", "3345bfdf"] });
        assert_eq!(
            ask(&search, &[], &[], &machine),
            json!({ "need": { "arguments": [20, 30] } })
        );
        for (words, found) in [("3345bfdf", true), ("77777777", false)] {
            let arguments = [
                (20, json!(["claude"])),
                (30, json!(["claude", "attach", words])),
            ];
            assert_eq!(
                ask(&search, &arguments, &[], &machine),
                json!({ "isRunning": found })
            );
        }
    }

    #[test]
    fn a_table_that_is_none_is_refused() {
        let question = json!({
            "op": "searchProcesses", "search": { "search": "liveSessions", "ownProcessID": 1 },
            "answers": { "arguments": [], "folders": [] },
        });
        assert_eq!(query_about(question.to_string().as_bytes(), b"[]"), None);
    }
}
