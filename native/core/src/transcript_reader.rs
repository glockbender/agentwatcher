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
use crate::session::{ActivityKind, SessionThreadKind};
use crate::time::Moment;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::wire::{AgentSource, whole_number};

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
                signals = signals.merging(&claude_signals(&record));
            }
            AgentSource::Codex => {
                facts.extend(codex_facts(&record, at));
                signals = signals.merging(&codex_signals(&record));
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
        && let Some(raw) = task_notification_tool_use_id(text)
    {
        return vec![TranscriptFact::WorkEnded {
            activity_id: label_for_raw_identifier(raw),
            at,
        }];
    }
    let Some(parts) = as_objects(message.get("content")) else {
        return Vec::new();
    };
    // Older records without this reference are indistinguishable from a literal user
    // quotation. Losing an ambiguous cancellation is safer than inventing one.
    if is_user
        && as_str(record.get("interruptedMessageId")).is_some_and(|id| !id.is_empty())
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
    facts
}

fn task_notification_tool_use_id(text: &str) -> Option<&str> {
    if !text.starts_with("<task-notification>") || !text.contains("</task-notification>") {
        return None;
    }
    let status = element("status", text)?;
    if !matches!(status, "completed" | "failed" | "killed") {
        return None;
    }
    element("tool-use-id", text)
}

/// One element's text, by searching for its two tags: the surrounding document is a
/// notification the agent wrote, not markup this reader has any business parsing.
fn element<'a>(name: &str, text: &'a str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let after_open = &text[text.find(&open)? + open.len()..];
    let value = &after_open[..after_open.find(&close)?];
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

/// The same response records carry fresh input and both cache counts, and the context is the
/// three together. The request's model can be the same for windows of different sizes, so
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
        total += whole_count(number.as_f64()?, 0)?;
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

/// A number only if it is one a context can be described by: above nothing, and no larger
/// than any window. What is left of it after the whole part is dropped.
fn token_count(value: Option<&Value>) -> Option<i64> {
    let count = as_number(value)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "the largest count is far below where a double stops being exact"
    )]
    let largest = TranscriptSignals::MAXIMUM_CONTEXT_TOKENS as f64;
    if !(count > 0.0 && count <= largest) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "between nothing and the largest count, and the fraction is meant to go"
    )]
    let whole = count as i64;
    Some(whole)
}

/// A whole number from `least` to the largest count a context can have.
fn whole_count(count: f64, least: i64) -> Option<i64> {
    if count.fract() != 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "both ends are far below where a double stops being exact"
    )]
    let range = least as f64..=TranscriptSignals::MAXIMUM_CONTEXT_TOKENS as f64;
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
    (!text.is_empty() && text.chars().count() <= MAXIMUM_SIGNAL_TEXT_LENGTH)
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
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, byte) in increment.iter().enumerate() {
        if *byte == b'\n' {
            lines.push(Line {
                bytes: &increment[start..index],
                end_in_increment: index + 1,
            });
            start = index + 1;
        }
    }
    lines
}

/// The moment a record's timestamp names.
///
/// Both agents write one spelling — `2026-09-05T02:09:56.557Z` — and that one is read as it
/// says. The Swift app reads timestamps with a formatter that forgives a good deal more, and a
/// spelling it forgives is read here the same way wherever its answers add up to a rule:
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
/// more still, and none of it is read here: space inside the date or after the `T`, `/` and
/// `.` between the numbers, a zone by name (`GMT`, `UTC`), digits that are not ASCII's. Nor is
/// a moment outside what a `Moment` holds — the years 1678 to 2261 whole — where the Swift app
/// still has a date. A fraction of more than nine digits is cut here like any other, and comes
/// out of that formatter as another number altogether.
fn timestamp(text: &str) -> Option<Moment> {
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
        let digits = digit_count(fraction);
        if digits == 0 {
            return None;
        }
        // The first three digits are the milliseconds, and the rest is cut off.
        milliseconds = (0..3).fold(0, |sum, at| {
            let next = if at < digits {
                digit(fraction.as_bytes()[at])
            } else {
                0
            };
            sum * 10 + next
        });
        rest = &fraction[digits..];
    }

    let offset = offset_seconds(rest.trim_start())?;
    // Plain arithmetic past the end of a month or a day is what carries into the next one.
    let seconds =
        days_from_1970(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second - offset;
    seconds
        .checked_mul(1_000_000_000)?
        .checked_add(milliseconds * 1_000_000)
        .map(Moment::from_unix_nanoseconds)
}

/// The offset from UTC a zone names, in seconds east of it.
///
/// An offset is a sign and then the first of these that is written and names a real offset —
/// hours to 23, minutes and seconds to 59 — tried in this order: `HH:MM:SS`, `HH:MM`,
/// `HHMMSS`, `HHMM`, `HMM`, `HH`, `H`. Whatever follows is ignored like anything else after a
/// zone, which is why `+02:60` and `+24:00` are both two hours and `+020` is twenty minutes:
/// each is what the Swift app's formatter answers for that text. The order is a fit to those
/// answers and not a rule the formatter states, and one answer it does not fit: `+2:30` is 23
/// hours there and two hours here.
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
    let one = |at: usize| digit(written[at]);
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
    let (written, rest) = text.split_at(digits);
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

