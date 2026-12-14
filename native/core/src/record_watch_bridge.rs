//! When Claude Code's record of a process is read (`record_watch`), for the Swift app (ADR-0032).
//!
//! The app keeps the watch: each watched row, its process and the reading last announced for
//! it, as `ClaudeSessionStatus` spells one. It hands the watch in with every question and takes
//! it back with the answer. A reading crosses back as the app wrote it, never spelled again
//! here: the app compares readings as it holds them, and this core promises no moment comes
//! back from nanoseconds as the same number of seconds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::engine_bridge::Status;
use crate::memory_files::SessionRecord;
use crate::process::ClaudeSessionStatus;
use crate::record_watch::{RecordWatch, RecordWatchChange};

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// A new session list: what it asks of the timer, and the watch after it. `running` is
    /// whether the app's timer runs.
    Update {
        sessions: Vec<SessionRecord>,
        watched: Vec<Entry>,
        running: bool,
    },
    /// Whether a reading of a watched row's record, the one of process `processID`, is news,
    /// and the watch after it.
    #[serde(rename_all = "camelCase")]
    Reading {
        watched: Vec<Entry>,
        #[serde(rename = "sessionID")]
        session_id: String,
        #[serde(rename = "processID")]
        process_id: i32,
        status: Value,
    },
}

/// One watched row.
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct Entry {
    id: String,
    #[serde(rename = "processID")]
    process_id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    announced: Option<Value>,
}

fn status(value: &Value) -> Option<ClaudeSessionStatus> {
    serde_json::from_value::<Status>(value.clone())
        .ok()?
        .status()
}

fn resumed(watched: &[Entry], running: bool) -> Option<RecordWatch> {
    let entries = watched
        .iter()
        .map(|entry| {
            let announced = entry.announced.as_ref().map(status);
            if announced.as_ref().is_some_and(Option::is_none) {
                return None;
            }
            Some((entry.id.clone(), entry.process_id, announced.flatten()))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(RecordWatch::resumed(entries, running))
}

/// The watch as the app keeps it: each reading as the app wrote it, the one just announced
/// included.
fn entries(watch: &RecordWatch, given: &[Entry], announced: Option<(&str, &Value)>) -> Vec<Entry> {
    let given: BTreeMap<&str, &Entry> = given
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect();
    watch
        .entries()
        .into_iter()
        .map(|(id, process_id, status)| Entry {
            id: id.to_owned(),
            process_id,
            announced: status.and_then(|_| match announced {
                Some((news, value)) if news == id => Some(value.clone()),
                _ => given.get(id).and_then(|entry| entry.announced.clone()),
            }),
        })
        .collect()
}

/// The answer to one rule, or `None` when a value in it is not one this core reads.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Update {
            sessions,
            watched,
            running,
        } => {
            let sessions = sessions
                .into_iter()
                .map(SessionRecord::snapshot)
                .collect::<Option<Vec<_>>>()?;
            let mut watch = resumed(&watched, running)?;
            let change = match watch.update(&sessions) {
                RecordWatchChange::Stop => "stop",
                RecordWatchChange::Keep => "keep",
                RecordWatchChange::StartAndReadNow => "startAndReadNow",
            };
            json!({ "change": change, "watched": entries(&watch, &watched, None) })
        }
        Rule::Reading {
            watched,
            session_id,
            process_id,
            status: reading,
        } => {
            let mut watch = resumed(&watched, false)?;
            let parsed = status(&reading)?;
            // A record read before the row moved to another process says nothing about it.
            let current = watch
                .entries()
                .iter()
                .any(|&(id, process, _)| id == session_id && process == process_id);
            let news = current && watch.reading(&session_id, parsed);
            let announced = news.then_some((session_id.as_str(), &reading));
            json!({ "news": news, "watched": entries(&watch, &watched, announced) })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(rule: &Value) -> Value {
        let answer = serde_json::from_value(rule.clone()).ok().and_then(answer);
        assert!(answer.is_some(), "{rule}");
        answer.unwrap_or_default()
    }

    fn waiting(id: &str, process: i32) -> Value {
        json!({ "id": id, "source": "claude", "arrivalIndex": 0, "mode": "unknown",
            "phase": "waitingForUser", "activities": [], "lastObservedAt": 0.0,
            "agentProcessID": process })
    }

    #[test]
    fn a_reading_is_news_once_and_crosses_back_as_it_was_written() {
        let started = ask(&json!({ "rule": "update", "sessions": [waiting("a", 7)],
            "watched": [], "running": false }));
        assert_eq!(started["change"], "startAndReadNow");
        assert_eq!(started["watched"], json!([{ "id": "a", "processID": 7 }]));
        // A moment that comes back from nanoseconds as another number of seconds.
        let reading = json!({ "state": "waiting", "updatedAt": 0.123_456_789_1 });
        let stale = ask(&json!({ "rule": "reading", "watched": started["watched"],
            "sessionID": "a", "processID": 6, "status": reading }));
        assert_eq!(stale["news"], false);
        assert_eq!(stale["watched"], started["watched"]);
        let first = ask(&json!({ "rule": "reading", "watched": started["watched"],
            "sessionID": "a", "processID": 7, "status": reading }));
        assert_eq!(first["news"], true);
        assert_eq!(first["watched"][0]["announced"], reading);
        let again = ask(&json!({ "rule": "reading", "watched": first["watched"],
            "sessionID": "a", "processID": 7, "status": reading }));
        assert_eq!(again["news"], false);
        let kept = ask(&json!({ "rule": "update", "sessions": [waiting("a", 7)],
            "watched": again["watched"], "running": true }));
        assert_eq!(kept["change"], "keep");
        assert_eq!(kept["watched"][0]["announced"], reading);
        let other = ask(&json!({ "rule": "update", "sessions": [waiting("a", 8)],
            "watched": kept["watched"], "running": true }));
        assert_eq!(other["watched"], json!([{ "id": "a", "processID": 8 }]));
        let stopped = ask(&json!({ "rule": "update", "sessions": [],
            "watched": other["watched"], "running": true }));
        assert_eq!(stopped["change"], "stop");
        assert!(
            serde_json::from_value(json!({ "rule": "reading", "watched": [],
                "sessionID": "a", "processID": 7,
                "status": { "state": "asleep", "updatedAt": 1.0 } }))
            .ok()
            .and_then(answer)
            .is_none()
        );
    }
}
