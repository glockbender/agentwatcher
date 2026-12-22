//! Reads facts out of the tail of a session transcript.
//!
//! Pure: bytes in, facts out. The file, the offset and the schedule belong to the caller, so
//! every rule here is checked without touching a disk.
//!
//! Only a few kinds of record are looked at out of the many a transcript holds. Every other
//! line is skipped by its shape without its content being kept: prompts and command output
//! pass through a parse and are dropped.

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::capture::label_for_raw_identifier;
use crate::foreign_json::{
    self, Object, as_array, as_bool, as_number, as_object, as_objects, as_str, is_absent,
};
use crate::json::whole_number;
use crate::session::{ActivityKind, SessionThreadKind};
use crate::time::Moment;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::wire::AgentSource;

/// What one read of a transcript's tail produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptIncrement {
    pub facts: Vec<TranscriptFact>,
    /// How far the caller may advance its saved offset: the end of the last complete line.
    ///
    /// The agent may be part-way through writing the last one, and a half-written line is not
    /// a fact — it is the same fact arriving later.
    pub consumed_byte_count: usize,
    /// When the newest record in this increment was written, over every line and not only the
    /// interesting ones.
    ///
    /// A session that is thinking, or writing a long answer, produces lines this reader has no
    /// facts to take from — and those lines are still proof it is alive. Without them a turn
    /// that calls no tool for three minutes is reported as silence nothing accounts for, which
    /// is a warning about a healthy session.
    ///
    /// `None` when no line carried a timestamp this reader could parse. The caller decides
    /// what to put in its place, because only the caller knows when it read.
    pub newest_record_at: Option<Moment>,
    /// What the session said about itself in these lines. Never a lifecycle fact: nothing here
    /// moves a phase, and a session that names its model has not thereby done anything.
    pub signals: TranscriptSignals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptReadError {
    /// More has been appended than a live session can plausibly produce between two reads.
    ///
    /// Anything at this scale means the offset is wrong — a resumed session, a file replaced
    /// under the same name — and parsing megabytes to find out would hold the caller up for
    /// nothing. The caller re-syncs to the end of the file and reports it, because a re-sync
    /// silently skips whatever it jumped over.
    IncrementTooLarge { actual_byte_count: usize },
}

impl fmt::Display for TranscriptReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncrementTooLarge { actual_byte_count } => write!(
                formatter,
                "{actual_byte_count} bytes were appended, more than a session writes between two reads"
            ),
        }
    }
}

impl std::error::Error for TranscriptReadError {}

/// Four megabytes: far beyond what a session writes between two reads.
pub const MAXIMUM_INCREMENT_BYTE_COUNT: usize = 4 * 1_048_576;

/// How many bytes of the opening are worth reading.
///
/// A Codex opening record carries the whole system prompt, so a small window would cut the
/// record in half and find nothing.
pub const OPENING_BYTE_COUNT: usize = 256 * 1_024;

/// How many lines of the opening are searched: what stops a file whose first record is
/// missing from being scanned to its end.
const OPENING_RECORD_SEARCH_LIMIT: usize = 8;

/// The cap that keeps a model name a model name: this text goes straight into a row, and
/// nothing on the writing end promises its length.
const MAXIMUM_SIGNAL_TEXT_LENGTH: usize = 64;

/// Reads the facts and signals in `increment`, the bytes appended to a transcript since the
/// last read. A record with no timestamp of its own is dated `observed_at`.
///
/// # Errors
///
/// When the increment is larger than `MAXIMUM_INCREMENT_BYTE_COUNT`: nothing is parsed.
pub fn read(
    increment: &[u8],
    source: AgentSource,
    observed_at: Moment,
) -> Result<TranscriptIncrement, TranscriptReadError> {
    if increment.len() > MAXIMUM_INCREMENT_BYTE_COUNT {
        return Err(TranscriptReadError::IncrementTooLarge {
            actual_byte_count: increment.len(),
        });
    }

    let mut facts = Vec::new();
    let mut consumed_byte_count = 0;
    let mut newest_record_at: Option<Moment> = None;
    let mut signals = TranscriptSignals::default();
    for line in complete_lines(increment) {
        consumed_byte_count = line.end_in_increment;
        // A line that is not an object is not a failure. The format is undocumented and has
        // changed before; a reader that gave up here would take the whole session's
        // monitoring down over one unfamiliar line.
        let Some(record) = foreign_json::object(line.bytes) else {
            continue;
        };
        let stamped = as_str(record.get("timestamp")).and_then(timestamp);
        if let Some(stamped) = stamped {
            newest_record_at = Some(newest_record_at.map_or(stamped, |newest| newest.max(stamped)));
        }
        let at = stamped.unwrap_or(observed_at);
        match source {
            AgentSource::Claude => {
                facts.extend(claude_facts(&record, at));
                signals.merge(claude_signals(&record));
            }
            AgentSource::Codex => {
                facts.extend(codex_facts(&record, at));
                signals.merge(codex_signals(&record));
            }
        }
    }
    Ok(TranscriptIncrement {
        facts,
        consumed_byte_count,
        newest_record_at,
        signals,
    })
}

