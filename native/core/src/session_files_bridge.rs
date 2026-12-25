//! What the app reads in an agent's own files and what those files are called, for the Swift app
//! (ADR-0032): the folders an agent keeps, the labels identifiers are known by, a session's name
//! and folder, the account's Codex quota, and Claude Code's record of a live process. The rules
//! are `agent_folders`, `session_description`, `working_copies`, `codex_quota` and `process`.
//!
//! The app finds a file, resolves its links and reads its bytes. An identifier inside them comes
//! back as its label only (ADR-0001), except the one name Claude.app's link is made of.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent_folders::{
    AgentFolders, Folder, default_folder_name, folder_label, transcript_root_name, variable_name,
};
use crate::capture::{MAXIMUM_INPUT_BYTE_COUNT, label_for_raw_identifier};
use crate::codex_quota;
use crate::desktop_session_link::claude_for_record;
use crate::engine_bridge::{Limits, moment, optional};
use crate::memory_files::file_seconds;
use crate::process::{ClaudeSessionRecord, ClaudeSessionState, ClaudeSessionStatus};
use crate::session_description::{
    CODEX_SESSION_META_BYTE_COUNT, TRANSCRIPT_TAIL_BYTE_COUNT,
    claude_description_in_transcript_tail, codex_thread_name,
};
use crate::text::sanitized_description;
use crate::transcript_locator::{CODEX_ARCHIVE_NAME, CODEX_THREAD_INDEX_NAME, NEWEST_DAYS};
use crate::wire::{AgentSource, SessionDescription};
use crate::working_copies::codex_working_directory;

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The names of each agent's folder, the variable that moves it and what lies in it.
    Vocabulary,
    /// The label a raw identifier is known by.
    Label { identifier: String },
    /// The label a folder is known by, from its canonical path.
    #[serde(rename_all = "camelCase")]
    FolderLabel { canonical_path: String },
    /// The name of Claude Code's record of a process.
    ClaudeRecordName {
        #[serde(rename = "processID")]
        process_id: i32,
    },
    /// The process each of these files of the records' folder is about, `null` for no record.
    ClaudeRecordProcesses { names: Vec<String> },
    /// Which of the records found for one process counts (`ClaudeSessionRecord::choose`), by its
    /// place, `null` for none. `startedAt` is when the system says the process started.
    #[serde(rename_all = "camelCase")]
    ClaudeRecordAmong {
        records: Vec<String>,
        #[serde(rename = "processID")]
        process_id: i32,
        started_at: Option<f64>,
    },
    /// Which of these readings of one account's quota is taken, by the moments they were made.
    #[serde(rename_all = "camelCase")]
    NewestQuota { observed_at: Vec<f64> },
    /// Which of the folders a person listed for an agent count beside its default one, by their
    /// place in the list. Each is its canonical path.
    Listed { default: String, added: Vec<String> },
}

/// The rule's answer.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Vocabulary => json!({
            "agents": AgentSource::ALL.map(|source| json!({
                "source": source,
                "folder": default_folder_name(source),
                "variable": variable_name(source),
                "transcripts": transcript_root_name(source),
            })),
            "codexArchive": CODEX_ARCHIVE_NAME,
            "codexThreadIndex": CODEX_THREAD_INDEX_NAME,
            "newestDays": NEWEST_DAYS,
            "claudeRecords": ClaudeSessionRecord::FOLDER,
            "maximumHookByteCount": MAXIMUM_INPUT_BYTE_COUNT,
            "transcriptTailByteCount": TRANSCRIPT_TAIL_BYTE_COUNT,
            "codexSessionMetaByteCount": CODEX_SESSION_META_BYTE_COUNT,
        }),
        Rule::Label { identifier } => json!(label_for_raw_identifier(&identifier)),
        Rule::FolderLabel { canonical_path } => json!(folder_label(&canonical_path)),
        Rule::ClaudeRecordName { process_id } => json!(ClaudeSessionRecord::file_name(process_id)),
        Rule::ClaudeRecordProcesses { names } => json!(
            names
                .iter()
                .map(|name| ClaudeSessionRecord::process_of_file(name))
                .collect::<Vec<_>>()
        ),
        Rule::ClaudeRecordAmong {
            records,
            process_id,
            started_at,
        } => {
            let started_at = optional(started_at, moment).ok()?;
            json!(ClaudeSessionRecord::choose(&records, process_id, || {
                started_at
            }))
        }
        Rule::NewestQuota { observed_at } => {
            let moments: Option<Vec<_>> = observed_at.into_iter().map(moment).collect();
            json!(codex_quota::newest_reading(moments?))
        }
        Rule::Listed { default, added } => json!(listed(default, added)),
    })
}

