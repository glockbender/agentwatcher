//! The resource monitor's schedule (`resource_monitor`) driven by JSON calls from the Swift app
//! (ADR-0032).
//!
//! The schedule remembers its timer, its pass and its last report between calls, so it lives on
//! the engine bridge, one bridge for each monitor. A call names a method of `ResourceMonitor`
//! under `call`; the answer is what the caller has to do, in order, and three things it keeps a
//! copy of: whether the timer runs, whether a pass is out, and whether a report is kept.
//!
//! A pass's report crosses as the text the resource report answered as `previous`
//! (`resource_bridge`), the whole report. A pass that came back with none, or with text that is
//! not a report, still ends the pass: the schedule takes the report it keeps, or an empty one at
//! the pass's moment. Only `finish` ends a pass, so a finish that failed would leave the monitor
//! silent until the app starts again.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine_bridge::{moment, snapshots};
use crate::memory_files::SessionRecord;
use crate::resource_attribution;
use crate::resource_bridge;
use crate::resource_monitor::{MonitorStep, ResourceMonitor, should_sample, summary};
use crate::resources::ProcessTable;
use crate::session::SessionSnapshot;

/// One method of the schedule, with its arguments under the labels Swift gives them.
#[derive(Deserialize)]
#[serde(tag = "call")]
pub(crate) enum Call {
    /// A new schedule in place of the one the bridge held.
    #[serde(rename = "new")]
    New {
        #[serde(rename = "isEnabled")]
        is_enabled: bool,
        interval: f64,
    },
    #[serde(rename = "setEnabled")]
    SetEnabled { enabled: bool, now: f64 },
    #[serde(rename = "sessionsChanged")]
    SessionsChanged {
        sessions: Vec<SessionRecord>,
        now: f64,
    },
    #[serde(rename = "stop")]
    Stop,
    #[serde(rename = "sampleSoon")]
    SampleSoon { now: f64 },
    #[serde(rename = "tick")]
    Tick { now: f64 },
    /// A pass came back. `report` is none when the pass could not build one, and text that is
    /// not a report counts as none; `at` is the moment the pass was asked for.
    #[serde(rename = "finish")]
    Finish {
        report: Option<String>,
        at: f64,
        generation: u64,
        milliseconds: f64,
        now: f64,
    },
}

impl Call {
    /// `{"steps": […], "isSampling", "isPassUnderWay", "hasReport"}`, or `None` when an argument
    /// does not convert.
    pub(crate) fn run(self, monitor: &mut ResourceMonitor) -> Option<Value> {
        let steps = match self {
            Self::New {
                is_enabled,
                interval,
            } => {
                *monitor =
                    ResourceMonitor::new(is_enabled, Duration::try_from_secs_f64(interval).ok()?);
                Vec::new()
            }
            Self::SetEnabled { enabled, now } => monitor.set_enabled(enabled, moment(now)?),
            Self::SessionsChanged { sessions, now } => {
                monitor.sessions_changed(&snapshots(sessions)?, moment(now)?)
            }
            Self::Stop => monitor.stop(),
            Self::SampleSoon { now } => monitor.sample_soon(moment(now)?),
            Self::Tick { now } => monitor.tick(moment(now)?),
            Self::Finish {
                report,
                at,
                generation,
                milliseconds,
                now,
            } => {
                let report = match report.as_deref().and_then(resource_bridge::kept_report) {
                    Some(report) => report,
                    None => match monitor.report() {
                        Some(kept) => kept.clone(),
                        None => resource_attribution::report(
                            &ProcessTable::new(moment(at)?, Vec::new()),
                            &[],
                            None,
                        ),
                    },
                };
                monitor.finish(report, generation, milliseconds, moment(now)?)
            }
        };
        Some(json!({
            "steps": steps.iter().map(step).collect::<Vec<_>>(),
            "isSampling": monitor.is_sampling(),
            "isPassUnderWay": monitor.is_pass_under_way(),
            "hasReport": monitor.report().is_some(),
        }))
    }
}