// MARK: - Claude

fn claude_facts(record: &Object, at: Moment) -> Vec<TranscriptFact> {
    if let Some(text) = absorbed_notification(record) {
        return ended_work(text, at);
    }
    let Some(message) = as_object(record.get("message")) else {
        return Vec::new();
    };
    let said_by = |role: &str| {
        as_str(record.get("type")) == Some(role) && as_str(message.get("role")) == Some(role)
    };
    let is_user = said_by("user");
    let is_assistant = said_by("assistant");
    // A task notification is a system-origin user message, not text generated by the
    // assistant or typed by the person. Actual notifications carry string content.
    if is_user
        && as_str(record.get("promptSource")) == Some("system")
        && as_object(record.get("origin")).and_then(|origin| as_str(origin.get("kind")))
            == Some("task-notification")
        && let Some(text) = as_str(message.get("content"))
    {
        let ended = ended_work(text, at);
        if !ended.is_empty() {
            return ended;
        }
    }
    let Some(parts) = as_objects(message.get("content")) else {
        return Vec::new();
    };
    // Claude Code names the message it interrupted, but not when a permission question is refused:
    // there only `rowSource` says that Claude Code wrote the record, and not a person. Measured on
    // Claude Code 2.1.354. Older records with neither are indistinguishable from a literal user
    // quotation. Losing an ambiguous cancellation is safer than inventing one.
    let written_by_claude_code = as_str(record.get("interruptedMessageId"))
        .is_some_and(|id| !id.is_empty())
        || as_str(record.get("rowSource")) == Some("harness");
    if is_user
        && written_by_claude_code
        && let [only] = parts.as_slice()
        && as_str(only.get("type")) == Some("text")
        && matches!(
            as_str(only.get("text")),
            Some("[Request interrupted by user]" | "[Request interrupted by user for tool use]")
        )
    {
        return vec![TranscriptFact::TurnInterrupted { at }];
    }

    let mut facts = Vec::new();
    for part in parts {
        match as_str(part.get("type")) {
            // Advisor and nothing else. A web search runs on the same side and is written the
            // same way; a row has nothing to say about one, and naming it "advisor" would be
            // worse than staying silent.
            Some("server_tool_use")
                if is_assistant && as_str(part.get("name")) == Some("advisor") =>
            {
                if let Some(raw) = as_str(part.get("id")) {
                    facts.push(TranscriptFact::CallStarted {
                        activity_id: label_for_raw_identifier(raw),
                        kind: ActivityKind::Advisor,
                        at,
                    });
                }
            }
            // An advisor call reports back in a record of its own, but it names the call the
            // same way and means the same thing, so it ends the same way.
            Some(kind)
                if (kind == "tool_result" && is_user)
                    || (kind == "advisor_tool_result" && is_assistant) =>
            {
                if let Some(raw) = as_str(part.get("tool_use_id")) {
                    let activity_id = label_for_raw_identifier(raw);
                    facts.push(if as_bool(part.get("is_error")) == Some(true) {
                        TranscriptFact::CallFailed { activity_id, at }
                    } else {
                        TranscriptFact::CallReturned { activity_id, at }
                    });
                }
            }
            _ => {}
        }
    }
    if is_user && !facts.is_empty() {
        facts.extend(
            background_subagent(record).map(|raw| TranscriptFact::CallStarted {
                activity_id: label_for_raw_identifier(raw),
                kind: ActivityKind::Subagent,
                at,
            }),
        );
    }
    facts
}