fn listed(default: String, added: Vec<String>) -> Vec<usize> {
    let folder = |folder, canonical_path| Folder {
        folder,
        canonical_path,
    };
    // One agent is asked about at a time, so the other's list is never read.
    let folders = AgentFolders::new(
        folder(None, default),
        folder(None, String::new()),
        added
            .into_iter()
            .enumerate()
            .map(|(place, path)| (AgentSource::Claude, folder(Some(place), path))),
    );
    folders
        .folders(AgentSource::Claude)
        .copied()
        .flatten()
        .collect()
}

/// One question about the bytes of a file, under `reading`.
#[derive(Deserialize)]
#[serde(tag = "file", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// What a session calls itself, capped as text from outside: from the tail of a Claude
    /// transcript, or the thread's name from Codex's index.
    Description { source: AgentSource, label: String },
    /// The folder a Codex thread was started for, from the head of its transcript.
    CodexFolder { label: String },
    /// The account's newest Codex quota in the tail of one chat's transcript.
    CodexQuota { label: String },
    /// Claude Code's record of the live process `processID`, whose start the system gives as
    /// `startedAt`; `null` for a record of another process or another run.
    #[serde(rename_all = "camelCase")]
    ClaudeRecord {
        #[serde(rename = "processID")]
        process_id: i32,
        started_at: Option<f64>,
    },
    /// What Claude Code's record says its session is doing.
    ClaudeStatus,
}

