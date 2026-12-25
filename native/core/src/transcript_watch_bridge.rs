//! Where a watched transcript is read from and what one read found (`transcript_watch`), for the
//! Swift app (ADR-0032).
//!
//! The app opens the file, learns its end and reads the bytes; the core says whether the saved
//! offset still means anything, where a first read starts, and what the bytes say: where the
//! next read starts, the facts and the newest record, with the line cut off at a first read's
//! start skipped and everything before the watch began left out.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine_bridge::{Fact, Signals, moment, optional};
use crate::history::RememberedWaitEvidence;
use crate::memory_files::{Dialog, file_seconds};
use crate::time::Moment;
use crate::transcript_reader::TranscriptReadError;
use crate::transcript_watch::{self, TranscriptRead};
use crate::wire::AgentSource;

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Whether the saved offset no longer means anything for a file that ends at `end`.
    Resynchronizes { offset: u64, end: u64 },
    /// Where the first live read of a file that ends at `end` starts.
    FirstReadStart { end: u64 },
    /// Whether `file` is a transcript of the default Codex folder, the first of `roots`: only
    /// that folder's quota is the account's own. Each is the components of a canonical path.
    IsDefaultCodexTranscript {
        source: AgentSource,
        file: Vec<String>,
        roots: Vec<Vec<String>>,
    },
    /// Whether catching up after a restart reads the file's tail.
    #[serde(rename_all = "camelCase")]
    NeedsTail {
        source: AgentSource,
        wait_has_dialogs: bool,
        is_default_codex_transcript: bool,
    },
}

/// The rule's answer.
pub(crate) fn answer(rule: &Rule) -> Value {
    match rule {
        Rule::Resynchronizes { offset, end } => {
            json!(transcript_watch::resynchronized(*offset, *end).is_some())
        }
        Rule::FirstReadStart { end } => json!(transcript_watch::first_read_start(*end)),
        Rule::IsDefaultCodexTranscript {
            source,
            file,
            roots,
        } => json!(transcript_watch::is_default_codex_transcript(
            file, *source, roots
        )),
        Rule::NeedsTail {
            source,
            wait_has_dialogs,
            is_default_codex_transcript,
        } => json!(transcript_watch::needs_tail(
            *source,
            *wait_has_dialogs,
            *is_default_codex_transcript
        )),
    }
}

/// Which read the bytes are for.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Read {
    /// The bytes from `offset` to the end, read at `observedAt`.
    #[serde(rename_all = "camelCase")]
    Ordinary { offset: u64, observed_at: f64 },
    /// The bytes from `start` to the end, read for what happened after `boundary`. What the
    /// file's opening said about the session stands where these bytes say nothing newer.
    First {
        start: u64,
        boundary: f64,
        opening: Signals,
    },
}

/// What one read found, as `{"read": …}`, or `{"incrementTooLarge": count}` for bytes past the
/// reader's limit; `None` when a moment in the question or the answer is not one this core
/// holds.
pub(crate) fn read(read: Read, source: AgentSource, bytes: &[u8]) -> Option<Value> {
    let found = match read {
        Read::Ordinary {
            offset,
            observed_at,
        } => transcript_watch::ordinary(offset, bytes, source, moment(observed_at)?),
        Read::First {
            start,
            boundary,
            opening,
        } => transcript_watch::first_read(start, bytes, source, moment(boundary)?).map(|found| {
            TranscriptRead {
                signals: opening.signals().merging(&found.signals),
                ..found
            }
        }),
    };
    Some(match found {
        Ok(read) => json!({ "read": {
            "offset": read.offset,
            "facts": read.facts.iter().map(Fact::of).collect::<Option<Vec<_>>>()?,
            "newestRecordAt": optional(read.newest_record_at, file_seconds).ok()?,
            "signals": Signals::of(&read.signals),
            "parsedFrom": read.parsed.start,
            "parsedTo": read.parsed.end,
        } }),
        Err(TranscriptReadError::IncrementTooLarge { actual_byte_count }) => {
            json!({ "incrementTooLarge": actual_byte_count })
        }
    })
}