/// The subagent a call launched in the background, by the identifier its own hooks carry. One
/// that had ended and is sent a message starts again under the same identifier, always in the
/// background. Measured on Claude Code 2.1.354. The call itself does not tell: without
/// `run_in_background`, and with it set to `true`, a launch goes either way. Measured on Claude
/// Code 2.1.353.
fn background_subagent(record: &Object) -> Option<&str> {
    let result = as_object(record.get("toolUseResult"))?;
    if as_bool(record.get("isSidechain")) == Some(true) {
        return None;
    }
    let launched = if as_bool(result.get("isAsync")) == Some(true) {
        as_str(result.get("agentId"))
    } else {
        as_str(result.get("resumedAgentId"))
    };
    launched.filter(|id| !id.is_empty())
}

/// The notification of a task that ended while the agent was at work: Claude Code hands it to the
/// running turn and writes it as an attachment, not as a message of its own. Measured on Claude
/// Code 2.1.354.
fn absorbed_notification(record: &Object) -> Option<&str> {
    let attachment = as_object(record.get("attachment"))?;
    let kind = as_object(attachment.get("origin")).and_then(|origin| as_str(origin.get("kind")));
    let is_notification = as_str(record.get("type")) == Some("attachment")
        && as_str(attachment.get("type")) == Some("queued_command")
        && kind == Some("task-notification")
        && as_bool(record.get("isSidechain")) != Some(true);
    as_str(attachment.get("prompt")).filter(|_| is_notification)
}

/// The work a task notification says is over. A command is in the row under its call and a
/// subagent under its own identifier, which is the task's, so the notification is read as the end
/// of both. A subagent that was stopped sends no hook: this is its only end. Measured on Claude
/// Code 2.1.354. `stopped` is said of work that did not finish, often with no call named.
fn ended_work(text: &str, at: Moment) -> Vec<TranscriptFact> {
    let is_over = text.starts_with("<task-notification>")
        && text.contains("</task-notification>")
        && element("status", text)
            .is_some_and(|status| matches!(status, "completed" | "failed" | "killed" | "stopped"));
    if !is_over {
        return Vec::new();
    }
    ["tool-use-id", "task-id"]
        .into_iter()
        .filter_map(|name| element(name, text))
        .map(|raw| TranscriptFact::WorkEnded {
            activity_id: label_for_raw_identifier(raw),
            at,
        })
        .collect()
}

/// One element's text, by searching for its two tags: the surrounding document is a
/// notification the agent wrote, not markup this reader has any business parsing.
fn element<'a>(name: &str, text: &'a str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let (_, after_open) = text.split_once(open.as_str())?;
    let (value, _) = after_open.split_once(close.as_str())?;
    (!value.is_empty()).then_some(value)
}

// MARK: - Codex

/// Codex ends a call in two different places, and both are needed.
///
/// A tool call and its output are separate records sharing a `call_id`, in a custom-tool and a
/// function-call shape. But a shell command is not one of those: it is an `item` of type
/// `CommandExecution` inside an `item_completed` record, identified by the item's own `id`.
fn codex_facts(record: &Object, at: Moment) -> Vec<TranscriptFact> {
    let Some(payload) = as_object(record.get("payload")) else {
        return Vec::new();
    };
    match (as_str(record.get("type")), as_str(payload.get("type"))) {
        (Some("response_item"), Some("custom_tool_call_output" | "function_call_output")) => {
            as_str(payload.get("call_id"))
                .map(|raw| TranscriptFact::CallReturned {
                    activity_id: label_for_raw_identifier(raw),
                    at,
                })
                .into_iter()
                .collect()
        }
        // A turn that ended well names no error, and its end comes with a hook. This one comes
        // with none. Measured on Codex 0.174.0-alpha.17 with a workspace out of credits; that
        // another error is written the same way is read from the record's shape.
        (Some("event_msg"), Some("task_complete")) => as_object(payload.get("error"))
            .map(|error| {
                if as_str(error.get("codex_error_info")) == Some("usage_limit_exceeded") {
                    TranscriptFact::TurnRateLimited { at }
                } else {
                    TranscriptFact::TurnFailed { at }
                }
            })
            .into_iter()
            .collect(),
        (Some("event_msg"), Some("item_completed")) => {
            let Some(item) = as_object(payload.get("item")) else {
                return Vec::new();
            };
            let Some(raw) = as_str(item.get("id")) else {
                return Vec::new();
            };
            let item_type = as_str(item.get("type"));
            if item_type == Some("AgentMessage")
                && as_str(item.get("delivery")) == Some("async")
                && is_question_call_id(raw)
                && let Some(questions) = as_array(item.get("questions"))
                && !questions.is_empty()
            {
                // Questions that carry no title ask nothing; the item is still a question
                // item, so it ends no call either.
                return questions
                    .iter()
                    .enumerate()
                    .filter(|(_, question)| {
                        as_str(question.as_object().and_then(|fields| fields.get("title")))
                            .is_some_and(|title| !title.is_empty())
                    })
                    .map(|(index, _)| TranscriptFact::CodexQuestionAsked {
                        activity_id: question_label(raw, index),
                        at,
                    })
                    .collect();
            }
            if item_type == Some("UserMessage") {
                if let Some(answers) = codex_answers(item, at) {
                    return answers;
                }
                if as_objects(item.get("content")).is_some_and(|content| {
                    content.iter().any(|part| {
                        as_str(part.get("type")) == Some("text")
                            && as_str(part.get("text")).is_some_and(|text| !text.trim().is_empty())
                    })
                }) {
                    return vec![TranscriptFact::CodexTextSubmitted { at }];
                }
            }
            vec![TranscriptFact::CallReturned {
                activity_id: label_for_raw_identifier(raw),
                at,
            }]
        }
        _ => Vec::new(),
    }
}