/// What the bytes say, or `None` when a moment in the question or the answer is not one this
/// core holds. A file that says nothing answers `null`.
pub(crate) fn read(reading: Reading, bytes: &[u8]) -> Option<Value> {
    Some(match reading {
        Reading::Description { source, label } => {
            let described = match source {
                AgentSource::Claude => claude_description_in_transcript_tail(bytes),
                AgentSource::Codex => SessionDescription {
                    title: codex_thread_name(&label, bytes),
                    ..SessionDescription::default()
                },
            };
            json!(sanitized_description(Some(&described)))
        }
        Reading::CodexFolder { label } => {
            // The app hands in files of a Mac, where a path that names no root is relative.
            json!(codex_working_directory(bytes, &label, |path| path.starts_with('/')))
        }
        Reading::CodexQuota { label } => match codex_quota::latest_in_tail(bytes, &label) {
            Some(usage) => json!({
                "limits": Limits::of(&usage.limits)?,
                "chatTokens": usage.chat_tokens,
                "sessionLabel": usage.session_label,
            }),
            None => Value::Null,
        },
        Reading::ClaudeRecord {
            process_id,
            started_at,
        } => {
            let started_at = optional(started_at, moment).ok()?;
            match ClaudeSessionRecord::live(bytes, process_id, started_at) {
                Some(record) => json!({
                    "processID": record.process_id,
                    "startedAt": optional(record.started_at, file_seconds).ok()?,
                    "sessionLabel": record.session_label(),
                    "isDesktopSession": record.is_desktop_session,
                    "isHeadlessRun": record.is_headless_run,
                    "desktopSessionID": record.desktop_session_id,
                    "link": record
                        .session_label()
                        .and_then(|own| claude_for_record(&record, &own)),
                }),
                None => Value::Null,
            }
        }
        Reading::ClaudeStatus => match ClaudeSessionStatus::from_session_record(bytes) {
            Some(status) => json!({
                "state": match status.state {
                    ClaudeSessionState::Busy => "busy",
                    ClaudeSessionState::Idle => "idle",
                    ClaudeSessionState::Waiting => "waiting",
                    ClaudeSessionState::Shell => "shell",
                },
                "updatedAt": file_seconds(status.updated_at)?,
            }),
            None => Value::Null,
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::capture::label_for_raw_identifier;
    use crate::engine_bridge::{query, query_about};

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "sessionFilesRule", "rule": rule });
        let answer = query(question.to_string().as_bytes()).expect("the core reads the rule");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    fn read(reading: &Value, bytes: &[u8]) -> Value {
        let question = json!({ "op": "readSessionFile", "reading": reading });
        let answer = query_about(question.to_string().as_bytes(), bytes)
            .expect("the core reads the question");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn a_listed_folder_counts_once_and_never_when_it_is_the_default() {
        assert_eq!(
            ask(
                &json!({ "rule": "listed", "default": "/h/.codex", "added": ["/a", "/h/.codex", "/b", "/a"] })
            ),
            json!([0, 2])
        );
    }

    #[test]
    fn a_name_read_from_a_file_is_capped_like_one_from_the_socket() {
        let long = "x".repeat(400);
        let tail = format!("{}\n", json!({ "type": "ai-title", "aiTitle": long }));
        let described = read(
            &json!({ "file": "description", "source": "claude", "label": "" }),
            tail.as_bytes(),
        );
        assert_eq!(described["title"].as_str().map(str::len), Some(120));

        let index = format!("{}\n", json!({ "id": "t", "thread_name": "Fix\nit" }));
        let codex = |label: &str| {
            read(
                &json!({ "file": "description", "source": "codex", "label": label }),
                index.as_bytes(),
            )
        };
        assert_eq!(
            codex(&label_for_raw_identifier("t")),
            json!({ "title": "Fix it" })
        );
        assert_eq!(codex("id_other"), Value::Null);
    }

    #[test]
    fn a_record_answers_for_its_own_run_of_the_process_and_names_no_session() {
        let record = json!({ "pid": 42, "sessionId": "raw", "startedAt": 1_000_000_000_000_i64,
            "entrypoint": "claude-desktop", "hostSessionId": "local_a", "status": "waiting",
            "statusUpdatedAt": 1_000_000_000_000_i64 })
        .to_string();
        // Seconds since 2001, as Swift writes a moment.
        let started = 1_000_000_000.0 - 978_307_200.0;
        let ask = |process_id: i32, started_at: Value| {
            read(
                &json!({ "file": "claudeRecord", "processID": process_id, "startedAt": started_at }),
                record.as_bytes(),
            )
        };
        let found = ask(42, json!(started + 3.0));
        assert_eq!(
            found["sessionLabel"],
            json!(label_for_raw_identifier("raw"))
        );
        assert_eq!(found["desktopSessionID"], json!("local_a"));
        assert_eq!(
            found["link"],
            json!("claude://code/continue?session=local_a")
        );
        assert!(!found.to_string().contains("\"raw\""));
        assert_eq!(ask(42, json!(started + 61.0)), Value::Null);
        assert_eq!(ask(42, Value::Null), Value::Null);
        assert_eq!(ask(43, json!(started)), Value::Null);

        assert_eq!(
            read(&json!({ "file": "claudeStatus" }), record.as_bytes()),
            json!({ "state": "waiting", "updatedAt": started })
        );
        assert_eq!(read(&json!({ "file": "claudeStatus" }), b"{"), Value::Null);
    }

    #[test]
    fn a_quota_and_a_folder_come_from_the_chats_own_file() {
        let tail = format!(
            "{}\n",
            json!({ "type": "event_msg", "timestamp": "2026-09-01T00:00:00Z", "payload": {
                "type": "token_count", "rate_limits": { "primary": { "used_percent": 5.0, "window_minutes": 300 } },
                "info": { "total_token_usage": { "total_tokens": 7 } } } })
        );
        let usage = read(
            &json!({ "file": "codexQuota", "label": "l" }),
            tail.as_bytes(),
        );
        assert_eq!(usage["chatTokens"], json!(7));
        assert_eq!(usage["limits"]["fiveHour"]["usedPercentage"], json!(5.0));
        assert_eq!(
            read(&json!({ "file": "codexQuota", "label": "l" }), b"{}\n"),
            Value::Null
        );

        let head = format!(
            "{}\n",
            json!({ "type": "session_meta", "payload": { "id": "t", "cwd": "/w" } })
        );
        let label = label_for_raw_identifier("t");
        assert_eq!(
            read(
                &json!({ "file": "codexFolder", "label": label }),
                head.as_bytes()
            ),
            json!("/w")
        );
    }
}
