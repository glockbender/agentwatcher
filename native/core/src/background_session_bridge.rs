//! The rules about a background session's door and window, for a shell that asks through the
//! bridge (`background_session`). Claude Code's records cross as their text, `null` for one that
//! is not there or is no text.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::background_session::{attach_words, command, job_id, job_to_attach, viewer_process_id};
use crate::engine_bridge::{moment, optional};
use crate::process::ClaudeSessionRecord;
use crate::time::Moment;

/// One question, named by its rule.
#[derive(Deserialize)]
#[serde(tag = "rule")]
pub(crate) enum Rule {
    /// The job a click attaches to: `{"job": …}`, or `{"missing": …}` with the reason in words.
    #[serde(rename = "jobToAttach")]
    JobToAttach {
        #[serde(rename = "processID")]
        process_id: Option<i32>,
        record: Option<String>,
    },
    /// What is typed to show the job: `words` after `claude`, `attach` the line with no folder
    /// named, and `line` the one that names `folder`. `null` when it may not be typed.
    #[serde(rename = "attachLine")]
    AttachLine { job: String, folder: Option<String> },
    /// The terminal that shows the job `record` names, among `records`: `{"needs": [number]}`
    /// while the start of a process is wanted, which `started` then answers, and at the end
    /// `{"viewer": number}`, `null` when no terminal shows it.
    #[serde(rename = "viewer")]
    Viewer {
        record: Option<String>,
        records: Vec<String>,
        #[serde(rename = "runningOtherRows")]
        running_other_rows: BTreeSet<i32>,
        started: Vec<Started>,
    },
}

/// When the process with this number started, `null` when there is none.
#[derive(Deserialize)]
pub(crate) struct Started {
    #[serde(rename = "processID")]
    process_id: i32,
    #[serde(default)]
    at: Option<f64>,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::JobToAttach { process_id, record } => {
            match job_to_attach(process_id, record.as_deref().map(str::as_bytes)) {
                Ok(job) => json!({ "job": job }),
                Err(reason) => json!({ "missing": reason }),
            }
        }
        Rule::AttachLine { job, folder } => {
            match (
                attach_words(&job),
                command(&job, None),
                command(&job, folder.as_deref()),
            ) {
                (Some(words), Some(attach), Some(line)) => {
                    json!({ "words": words, "attach": attach, "line": line })
                }
                _ => Value::Null,
            }
        }
        Rule::Viewer {
            record,
            records,
            running_other_rows,
            started,
        } => {
            let started = started
                .into_iter()
                .map(|start| Some((start.process_id, optional(start.at, moment).ok()?)))
                .collect::<Option<BTreeMap<_, _>>>()?;
            let Some(job) = record.and_then(|record| job_id(record.as_bytes())) else {
                return Some(json!({ "viewer": null }));
            };
            viewer(&job, &records, &running_other_rows, &started)
        }
    })
}

/// A number handed out again belongs to a stranger, so a record's own reading of the start is
/// held against the system's; one that names none is taken at its word.
fn viewer(
    job: &str,
    records: &[String],
    running_other_rows: &BTreeSet<i32>,
    started: &BTreeMap<i32, Option<Moment>>,
) -> Value {
    let mut needs = BTreeSet::new();
    let viewer = viewer_process_id(
        job,
        records.iter().map(String::as_bytes),
        |process_id, recorded| {
            if running_other_rows.contains(&process_id) {
                return false;
            }
            let Some(system) = started.get(&process_id) else {
                needs.insert(process_id);
                return false;
            };
            system.is_some_and(|system| {
                recorded.is_none_or(|recorded| ClaudeSessionRecord::starts_match(recorded, system))
            })
        },
    );
    if needs.is_empty() {
        json!({ "viewer": viewer })
    } else {
        json!({ "needs": needs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARKED: &str = r#"{"pid":81685,"kind":"interactive","parkedJobId":"b95a16c1",
        "startedAt":1789206811000}"#;
    /// `PARKED`'s start as seconds since 2001.
    const STARTED: f64 = 1_789_206_811.0 - 978_307_200.0;

    fn ask(rule: Value) -> Value {
        answer(serde_json::from_value(rule).unwrap()).unwrap()
    }

    fn viewer_of(others: &Value, started: &Value) -> Value {
        ask(
            json!({ "rule": "viewer", "record": r#"{"jobId":"b95a16c1"}"#,
            "records": [PARKED], "runningOtherRows": others, "started": started }),
        )
    }

    #[test]
    fn the_viewer_is_named_once_its_start_is_known() {
        assert_eq!(
            viewer_of(&json!([]), &json!([])),
            json!({ "needs": [81685] })
        );
        let started = |at: Value| json!([{ "processID": 81685, "at": at }]);
        let cases = [
            (json!(STARTED), json!(81685)),
            (json!(STARTED + 3600.0), Value::Null),
            (Value::Null, Value::Null),
        ];
        for (at, viewer) in cases {
            assert_eq!(
                viewer_of(&json!([]), &started(at)),
                json!({ "viewer": viewer })
            );
        }
        assert_eq!(
            viewer_of(&json!([81685]), &json!([])),
            json!({ "viewer": null }),
            "it runs another row's session"
        );
    }

    #[test]
    fn a_job_to_attach_or_the_reason_there_is_none() {
        let job = |process_id: Value, record: Value| {
            ask(json!({ "rule": "jobToAttach", "processID": process_id, "record": record }))
        };
        assert_eq!(
            job(json!(7), json!(r#"{"jobId":"3345bfdf"}"#)),
            json!({ "job": "3345bfdf" })
        );
        assert_eq!(
            job(json!(7), Value::Null)["missing"],
            "Claude Code keeps no record of process 7"
        );
        assert_eq!(
            job(Value::Null, Value::Null)["missing"],
            "no agent process to look the job up by"
        );
    }

    #[test]
    fn the_line_to_type_names_the_folder_of_the_job() {
        let line = |folder: Value| {
            ask(json!({ "rule": "attachLine", "job": "3345bfdf", "folder": folder }))
        };
        assert_eq!(line(Value::Null)["line"], "claude attach 3345bfdf");
        let work = line(json!("/Users/me/.claude work"));
        assert_eq!(
            work,
            json!({ "words": ["attach", "3345bfdf"], "attach": "claude attach 3345bfdf",
                "line": "env CLAUDE_CONFIG_DIR='/Users/me/.claude work' claude attach 3345bfdf" })
        );
        assert_eq!(line(json!("relative")), Value::Null);
    }
}