/// When the last turn in a Codex thread's file ended, or `None` while one is under way.
///
/// `tail` is the end of the file and may begin inside a record. The last turn decides: the file
/// of a subagent opens with a copy of its parent's history, an aborted turn included.
pub fn codex_turn_ended_at(tail: &[u8]) -> Option<Moment> {
    let mut ended_at = None;
    for line in complete_lines(tail) {
        let Some(record) = foreign_json::object(line.bytes) else {
            continue;
        };
        if as_str(record.get("type")) != Some("event_msg") {
            continue;
        }
        match as_object(record.get("payload")).and_then(|payload| as_str(payload.get("type"))) {
            Some("task_started") => ended_at = None,
            Some("turn_aborted" | "task_complete") => {
                ended_at = as_str(record.get("timestamp")).and_then(timestamp);
            }
            _ => {}
        }
    }
    ended_at
}

fn is_question_call_id(raw: &str) -> bool {
    raw.starts_with("call_") && raw != "call_"
}

fn question_label(call_id: &str, index: impl fmt::Display) -> String {
    label_for_raw_identifier(&format!("request_user_input_async:{call_id}:{index}"))
}

/// Codex writes the question an answer is for as a JSON list of three — the tool, the call
/// and the question's place in it — inside the reply, which is JSON itself.
#[derive(Deserialize)]
struct QuestionReference(
    String,
    String,
    #[serde(deserialize_with = "whole_number::required")] i64,
);

impl QuestionReference {
    /// The question's label, when the three name a question at all.
    fn activity_id(text: &str) -> Option<String> {
        let Self(tool, call_id, index) = serde_json::from_str(text).ok()?;
        (tool == "request_user_input_async" && is_question_call_id(&call_id) && index >= 0)
            .then(|| question_label(&call_id, index))
    }
}

/// The answers a reply gives, or `None` when the message is not a reply at all.
///
/// Three outcomes: a message that is not a reply is left to the rules after this one, a reply
/// that cannot be read answers nothing, and a reply that can names each question it answers
/// once.
fn codex_answers(item: &Object, at: Moment) -> Option<Vec<TranscriptFact>> {
    const OPEN: &str = "<send_user_message_question_reply>";
    const CLOSE: &str = "</send_user_message_question_reply>";

    let content = as_objects(item.get("content"))?;
    let [only] = content.as_slice() else {
        return None;
    };
    if as_str(only.get("type")) != Some("text") {
        return None;
    }
    let raw = as_str(only.get("text"))?;
    let json = without_one_trailing_newline(raw.strip_prefix(OPEN)?).strip_suffix(CLOSE)?;
    let Some(Value::Array(answers)) = foreign_json::value(json.as_bytes()) else {
        return Some(Vec::new());
    };
    let mut seen = BTreeSet::new();
    Some(
        answers
            .iter()
            .filter_map(|answer| {
                let fields = answer.as_object()?;
                as_str(fields.get("answer"))?;
                let activity_id =
                    QuestionReference::activity_id(as_str(fields.get("questionItemId"))?)?;
                seen.insert(activity_id.clone())
                    .then_some(TranscriptFact::CodexQuestionAnswered { activity_id, at })
            })
            .collect(),
    )
}

