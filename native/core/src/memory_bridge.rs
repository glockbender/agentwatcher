//! The two files the app remembers between launches, `sessions-remembered.json` and
//! `session-resources.json`, for the Swift app (ADR-0032): when the session memory is written
//! again (`history_store`), the text of each file (`memory_files`), and what a file read back
//! holds.
//!
//! What was last written crosses back with each list (`Written`), the identities as this core
//! spells them, unread by the app, which decides with its own copy only when this core is
//! silent. A file this core cannot hold reads as an empty one, as the Swift reader reads one
//! that is not JSON. Writing the text and failing open when that does not work is the app's.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::engine_bridge::{self, Wait};
use crate::history_store::HistoryWrites;
use crate::memory_files::{
    ProcessPairing, ResourceRecord, SessionRecord, read_resource_history, read_session_memory,
    resource_history_file, session_memory_file,
};
use crate::time::Moment;

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Whether this session list goes to disk now, and the file's text when it does.
    /// `written` is what the last answer handed back; none on a launch's first list.
    #[serde(rename_all = "camelCase")]
    SessionMemoryWrite {
        sessions: Vec<SessionRecord>,
        awaiting: BTreeMap<String, Wait>,
        agent_processes: Vec<ProcessPairing>,
        moment: f64,
        written: Option<Written>,
    },
    /// The text of `session-resources.json` for these records.
    ResourceHistoryFile {
        records: BTreeMap<String, ResourceRecord>,
    },
}

/// What the session memory was last written with: the moment in nanoseconds since 1970, which
/// a double read back and written again would move, and the identities as this core spells
/// them.
#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Written {
    last_write_at: Option<i64>,
    identities: BTreeSet<String>,
}

/// The answer to one rule, or `None` when a value in it is not one this core reads.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::SessionMemoryWrite {
            sessions,
            awaiting,
            agent_processes,
            moment,
            written,
        } => {
            let sessions = sessions
                .into_iter()
                .map(SessionRecord::snapshot)
                .collect::<Option<Vec<_>>>()?;
            let awaiting = awaiting
                .into_iter()
                .map(|(id, wait)| Some((id, wait.wait()?)))
                .collect::<Option<BTreeMap<_, _>>>()?;
            let agent_processes = agent_processes
                .into_iter()
                .map(ProcessPairing::pairing)
                .collect::<Option<Vec<_>>>()?;
            let written = written.unwrap_or_default();
            let mut writes = HistoryWrites::resumed(
                written.last_write_at.map(Moment::from_unix_nanoseconds),
                written.identities,
            );
            let file = writes
                .should_write(
                    &sessions,
                    &awaiting,
                    &agent_processes,
                    engine_bridge::moment(moment)?,
                )
                .then(|| session_memory_file(&sessions, &awaiting, &agent_processes))
                .flatten()
                .and_then(|bytes| String::from_utf8(bytes).ok());
            json!({
                "file": file,
                "written": Written {
                    last_write_at: writes.last_write_at().map(Moment::unix_nanoseconds),
                    identities: writes.written_identities().clone(),
                },
            })
        }
        Rule::ResourceHistoryFile { records } => {
            let records = records
                .into_iter()
                .map(|(id, record)| Some((id, record.record()?)))
                .collect::<Option<BTreeMap<_, _>>>()?;
            json!(String::from_utf8(resource_history_file(&records)?).ok()?)
        }
    })
}

/// The session memory in a file's bytes, as the app's own types spell it: empty lists when
/// the bytes are not the file.
pub(crate) fn read_sessions(bytes: &[u8]) -> Option<Value> {
    let memory = read_session_memory(bytes);
    Some(json!({
        "sessions": memory.sessions.iter().map(SessionRecord::of).collect::<Option<Vec<_>>>()?,
        "agentProcesses": memory
            .agent_processes
            .iter()
            .map(ProcessPairing::of)
            .collect::<Option<Vec<_>>>()?,
    }))
}