/// Days from the first of January 1970 to a date of the Gregorian calendar.
const fn days_from_1970(year: i64, month: i64, day: i64) -> i64 {
    // Counted in years that begin in March, so the day a leap year adds comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-09-05T02:09:56Z, the moment most of the spellings below name.
    const REFERENCE: i64 = 1_788_574_196_000;

    fn milliseconds(count: i64) -> Moment {
        Moment::from_unix_nanoseconds(count * 1_000_000)
    }

    /// Every spelling below is paired with what the Swift app's formatter answered for it on a
    /// Mac, in milliseconds, so the numbers are that formatter's and not this parser's.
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

    #[test]
    fn a_timestamp_is_read_in_the_spelling_the_agents_write() {
        assert_read(&[
            ("1970-01-01T00:00:00Z", 0),
            ("2026-09-05T02:09:56Z", REFERENCE),
            ("2026-09-05T02:09:56.557Z", REFERENCE + 557),
            ("2024-02-29T02:09:56Z", 1_709_172_596_000),
            ("1969-12-31T23:59:59Z", -1_000),
        ]);
    }

    #[test]
    fn a_fraction_of_a_second_is_cut_to_milliseconds() {
        assert_read(&[
            ("2026-09-05T02:09:56.5Z", REFERENCE + 500),
            ("2026-09-05T02:09:56.12Z", REFERENCE + 120),
            ("2026-09-05T02:09:56.123456Z", REFERENCE + 123),
            ("2026-09-05T02:09:56.9999Z", REFERENCE + 999),
            ("2026-09-05T04:09:56.5+02:00", REFERENCE + 500),
            ("2026-09-05T04:09:56.5+0200", REFERENCE + 500),
            ("2026-09-05T04:09:56.5+02", REFERENCE + 500),
            ("2026-09-05T02:09:56.5 Z", REFERENCE + 500),
            ("2026-09-05T02:09:56.5z", REFERENCE + 500),
            ("2026-09-05T02:09:56.5Zabc", REFERENCE + 500),
        ]);
        assert_unread(&[
            "2026-09-05T02:09:56.Z",
            "2026-09-05T02:09:56,5Z",
            "2026-09-05T02:09:56.5",
        ]);
    }

    #[test]
    fn a_date_past_the_end_of_its_month_lands_in_the_next() {
        assert_read(&[
            ("2026-02-29T02:09:56Z", 1_772_330_996_000),
            ("2026-02-30T02:09:56Z", 1_772_417_396_000),
            ("2026-02-31T02:09:56Z", 1_772_503_796_000),
            ("2026-09-31T02:09:56Z", 1_790_820_596_000),
            ("2026-9-5T02:09:56Z", REFERENCE),
        ]);
        assert_unread(&[
            "2026-00-05T02:09:56Z",
            "2026-13-05T02:09:56Z",
            "2026-09-00T02:09:56Z",
            "2026-09-32T02:09:56Z",
            "2026-02-32T02:09:56Z",
            "20260905T020956Z",
            "2026-09-05",
        ]);
    }

    #[test]
    fn an_hour_past_the_end_of_its_day_lands_in_the_next() {
        assert_read(&[
            ("2026-09-05T24:00:00Z", 1_788_652_800_000),
            ("2026-09-05T24:00:01Z", 1_788_652_801_000),
            ("2026-09-05T24:09:56Z", 1_788_653_396_000),
            ("2026-09-05T2:09:56Z", REFERENCE),
            ("2026-09-05T02:9:56Z", REFERENCE),
        ]);
        assert_unread(&[
            "2026-09-05T25:00:00Z",
            "2026-09-05T02:60:00Z",
            "2026-09-05T02:09:60Z",
            "2026-09-05T02:09:61Z",
            "2026-09-05T02:09Z",
            "2026-09-05 02:09:56Z",
            "2026-09-05t02:09:56z",
        ]);
    }

    #[test]
    fn an_offset_is_the_longest_real_one_that_is_written() {
        assert_read(&[
            ("2026-09-05T04:09:56+02:00", REFERENCE),
            ("2026-09-05T04:09:56+0200", REFERENCE),
            ("2026-09-05T04:09:56+02", REFERENCE),
            ("2026-09-04T21:39:56-04:30", REFERENCE),
            ("2026-09-05T02:09:56-00:00", REFERENCE),
            ("2026-09-05T02:09:56+23:59", REFERENCE - 86_340_000),
            // Hours past 23 and minutes past 59 are not an offset, and what is left is.
            ("2026-09-05T02:09:56+24:00", REFERENCE - 7_200_000),
            ("2026-09-05T02:09:56+02:60", REFERENCE - 7_200_000),
            ("2026-09-05T02:09:56+02:5", REFERENCE - 7_200_000),
            ("2026-09-05T02:09:56+02:", REFERENCE - 7_200_000),
            ("2026-09-05T02:09:56+2", REFERENCE - 7_200_000),
            ("2026-09-05T02:09:56+020", REFERENCE - 1_200_000),
            ("2026-09-05T02:09:56+2400", REFERENCE - 9_600_000),
            ("2026-09-05T02:09:56+0260", REFERENCE - 1_560_000),
            // An offset may go down to seconds.
            ("2026-09-05T04:10:26+02:00:30", REFERENCE),
            ("2026-09-05T04:10:26+020030", REFERENCE),
            ("2026-09-05T04:09:56 +02:00", REFERENCE),
            ("2026-09-05T04:09:56.5 +02:00", REFERENCE + 500),
        ]);
        assert_unread(&[
            "2026-09-05T02:09:56",
            "2026-09-05T02:09:56 ",
            "2026-09-05T02:09:56.5 00Z",
            "2026-09-05T02:09:56+",
            "2026-09-05T02:09:56+!!:00",
            "Z",
            "",
        ]);
    }

    /// Seconds past 59 in an offset are not seconds, and the offset is read without them. No
    /// answer of the Swift app's formatter stands behind these: it was not asked.
    #[test]
    fn an_offset_with_seconds_that_are_none_is_read_without_them() {
        assert_read(&[
            ("2026-09-05T04:09:56+02:00:60", REFERENCE),
            ("2026-09-05T04:09:56+020060", REFERENCE),
            // Five digits are four, and a colon after them begins nothing.
            ("2026-09-05T02:09:56+12345:30", REFERENCE - 45_240_000),
        ]);
    }

    #[test]
    fn space_before_a_timestamp_and_anything_after_it_are_passed_over() {
        assert_read(&[
            (" 2026-09-05T02:09:56Z", REFERENCE),
            ("\t2026-09-05T02:09:56Z", REFERENCE),
            ("\n2026-09-05T02:09:56Z", REFERENCE),
            ("\r2026-09-05T02:09:56Z", REFERENCE),
            ("  2026-09-05T02:09:56Z", REFERENCE),
            ("\u{a0}2026-09-05T02:09:56Z", REFERENCE),
            ("2026-09-05T02:09:56 Z", REFERENCE),
            ("2026-09-05T02:09:56  Z", REFERENCE),
            ("2026-09-05T02:09:56\tZ", REFERENCE),
            ("2026-09-05T02:09:56z", REFERENCE),
            ("2026-09-05T02:09:56Z ", REFERENCE),
            ("2026-09-05T02:09:56Zabc", REFERENCE),
            ("2026-09-05T02:09:56Z+02:00", REFERENCE),
            ("2026-09-05T04:09:56+02:00abc", REFERENCE),
            ("2026-09-05T04:09:56+02abc", REFERENCE),
        ]);
    }

    /// Where this parser and the Swift app's formatter part: the formatter has a date for each
    /// of these, and a `Moment` cannot hold it.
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

    /// A number is as many digits as are written, with zeroes before it or without.
    #[test]
    fn a_number_is_read_whatever_its_width() {
        assert_read(&[
            ("2026-009-005T002:009:056Z", REFERENCE),
            ("02026-09-05T02:09:56Z", REFERENCE),
            ("2026-09-05T02:09:5Z", REFERENCE - 51_000),
        ]);
        assert_unread(&[
            "2026-09-05t02:09:56Z",
            "2026-09-05t02:09:56.5Z",
            "+2026-09-05T02:09:56Z",
        ]);
    }

    /// Where this parser and the Swift app's formatter part for good. The formatter reads
    /// every one of these, and what it makes of each is in the comment beside it; none adds up
    /// to a rule worth having here, and neither agent writes any of them.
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
        assert_read(&[
            // 23 hours east there: the colon is passed over and the hours go on.
            ("2026-09-05T04:39:56+2:30", REFERENCE + 1_800_000),
            // A millisecond before the whole second there, and the whole second.
            ("2026-09-05T02:09:56.123456789012Z", REFERENCE + 123),
            (
                "2026-09-05T02:09:56.1234567890123456789012Z",
                REFERENCE + 123,
            ),
        ]);
    }

    /// No spelling may stop the read, however long its numbers are.
    #[test]
    fn a_number_of_any_length_is_refused_and_not_overflowed() {
        let long = "9".repeat(30);
        assert_unread(&[
            &format!("{long}-09-05T02:09:56Z"),
            &format!("2026-{long}-05T02:09:56Z"),
            &format!("2026-09-05T02:09:{long}Z"),
            "999999999-12-31T23:59:59Z",
            "９９９９-09-05T02:09:56Z",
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