/// The text without the one line ending it may close with.
fn without_one_trailing_newline(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| {
            text.strip_suffix([
                '\n', '\r', '\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}',
            ])
        })
        .unwrap_or(text)
}

// MARK: - What a session says about itself

/// The opening record of a file, read once when it is first found.
///
/// Everything else here reads the tail, because the tail is where new facts are. These few
/// values are stated once at the top and never repeated, so they are the one thing a tail can
/// never deliver: the branch the session started on, and whether the thread is a person's or
/// an agent's.
///
/// Fail-open like every other parse. A head that cannot be read costs these values and
/// nothing else — the lifecycle facts are why the reader exists, and they come from the other
/// end of the file.
pub fn read_opening(head: &[u8], source: AgentSource) -> TranscriptSignals {
    if source != AgentSource::Codex {
        // Claude states its branch in the same records the hook sender already reads, and
        // reading it here as well would put two writers on one field.
        return TranscriptSignals::default();
    }
    for line in complete_lines(head)
        .into_iter()
        .take(OPENING_RECORD_SEARCH_LIMIT)
    {
        let Some(record) = foreign_json::object(line.bytes) else {
            continue;
        };
        if as_str(record.get("type")) != Some("session_meta") {
            continue;
        }
        let Some(payload) = as_object(record.get("payload")) else {
            continue;
        };
        return TranscriptSignals {
            git_branch: text(as_object(payload.get("git")).and_then(|git| git.get("branch"))),
            thread_kind: thread_kind(as_str(payload.get("thread_source"))),
            thread_nickname: text(payload.get("agent_nickname")),
            ..TranscriptSignals::default()
        };
    }
    TranscriptSignals::default()
}

fn thread_kind(raw: Option<&str>) -> Option<SessionThreadKind> {
    match raw {
        Some("user") => Some(SessionThreadKind::User),
        Some("subagent") => Some(SessionThreadKind::Subagent),
        Some("guardian_review") => Some(SessionThreadKind::Review),
        // An unfamiliar kind is not a kind. The vocabulary is undocumented and will grow, and
        // guessing one into the nearest case would state something nobody said.
        _ => None,
    }
}

fn claude_signals(record: &Object) -> TranscriptSignals {
    if as_str(record.get("type")) != Some("assistant")
        || as_bool(record.get("isSidechain")) == Some(true)
    {
        return TranscriptSignals::default();
    }
    let Some(message) = as_object(record.get("message")) else {
        return TranscriptSignals::default();
    };
    if as_str(message.get("model")) == Some("<synthetic>") {
        return TranscriptSignals::default();
    }
    TranscriptSignals {
        model_name: text(message.get("model")),
        context_input_tokens: claude_input_tokens(as_object(message.get("usage"))),
        ..TranscriptSignals::default()
    }
}

/// Measured on Claude Code 2.1.326: the same response records carry fresh input and both
/// cache counts. The context is the three together. The request's model can be the same for windows of different sizes, so
/// the window is not read from here (ADR-0027).
fn claude_input_tokens(usage: Option<&Object>) -> Option<i64> {
    let usage = usage?;
    usage.get("input_tokens")?;
    let mut total: i64 = 0;
    for key in [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ] {
        let value = usage.get(key);
        // Older records may omit the cache counts or use null when there was no cache.
        if key != "input_tokens" && is_absent(value) {
            continue;
        }
        let Some(Value::Number(number)) = value else {
            return None;
        };
        total += whole_count(number.as_f64()?)?;
    }
    (1..=TranscriptSignals::MAXIMUM_CONTEXT_TOKENS)
        .contains(&total)
        .then_some(total)
}

/// Codex states the model on every turn and its token counts several times within one.
fn codex_signals(record: &Object) -> TranscriptSignals {
    let Some(payload) = as_object(record.get("payload")) else {
        return TranscriptSignals::default();
    };
    match (as_str(record.get("type")), as_str(payload.get("type"))) {
        (Some("turn_context"), _) => TranscriptSignals {
            model_name: text(payload.get("model")),
            reasoning_effort: text(payload.get("effort")),
            ..TranscriptSignals::default()
        },
        (Some("event_msg"), Some("token_count")) => {
            let Some(info) = as_object(payload.get("info")) else {
                return TranscriptSignals::default();
            };
            // `last_token_usage`, never `total_token_usage`. The total accumulates across
            // every turn of the session, so dividing it by the window yields not a context
            // size but a sum of all the contexts there have ever been.
            let used = as_object(info.get("last_token_usage"));
            TranscriptSignals {
                context_input_tokens: token_count(used.and_then(|used| used.get("input_tokens"))),
                context_window_tokens: token_count(info.get("model_context_window")),
                ..TranscriptSignals::default()
            }
        }
        _ => TranscriptSignals::default(),
    }
}