/// A step as Swift reads it, under `step`. A pass names its open rows by identifier: the caller
/// holds the rows themselves, and the moment it asked at.
fn step(step: &MonitorStep) -> Value {
    match step {
        MonitorStep::StartTimer => json!({ "step": "startTimer" }),
        MonitorStep::StopTimer => json!({ "step": "stopTimer" }),
        MonitorStep::Pass(request) => json!({
            "step": "pass",
            "generation": request.generation,
            "rootProcessIDs": request.root_process_ids,
            "openSessionIDs": request
                .open_sessions
                .iter()
                .map(SessionSnapshot::id)
                .collect::<Vec<_>>(),
        }),
        MonitorStep::Report => json!({ "step": "report" }),
        MonitorStep::Cleared => json!({ "step": "cleared" }),
        MonitorStep::Log(line) => json!({ "step": "log", "line": line }),
    }
}

/// `shouldSample`: whether a monitor in this state keeps a timer.
pub(crate) fn sampling(is_enabled: bool, sessions: Vec<SessionRecord>) -> Option<Value> {
    Some(json!(should_sample(is_enabled, &snapshots(sessions)?)))
}

/// `resourceSummary`: the debug log's line about a report, given as the resource report's
/// `previous` text.
pub(crate) fn summary_line(report: &str, milliseconds: f64) -> Option<Value> {
    Some(json!(summary(
        &resource_bridge::kept_report(report)?,
        milliseconds
    )))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::{EngineBridge, query};

    fn call(bridge: &mut EngineBridge, command: &Value) -> Option<Value> {
        let answer = bridge.call(command.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    fn ask(question: &Value) -> Value {
        let answer = query(question.to_string().as_bytes()).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    /// A row as the engine writes it, its agent process 4242.
    fn row(session: &str, closed: bool) -> Value {
        let mut bridge = EngineBridge::new();
        let started = call(
            &mut bridge,
            &json!({ "op": "receive", "event": {
                "schemaVersion": 1, "source": "claude", "sessionID": session,
                "observedAt": 800_000_000.0, "kind": "sessionStarted",
                "activityOutlivesTurn": false, "activityOutlivesItsCall": false,
                "startedAsCopy": false, "agentProcessID": 4242,
            }}),
        )
        .unwrap();
        if !closed {
            return started["change"]["row"].clone();
        }
        call(
            &mut bridge,
            &json!({ "op": "markSessionClosed", "id": format!("claude:{session}"),
                "at": 800_000_001.0 }),
        )
        .unwrap()
    }

    /// What a pass over the agent's process makes, as `previous` text.
    fn report_text(at: f64, row: &Value) -> String {
        let table = json!({ "sampledAt": at, "hosts": [], "applications": [],
            "agentWatch": null, "machine": null, "processor": null, "processes": [
                { "processID": 4242, "parentProcessID": 1, "startedAt": null, "name": "claude",
                  "footprint": 200 << 20, "resident": 0, "cpuTime": 1.0,
                  "finishedChildrenCPUTime": 0.0, "markers": [], "workingDirectory": null },
            ] });
        let answer = ask(
            &json!({ "op": "resourceReport", "table": table, "sessions": [row],
            "previous": null }),
        );
        answer["previous"].as_str().unwrap().to_owned()
    }

    fn monitor(command: &Value) -> Value {
        let mut fields = command.as_object().unwrap().clone();
        fields.insert("op".to_owned(), json!("monitor"));
        Value::Object(fields)
    }

    fn steps(answer: &Value) -> Vec<String> {
        answer["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| step["step"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A monitor on, with one row open: the timer starts and the first pass is asked for at
    /// once, for that row's process tree. Its report is taken in, shown and logged.
    #[test]
    fn a_monitor_driven_through_the_bridge_asks_for_a_pass_and_takes_its_report() {
        let mut bridge = EngineBridge::new();
        let open = row("a", false);
        call(
            &mut bridge,
            &monitor(&json!({ "call": "new", "isEnabled": true, "interval": 5.0 })),
        )
        .unwrap();

        let started = call(
            &mut bridge,
            &monitor(
                &json!({ "call": "sessionsChanged", "sessions": [open, row("c", true)],
                "now": 800_000_010.0 }),
            ),
        )
        .unwrap();
        assert_eq!(steps(&started), ["startTimer", "pass"]);
        assert_eq!(
            started["steps"][1],
            json!({ "step": "pass", "generation": 0, "rootProcessIDs": [4242],
                "openSessionIDs": ["claude:a"] })
        );
        assert_eq!(
            (
                &started["isSampling"],
                &started["isPassUnderWay"],
                &started["hasReport"]
            ),
            (&json!(true), &json!(true), &json!(false))
        );

        let finished = call(
            &mut bridge,
            &monitor(
                &json!({ "call": "finish", "report": report_text(800_000_010.0, &open),
                "at": 800_000_010.0, "generation": 0, "milliseconds": 4.26,
                "now": 800_000_010.5 }),
            ),
        )
        .unwrap();
        assert_eq!(steps(&finished), ["report", "log"]);
        assert_eq!(
            finished["steps"][1]["line"],
            "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB \
             · unattributed 0 MB · pass 4.3 ms"
        );
        assert_eq!(
            (&finished["isPassUnderWay"], &finished["hasReport"]),
            (&json!(false), &json!(true))
        );
    }

    /// A pass that could not build a report still ends: with none kept the schedule takes an
    /// empty report at the pass's moment, and with one kept it takes that one again. Either way
    /// the next tick may ask for a pass.
    #[test]
    fn a_pass_back_with_no_report_still_ends_the_pass() {
        let mut bridge = EngineBridge::new();
        let open = row("a", false);
        call(
            &mut bridge,
            &monitor(&json!({ "call": "new", "isEnabled": true, "interval": 5.0 })),
        );
        call(
            &mut bridge,
            &monitor(&json!({ "call": "sessionsChanged", "sessions": [open],
                "now": 800_000_010.0 })),
        );

        let empty = call(
            &mut bridge,
            &monitor(
                &json!({ "call": "finish", "report": null, "at": 800_000_010.0,
                "generation": 0, "milliseconds": 1.0, "now": 800_000_010.0 }),
            ),
        )
        .unwrap();
        assert_eq!(steps(&empty), ["report", "log"]);
        assert!(
            empty["steps"][1]["line"]
                .as_str()
                .unwrap()
                .starts_with("Resources · 0 sessions 0 MB")
        );
        assert_eq!(
            (&empty["isPassUnderWay"], &empty["hasReport"]),
            (&json!(false), &json!(true))
        );

        let ticked = call(
            &mut bridge,
            &monitor(&json!({ "call": "tick", "now": 800_000_015.0 })),
        )
        .unwrap();
        assert_eq!(steps(&ticked), ["pass"]);
        let kept = call(
            &mut bridge,
            &monitor(
                &json!({ "call": "finish", "report": null, "at": 800_000_015.0,
                "generation": 0, "milliseconds": 1.0, "now": 800_000_015.0 }),
            ),
        )
        .unwrap();
        assert_eq!(steps(&kept), ["report"]);
        assert_eq!(kept["isPassUnderWay"], false);
    }

    /// A call that cannot be read changes nothing, but a pass whose report does not read still
    /// ends: otherwise no pass would ever be asked for again.
    #[test]
    fn a_monitor_call_that_does_not_read_changes_nothing() {
        let mut bridge = EngineBridge::new();
        call(
            &mut bridge,
            &monitor(&json!({ "call": "new", "isEnabled": true, "interval": 5.0 })),
        );
        call(
            &mut bridge,
            &monitor(
                &json!({ "call": "sessionsChanged", "sessions": [row("a", false)],
                "now": 800_000_010.0 }),
            ),
        );

        assert!(
            call(
                &mut bridge,
                &monitor(&json!({ "call": "tick", "now": "not a moment" })),
            )
            .is_none()
        );
        assert!(
            call(
                &mut bridge,
                &monitor(&json!({ "call": "new", "isEnabled": true, "interval": -1.0 })),
            )
            .is_none()
        );

        let ticked = call(
            &mut bridge,
            &monitor(&json!({ "call": "tick", "now": 800_000_020.0 })),
        )
        .unwrap();
        assert_eq!(steps(&ticked), Vec::<String>::new(), "one pass at a time");
        assert_eq!(ticked["isPassUnderWay"], true);

        let unreadable = call(
            &mut bridge,
            &monitor(&json!({ "call": "finish", "report": "not a report",
                "at": 800_000_010.0, "generation": 0, "milliseconds": 1.0,
                "now": 800_000_020.0 })),
        )
        .unwrap();
        assert_eq!(unreadable["isPassUnderWay"], false);
        assert_eq!(
            unreadable["hasReport"], true,
            "an empty report at the pass's moment"
        );
    }

    /// Every figure of the log line survives the trip as text: the shared host and its helper,
    /// Agent Watch itself and the swap, as `log_line_carries_figures_and_no_folder` reads them
    /// straight from the report.
    #[test]
    fn every_figure_of_the_log_line_survives_the_trip_as_text() {
        let process = |id: i32, parent: i32, name: &str, megabytes: u64, folder: Value| {
            json!({ "processID": id, "parentProcessID": parent, "startedAt": null,
                "name": name, "footprint": megabytes << 20, "resident": 0, "cpuTime": 0.0,
                "finishedChildrenCPUTime": 0.0, "markers": [], "workingDirectory": folder })
        };
        let table = json!({ "sampledAt": 800_000_010.0, "applications": [], "processor": null,
            "hosts": [{ "processID": 500, "source": "codex", "inApplication": true }],
            "agentWatch": { "footprint": 83_u64 << 20, "resident": 0, "cpuTime": 0.0,
                "processCount": 1 },
            "machine": { "physical": 48_u64 << 30, "used": null, "swapUsed": 5_u64 << 30,
                "swapTotal": 6_u64 << 30, "pressure": "normal" },
            "processes": [
                process(4242, 1, "claude", 200, Value::Null),
                process(500, 1, "codex", 3 * 1024, Value::Null),
                process(501, 500, "plata-mcp", 300, json!("/Users/someone/secret-project")),
            ] });
        let answer = ask(&json!({ "op": "resourceReport", "table": table,
            "sessions": [row("a", false)], "previous": null }));

        let line = ask(
            &json!({ "op": "resourceSummary", "report": answer["previous"],
            "milliseconds": 4.26 }),
        );

        assert_eq!(
            line,
            "Resources · 1 sessions 200 MB · shared hosts 3.3 GB · helpers 300 MB · commands 0 MB \
             · unattributed 0 MB · Agent Watch 83 MB · swap 5.0 GB of 6.0 GB · pass 4.3 ms"
        );
    }

    /// The log line of a report handed back as text is the line of the report itself: the text
    /// carries every figure the line reads, not only what the next report needs.
    #[test]
    fn a_report_handed_back_as_text_logs_as_itself() {
        let open = row("a", false);
        let text = report_text(800_000_010.0, &open);

        assert_eq!(
            ask(&json!({ "op": "resourceSummary", "report": text, "milliseconds": 12.0 })),
            "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB \
             · unattributed 0 MB · pass 12.0 ms"
        );
        assert_eq!(
            ask(&json!({ "op": "shouldSample", "isEnabled": true,
                "sessions": [row("c", true), open] })),
            true
        );
        assert_eq!(
            ask(&json!({ "op": "shouldSample", "isEnabled": true, "sessions": [row("c", true)] })),
            false
        );
    }
}