/// What a tail says about a wait on `dialogs`, as `SessionHistory.RememberedWaitEvidence`
/// spells it, or `null` when the tail cannot be read.
pub(crate) fn tail_wait_evidence(
    bytes: &[u8],
    source: AgentSource,
    dialogs: Vec<Dialog>,
) -> Option<Value> {
    let wait = crate::history::RememberedWait {
        dialogs: dialogs.into_iter().map(Dialog::dialog).collect(),
        observed_at: Moment::from_unix_nanoseconds(0),
        codex_questions: std::collections::BTreeMap::new(),
    };
    let Some(evidence) = transcript_watch::tail_wait_evidence(Some(bytes), &wait, source) else {
        return Some(Value::Null);
    };
    evidence_value(&evidence)
}

/// A moment of the evidence in seconds. An undated record is dated at the first moment the core
/// holds, which no double names; it is written as the first whole second, the date Swift's own
/// read of the tail at `distantPast` gives it.
fn evidence_seconds(moment: Moment) -> Option<f64> {
    const FIRST: i64 = i64::MIN / 1_000_000_000 * 1_000_000_000;
    file_seconds(Moment::from_unix_nanoseconds(
        moment.unix_nanoseconds().max(FIRST),
    ))
}

pub(crate) fn evidence_value(evidence: &RememberedWaitEvidence) -> Option<Value> {
    Some(json!({
        "dialogs": evidence.dialogs.iter().map(|dialog| Some(json!({
            "dialog": Dialog::of(&dialog.dialog),
            "callEndedAt": optional(dialog.call_ended_at, evidence_seconds).ok()?,
        }))).collect::<Option<Vec<_>>>()?,
        "newestInterruptionAt": optional(evidence.newest_interruption_at, evidence_seconds).ok()?,
        "openCodexQuestions": evidence.open_codex_questions,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query_about;

    fn ask(question: &Value, bytes: &[u8]) -> Value {
        let answer = query_about(question.to_string().as_bytes(), bytes);
        assert!(answer.is_some(), "{question}");
        serde_json::from_slice::<Value>(&answer.unwrap_or_default()).unwrap_or_default()["result"]
            .clone()
    }

    #[test]
    fn an_undated_interruption_is_written_as_the_first_whole_second() {
        let tail = br#"{"type":"user","interruptedMessageId":"old","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}
"#;
        let evidence = ask(
            &json!({ "op": "tailWaitEvidence", "source": "claude", "dialogs": [{ "kind": "approval" }] }),
            tail,
        );
        // `i64::MIN` nanoseconds rounded up to a whole second, in seconds since 2001.
        assert_eq!(
            evidence["newestInterruptionAt"],
            json!(-9_223_372_036.0 - 978_307_200.0)
        );
        assert_eq!(evidence["dialogs"][0]["callEndedAt"], Value::Null);
    }

    #[test]
    fn an_asking_subagents_end_is_answered_as_a_fact() {
        let line = |kind: &str| {
            format!(
                r#"{{"timestamp":"2001-01-01T00:00:05Z","type":"event_msg","payload":{{"type":"{kind}"}}}}"#
            ) + "\n"
        };
        let question = json!({ "op": "subagentEnd", "label": "thread" });
        let running = line("task_started");
        assert_eq!(ask(&question, running.as_bytes()), Value::Null);
        let stopped = running + &line("turn_aborted");
        assert_eq!(
            ask(&question, stopped.as_bytes()),
            json!({ "workEnded": { "activityID": "thread", "at": 5.0 } })
        );
    }

    #[test]
    fn a_first_read_skips_the_cut_record_and_says_what_it_parsed() {
        let bytes = b"cut\"}\n{\"timestamp\":\"2026-09-05T02:10:30Z\"}\n{\"half";
        let read = ask(
            &json!({ "op": "watchTranscript", "source": "claude",
                "read": { "kind": "first", "start": 100, "boundary": 0.0,
                    "opening": { "gitBranch": "main" } } }),
            bytes,
        );
        assert_eq!(read["read"]["signals"]["gitBranch"], "main");
        assert_eq!(read["read"]["parsedFrom"], 6);
        assert_eq!(read["read"]["parsedTo"], 6 + 37);
        assert_eq!(read["read"]["offset"], 100 + 6 + 37);
        let resynchronizes = crate::engine_bridge::query(
            br#"{"op":"transcriptWatchRule","rule":{"rule":"resynchronizes","offset":9,"end":8}}"#,
        );
        let answer: Value =
            serde_json::from_slice(&resynchronizes.unwrap_or_default()).unwrap_or_default();
        assert_eq!(answer["result"], true);
    }
}