/// A number only if it is one a context can be described by: one token at the least, and no
/// larger than any window. Its whole part: what is written after the point is dropped.
fn token_count(value: Option<&Value>) -> Option<i64> {
    let count = as_number(value)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "the largest count is far below where a double stops being exact"
    )]
    let largest = TranscriptSignals::MAXIMUM_CONTEXT_TOKENS as f64;
    if !(count >= 1.0 && count <= largest) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "between one and the largest count, and the fraction is meant to go"
    )]
    let whole = count as i64;
    Some(whole)
}

/// A whole number from nothing to the largest count a context can have.
fn whole_count(count: f64) -> Option<i64> {
    if count.fract() != 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "the largest count is far below where a double stops being exact"
    )]
    let range = 0.0..=TranscriptSignals::MAXIMUM_CONTEXT_TOKENS as f64;
    if !range.contains(&count) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole number inside the range just checked"
    )]
    let whole = count as i64;
    Some(whole)
}

/// A short, non-empty string.
fn text(value: Option<&Value>) -> Option<String> {
    let text = as_str(value)?;
    (!text.is_empty() && crate::text::character_count(text) <= MAXIMUM_SIGNAL_TEXT_LENGTH)
        .then(|| text.to_owned())
}

// MARK: - Lines and time

struct Line<'a> {
    bytes: &'a [u8],
    /// The offset just past this line's newline, so a caller can advance to it exactly.
    end_in_increment: usize,
}

/// Complete lines only. A trailing fragment with no newline is left for the next read.
///
/// An empty line is kept rather than skipped, because it still moves the offset: dropping it
/// would leave the caller re-reading the same bytes on every tick. It parses as nothing and
/// is discarded a step later, which is the same treatment every uninteresting line gets.
fn complete_lines(increment: &[u8]) -> Vec<Line<'_>> {
    let mut end = 0;
    increment
        .split_inclusive(|byte| *byte == b'\n')
        .filter_map(|piece| {
            // Only the last piece can be without its newline.
            let bytes = piece.strip_suffix(b"\n")?;
            end += piece.len();
            Some(Line {
                bytes,
                end_in_increment: end,
            })
        })
        .collect()
}

/// The moment a record's timestamp names.
///
/// Both agents write one spelling — `2026-09-05T02:09:56.557Z` — and that one is read as it
/// says. The Swift app reads timestamps with a formatter that forgives a good deal more, and a
/// spelling it forgives is read here the same way wherever its answers, measured on macOS 27.2,
/// add up to a rule:
///
/// - space before the date is passed over, and so is space between the time and the zone;
/// - a number is as many digits as are written, so `2026-9-5T2:09:56Z` is the fifth of
///   September;
/// - a day up to 31 is taken in any month and an hour up to 24 on any day, and what runs past
///   the end of the month or of the day lands in the next one;
/// - a fraction of a second is cut to milliseconds, not rounded;
/// - the zone is `Z`, in either case, or an offset (see `offset_seconds`);
/// - whatever follows the zone is ignored.
///
/// Anything else is no timestamp, and the record is dated by the read. That formatter forgives
/// more still, measured on macOS 27.2, and none of it is read here: space inside the date or
/// after the `T`, `/` and `.` between the numbers, a zone by name (`GMT`, `UTC`), digits that
/// are not ASCII's. Nor is a moment outside what a `Moment` holds — the years 1678 to 2261
/// whole — where the Swift app still has a date, measured on macOS 27.2. A fraction of eleven
/// digits or more is cut here like any other, and comes out of that formatter as another number
/// altogether, measured on macOS 27.2.
pub(crate) fn timestamp(text: &str) -> Option<Moment> {
    let mut rest = text.trim_start();
    let year = number(&mut rest)?;
    let month = number_after('-', &mut rest)?;
    let day = number_after('-', &mut rest)?;
    let hour = number_after('T', &mut rest)?;
    let minute = number_after(':', &mut rest)?;
    let second = number_after(':', &mut rest)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || second > 59
    {
        return None;
    }

    let mut milliseconds = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let (written, after) = fraction.split_at_checked(digit_count(fraction))?;
        if written.is_empty() {
            return None;
        }
        // The first three digits are the milliseconds, and the rest is cut off.
        milliseconds = written
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(3)
            .fold(0, |sum, byte| sum * 10 + digit(byte));
        rest = after;
    }

    let offset = offset_seconds(rest.trim_start())?;
    // Plain arithmetic past the end of a month or a day is what carries into the next one.
    let seconds = crate::calendar::days_from_civil(year, month, day) * 86_400
        + hour * 3_600
        + minute * 60
        + second
        - offset;
    seconds
        .checked_mul(1_000_000_000)?
        .checked_add(milliseconds * 1_000_000)
        .map(Moment::from_unix_nanoseconds)
}