/// The records in `session-resources.json`, by session identifier, as the app's own types
/// spell them: none when the bytes are not that file.
pub(crate) fn read_resources(bytes: &[u8]) -> Option<Value> {
    serde_json::to_value(
        read_resource_history(bytes)
            .iter()
            .map(|(id, record)| Some((id.clone(), ResourceRecord::of(record)?)))
            .collect::<Option<BTreeMap<_, _>>>()?,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, phase: &str, heard: f64) -> Value {
        json!({ "id": id, "source": "claude", "arrivalIndex": 0, "mode": "unknown",
            "phase": phase, "activities": [], "lastObservedAt": heard })
    }

    fn write(sessions: &[Value], moment: f64, written: Option<&Value>) -> Value {
        let rule = json!({ "rule": "sessionMemoryWrite", "sessions": sessions, "awaiting": {},
            "agentProcesses": [], "moment": moment, "written": written });
        let answer = serde_json::from_value(rule).ok().and_then(answer);
        assert!(
            answer.as_ref().is_some_and(|it| it["written"].is_object()),
            "{answer:?}"
        );
        answer.unwrap_or_default()
    }

    /// A wait is read as the engine reads it: a moment past what this core holds stops at its
    /// end rather than refusing the whole list, so the file is still written.
    #[test]
    fn a_wait_out_of_range_is_clamped_and_the_file_still_written() {
        let rule = json!({ "rule": "sessionMemoryWrite",
            "sessions": [session("a", "waitingForUser", 1.0)],
            "awaiting": { "a": { "dialogs": [], "observedAt": 1.0e300 } },
            "agentProcesses": [], "moment": 100.0, "written": null });
        let answer = serde_json::from_value(rule).ok().and_then(answer);
        assert!(
            answer.as_ref().is_some_and(|it| it["file"].is_string()),
            "{answer:?}"
        );
    }

    #[test]
    fn an_age_waits_out_the_minute_and_a_new_session_does_not() {
        let first = write(&[session("a", "executing", 0.0)], 100.0, None);
        assert!(first["file"].is_string(), "{first}");
        let aged = write(
            &[session("a", "executing", 30.0)],
            159.0,
            Some(&first["written"]),
        );
        assert!(aged["file"].is_null(), "{aged}");
        let minute = write(
            &[session("a", "executing", 30.0)],
            160.0,
            Some(&aged["written"]),
        );
        assert!(minute["file"].is_string());
        let joined = write(
            &[session("a", "executing", 30.0), session("b", "idle", 1.0)],
            161.0,
            Some(&minute["written"]),
        );
        assert!(joined["file"].is_string());
        let back = write(
            &[session("a", "executing", 30.0), session("b", "idle", 1.0)],
            10.0,
            Some(&joined["written"]),
        );
        assert!(back["file"].is_string(), "a clock set back writes");
    }

    #[test]
    fn a_file_read_back_is_the_list_written() {
        let written = write(&[session("a", "waitingForUser", 5.0)], 100.0, None);
        let text = written["file"].as_str().unwrap_or_default();
        let read = read_sessions(text.as_bytes()).unwrap_or_default();
        assert_eq!(read["sessions"][0]["id"], "a");
        assert_eq!(read["agentProcesses"], json!([]));
        assert_eq!(
            read_sessions(b"not json"),
            Some(json!({ "sessions": [], "agentProcesses": [] }))
        );
        let records = json!({ "rule": "resourceHistoryFile",
            "records": { "a": { "peakFootprint": 10, "cpuTime": 1.5, "lastSeenAt": 7.0 } } });
        let text = serde_json::from_value(records)
            .ok()
            .and_then(answer)
            .unwrap_or_default();
        let read = read_resources(text.as_str().unwrap_or_default().as_bytes());
        assert_eq!(
            read,
            Some(json!({ "a": { "peakFootprint": 10, "cpuTime": 1.5, "lastSeenAt": 7.0 } }))
        );
    }
}