/// The offset from UTC a zone names, in seconds east of it.
///
/// An offset is a sign and then the first of these that is written and names a real offset —
/// hours to 23, minutes and seconds to 59 — tried in this order: `HH:MM:SS`, `HH:MM`,
/// `HHMMSS`, `HMMSS`, `HHMM`, `HMM`, `HH`, `H`. Whatever follows is ignored like anything
/// else after a zone, which is why `+02:60` and `+24:00` are both two hours, `+020` is twenty
/// minutes and `+12345` is an hour, 23 minutes and 45 seconds: each is what the Swift app's
/// formatter answers for that text, measured on macOS 27.2. The order is a fit to those answers
/// and not a rule the formatter states, and one answer it does not fit: `+2:30` is 23 hours
/// there and two hours here, measured on macOS 27.2.
fn offset_seconds(zone: &str) -> Option<i64> {
    let (sign, written) = match zone.as_bytes().split_first()? {
        (b'Z' | b'z', _) => return Some(0),
        (b'+', written) => (1, written),
        (b'-', written) => (-1, written),
        _ => return None,
    };
    let digits = written
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    // A spelling is tried only where every digit it reads is written.
    let one = |at: usize| written.get(at).copied().map_or(0, digit);
    let two = |at: usize| one(at) * 10 + one(at + 1);
    // A colon at `at` and two digits after it.
    let a_pair_after_a_colon = |at: usize| {
        written.get(at) == Some(&b':')
            && written
                .get(at + 1..at + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_digit))
    };
    let minutes_after_a_colon = digits == 2 && a_pair_after_a_colon(2);
    let seconds_after_a_colon = minutes_after_a_colon && a_pair_after_a_colon(5);

    let spellings = [
        seconds_after_a_colon.then(|| (two(0), two(3), two(6))),
        minutes_after_a_colon.then(|| (two(0), two(3), 0)),
        (digits >= 6).then(|| (two(0), two(2), two(4))),
        (digits >= 5).then(|| (one(0), two(1), two(3))),
        (digits >= 4).then(|| (two(0), two(2), 0)),
        (digits >= 3).then(|| (one(0), two(1), 0)),
        (digits >= 2).then(|| (two(0), 0, 0)),
        (digits >= 1).then(|| (one(0), 0, 0)),
    ];
    spellings
        .into_iter()
        .flatten()
        .find(|(hours, minutes, seconds)| *hours <= 23 && *minutes <= 59 && *seconds <= 59)
        .map(|(hours, minutes, seconds)| sign * (hours * 3_600 + minutes * 60 + seconds))
}

/// The number `text` begins with, taken off it. No digits is no number, and neither is a
/// number of more digits than any field of a timestamp has a use for.
fn number(text: &mut &str) -> Option<i64> {
    const MOST_DIGITS: usize = 9;
    let digits = digit_count(text);
    if digits == 0 || digits > MOST_DIGITS {
        return None;
    }
    let (written, rest) = text.split_at_checked(digits)?;
    *text = rest;
    Some(written.bytes().fold(0, |sum, byte| sum * 10 + digit(byte)))
}

/// The number that follows `mark`, both taken off `text`.
fn number_after(mark: char, text: &mut &str) -> Option<i64> {
    *text = text.strip_prefix(mark)?;
    number(text)
}

fn digit_count(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

fn digit(byte: u8) -> i64 {
    i64::from(byte - b'0')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-09-05T02:09:56Z, the moment most of the spellings below name.
    const REFERENCE: i64 = 1_788_574_196_000;

    fn milliseconds(count: i64) -> Moment {
        Moment::from_unix_nanoseconds(count * 1_000_000)
    }

    /// Each spelling with the moment it is read as, in milliseconds.
    fn assert_read(spellings: &[(&str, i64)]) {
        for (text, expected) in spellings {
            assert_eq!(timestamp(text), Some(milliseconds(*expected)), "{text:?}");
        }
    }

    fn assert_unread(spellings: &[&str]) {
        for text in spellings {
            assert_eq!(timestamp(text), None, "{text:?}");
        }
    }

    /// What `Fixtures/Transcript/lines.jsonl` does not say. Every other spelling is a row
    /// there, with the moment the Swift app reads it as, and both sides read that file.
    #[test]
    fn a_timestamp_begins_at_1970_and_one_cut_short_is_not_read() {
        assert_read(&[("1970-01-01T00:00:00Z", 0)]);
        assert_unread(&[
            "2026-09-05",
            "2026-09-05T02:09:56 ",
            "2026-09-05T02:09:56+",
            "2026-09-05T02:09:56+!!:00",
        ]);
    }

    /// Where this parser and the Swift app's formatter part: the formatter has a date for each
    /// of these, measured on macOS 27.2, and a `Moment` cannot hold it.
    #[test]
    fn a_moment_too_far_from_1970_to_hold_is_not_read() {
        assert_unread(&[
            "0000-01-01T00:00:00Z",
            "0001-01-01T00:00:00Z",
            "9999-12-31T23:59:59Z",
            "10000-01-01T00:00:00Z",
        ]);
        assert_read(&[
            ("1678-01-01T00:00:00Z", -9_214_560_000_000),
            ("2261-12-31T23:59:59Z", 9_214_646_399_000),
        ]);
    }

    /// Where this parser and the Swift app's formatter part for good. The formatter reads
    /// every one of these, measured on macOS 27.2, and what it makes of each is in the comment
    /// beside it; none adds up to a rule worth having here, and neither agent writes any of them.
    #[test]
    fn what_the_swift_formatter_forgives_beyond_any_rule_is_not_read() {
        assert_unread(&[
            // The year 26, and the year 2026 before the common era.
            "26-09-05T02:09:56Z",
            "-2026-09-05T02:09:56Z",
            // The reference moment, each of them.
            "２０２６-09-05T02:09:56Z",
            "2026-09-05T02:09:56GMT",
            "2026-09-05T02:09:56UTC",
            "2026 -09-05T02:09:56Z",
            "2026-09-05T 02:09:56Z",
            "2026/09/05T02:09:56Z",
            "2026-09-05T02.09.56Z",
            // Two hours east.
            "2026-09-05T02:09:56 GMT+02:00",
        ]);
    }

    /// Spellings both sides read, each as another moment. The rule here is the one every
    /// other spelling follows; what the formatter answers is in the comment beside each.
    #[test]
    fn a_spelling_the_swift_formatter_reads_otherwise_follows_the_rule_here() {
        assert_read(&[
            // 23 hours east there: the colon is passed over and the hours go on.
            ("2026-09-05T04:39:56+2:30", REFERENCE + 1_800_000),
            // A fraction of eleven digits or more is another number there: five milliseconds
            // before the whole second, a millisecond before it, and the whole second.
            ("2026-09-05T02:09:56.12345678901Z", REFERENCE + 123),
            ("2026-09-05T02:09:56.123456789012Z", REFERENCE + 123),
            (
                "2026-09-05T02:09:56.1234567890123456789012Z",
                REFERENCE + 123,
            ),
        ]);
    }

    /// No spelling may stop the read, however long its numbers are: a number too long for a
    /// date or a time is no timestamp, and a fraction or an offset is read by its first digits.
    #[test]
    fn a_number_however_long_overflows_nothing() {
        let long = "9".repeat(30);
        assert_unread(&[
            &format!("{long}-09-05T02:09:56Z"),
            &format!("2026-{long}-05T02:09:56Z"),
            &format!("2026-09-05T02:09:{long}Z"),
            "999999999-12-31T23:59:59Z",
        ]);
        assert_eq!(
            timestamp(&format!("2026-09-05T02:09:56.{long}Z")),
            Some(milliseconds(REFERENCE + 999))
        );
        assert_eq!(
            timestamp(&format!("2026-09-05T02:09:56+{long}")),
            Some(milliseconds(REFERENCE - 32_400_000)),
            "99 hours is no offset with or without minutes, and nine hours is one"
        );
    }
}
