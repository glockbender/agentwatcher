//! What the transcript watcher decides about a session's file: which sessions are worth
//! reading, where a read starts and what it found, and what the file says about a wait the
//! session was remembered in.
//!
//! The transcript is the second source of truth, read beside the hooks: they report the
//! beginning of everything, and an ending only when the call succeeded, and nothing at all for
//! an interrupted turn. The timer, the file handle and the thread a read runs on are the
//! caller's; so is which file is a session's (`transcript_locator`) and what a record means
//! (`transcript_reader`).

use std::ops::Range;
use std::time::Duration;

use crate::codex_recovery::CodexQuestionRecovery;
use crate::history::{RememberedWait, RememberedWaitEvidence};
use crate::presence::{self, RowDismissal};
use crate::read_schedule::TranscriptReadSchedule;
use crate::session::{MonitoringFault, SessionPhase, SessionSnapshot};
use crate::silence;
use crate::time::Moment;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::transcript_locator;
use crate::transcript_reader::{self, MAXIMUM_INCREMENT_BYTE_COUNT, TranscriptReadError};
use crate::usage::AgentUsageLimits;
use crate::wire::AgentSource;

/// How long a session may go without a transcript before that is reported.
///
/// The file appears when the agent writes its first record, which is after the hook that
/// announced the session — so a young session with no file is normal, and reporting it at once
/// would flag every session at birth.
pub const LOCATE_GRACE: Duration = Duration::from_secs(30);

/// How long to wait between attempts to find the file once the grace has passed.
///
/// Scanning a root costs tens of milliseconds and grows with a person's history; retrying every
/// tick for a file that will never appear would pay that forever, for every session at once.
pub const LOCATE_RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// How long a hook waits before its read, so hooks arriving together cause one.
///
/// Not a wait for the file: a record is readable before its own hook fires.
pub const COALESCE_WINDOW: Duration = Duration::from_millis(500);

/// The schedule for a poll interval of `floor`: no read is put off longer than twice it.
pub const fn schedule(floor: Duration) -> TranscriptReadSchedule {
    TranscriptReadSchedule {
        floor,
        idle: floor.saturating_mul(2),
        coalesce_window: COALESCE_WINDOW,
    }
}

/// Whether a session needs recurring reads: one with an open Codex question, and one whose
/// quiet might end without a hook (`silence::may_end_without_a_hook`).
///
/// A wait has an end of its own: once the row has been silent long enough to offer its `×`,
/// reading stops. A dialog left open overnight would otherwise be a file read every few seconds
/// all night for a row the person can already clear. A working session gets no such bound,
/// because its quiet is the fault being watched for.
pub fn is_watchable(snapshot: &SessionSnapshot, now: Moment) -> bool {
    snapshot
        .pending_codex_questions()
        .is_some_and(|questions| !questions.is_empty())
        || (silence::may_end_without_a_hook(snapshot)
            && !(snapshot.phase == SessionPhase::WaitingForUser
                && presence::dismissal(snapshot, now) == RowDismissal::Now))
}

/// The sessions that need recurring reads, in their order.
pub fn watchable_sessions(sessions: &[SessionSnapshot], now: Moment) -> Vec<&SessionSnapshot> {
    sessions
        .iter()
        .filter(|snapshot| is_watchable(snapshot, now))
        .collect()
}

/// Whether `file`, given by its path's components, is a Codex transcript under the first of
/// `roots`, the default folder's. Only that folder's quota is the account's own reading.
pub fn is_default_codex_transcript<S, R>(file: &[S], source: AgentSource, roots: &[R]) -> bool
where
    S: AsRef<str>,
    R: AsRef<[S]>,
{
    source == AgentSource::Codex
        && transcript_locator::root_containing(file, source, roots) == Some(0)
}

/// Whether catching up after a restart reads the file's tail: for Claude's description, for a
/// remembered wait on a dialog, and for the default folder's Codex quota.
pub const fn needs_tail(
    source: AgentSource,
    wait_has_dialogs: bool,
    is_default_codex_transcript: bool,
) -> bool {
    matches!(source, AgentSource::Claude) || wait_has_dialogs || is_default_codex_transcript
}

/// What one read of a file found.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRead {
    /// Where the next read starts.
    pub offset: u64,
    pub facts: Vec<TranscriptFact>,
    /// What the app is no longer sure of, or `None` when the read went normally.
    pub fault: Option<MonitoringFault>,
    /// When the newest line read was written, or `None` when nothing new was read.
    pub newest_record_at: Option<Moment>,
    pub signals: TranscriptSignals,
    /// The bytes handed in that were read as complete lines; a Codex quota is read from these.
    pub parsed: Range<usize>,
}

impl TranscriptRead {
    fn resynchronized(end: u64) -> Self {
        Self {
            offset: end,
            facts: Vec::new(),
            fault: Some(MonitoringFault::TranscriptResynchronized),
            newest_record_at: None,
            signals: TranscriptSignals::default(),
            parsed: 0..0,
        }
    }
}

/// The read when the saved offset no longer means anything: the file is shorter than it, or
/// more has arrived than a live session writes between two reads. Both move to the end and
/// say so — what was in between is lost, and parsing megabytes to learn that would only spend
/// the time as well. `None` when the bytes from `offset` to `end` are to be read.
pub fn resynchronized(offset: u64, end: u64) -> Option<TranscriptRead> {
    let limit = u64::try_from(MAXIMUM_INCREMENT_BYTE_COUNT).unwrap_or(u64::MAX);
    end.checked_sub(offset)
        .is_none_or(|grown| grown > limit)
        .then(|| TranscriptRead::resynchronized(end))
}

/// Reads `bytes`, everything from `offset` to the end of the file, as a poll does.
///
/// The read moment dates only lines without a timestamp of their own, and stands for the newest
/// record only when something was read: it is later than the truth by up to one interval,
/// which is why it is the fallback and not the rule.
///
/// # Errors
///
/// When `bytes` is past the reader's limit, which `resynchronized` rules out.
pub fn ordinary(
    offset: u64,
    bytes: &[u8],
    source: AgentSource,
    observed_at: Moment,
) -> Result<TranscriptRead, TranscriptReadError> {
    let increment = transcript_reader::read(bytes, source, observed_at)?;
    let consumed = increment.consumed_byte_count;
    Ok(TranscriptRead {
        offset: offset + position(consumed),
        facts: increment.facts,
        fault: None,
        newest_record_at: (consumed > 0).then(|| increment.newest_record_at.unwrap_or(observed_at)),
        signals: increment.signals,
        parsed: 0..consumed,
    })
}

/// Where the first live read of a found file starts: at most the reader's limit before its end.
pub fn first_read_start(end: u64) -> u64 {
    end.saturating_sub(u64::try_from(MAXIMUM_INCREMENT_BYTE_COUNT).unwrap_or(u64::MAX))
}

/// The first live read: `bytes` from `start` to the end of the file, read for what happened
/// since `boundary`, when the session began to be watched.
///
/// A bounded tail recovers what the hooks announced between the session's first hook and the
/// first read, without replaying the whole history: a start inside the file can fall inside a
/// record, so everything up to the first newline is skipped, and only facts and records dated
/// after `boundary` count. A line still being written is left for the next read. The opening's
/// signals, read when the file was found, are the caller's to merge with these.
///
/// # Errors
///
/// When `bytes` is past the reader's limit, which `first_read_start` rules out.
pub fn first_read(
    start: u64,
    bytes: &[u8],
    source: AgentSource,
    boundary: Moment,
) -> Result<TranscriptRead, TranscriptReadError> {
    let skipped = if start > 0 {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(bytes.len(), |newline| newline + 1)
    } else {
        0
    };
    let lines = bytes.get(skipped..).unwrap_or_default();
    let increment = transcript_reader::read(lines, source, boundary)?;
    let consumed = increment.consumed_byte_count;
    Ok(TranscriptRead {
        offset: start + position(skipped) + position(consumed),
        facts: increment
            .facts
            .into_iter()
            .filter(|fact| fact.at() > boundary)
            .collect(),
        fault: None,
        newest_record_at: increment.newest_record_at.filter(|&at| at > boundary),
        signals: increment.signals,
        parsed: skipped..skipped + consumed,
    })
}

/// What a tail read while catching up says about the wait the session was remembered in, or
/// `None` when there is no tail or it cannot be read.
///
/// Undated records are historical evidence only: dating them at the wait or at now would turn
/// an old cancellation into a fresh answer to the remembered dialog.
pub fn tail_wait_evidence(
    tail: Option<&[u8]>,
    wait: &RememberedWait,
    source: AgentSource,
) -> Option<RememberedWaitEvidence> {
    let increment =
        transcript_reader::read(tail?, source, Moment::from_unix_nanoseconds(i64::MIN)).ok()?;
    Some(RememberedWaitEvidence::from_facts(
        &increment.facts,
        &wait.dialogs,
    ))
}

/// The evidence about a Codex wait with remembered questions: the dialogs and the
/// interruption from the tail, the open questions from reading the file back. A read back that
/// failed leaves none open.
pub fn codex_wait_evidence(
    tail: Option<RememberedWaitEvidence>,
    recovered: Option<&CodexQuestionRecovery>,
) -> RememberedWaitEvidence {
    let (dialogs, newest_interruption_at) = tail.map_or((Vec::new(), None), |evidence| {
        (evidence.dialogs, evidence.newest_interruption_at)
    });
    RememberedWaitEvidence {
        dialogs,
        newest_interruption_at,
        open_codex_questions: recovered
            .map(|recovery| recovery.open.clone())
            .unwrap_or_default(),
    }
}

/// The Codex subagents this session waits for a person on behalf of, by the labels their own
/// files are found under: a subagent's identifier is its thread's.
///
/// Refusing a subagent's permission with Escape stops the subagent and fires no hook, and only
/// the subagent's own file says so: the row went on asking for a dialog that was gone. Measured
/// on Codex 0.180.0-alpha.5. For Claude the record it keeps of its process says so (ADR-0010).
pub fn asking_subagents(snapshot: &SessionSnapshot) -> Vec<String> {
    if snapshot.source() != AgentSource::Codex {
        return Vec::new();
    }
    snapshot
        .unanswered_dialogs()
        .iter()
        .filter_map(|dialog| dialog.agent_id.clone())
        .collect()
}

/// What the end of an asking subagent's own file says: that its work is over, or `None` while
/// its turn goes on. `tail` may begin inside a record.
pub fn subagent_end(label: &str, tail: &[u8]) -> Option<TranscriptFact> {
    transcript_reader::codex_turn_ended_at(tail).map(|at| TranscriptFact::WorkEnded {
        activity_id: label.to_owned(),
        at,
    })
}

/// Whether a quota read from the default Codex folder replaces the one held: the newer
/// reading wins, and any reading beats none.
pub fn is_newer_usage(held: Option<&AgentUsageLimits>, reading: &AgentUsageLimits) -> bool {
    held.is_none_or(|held| held.observed_at < reading.observed_at)
}

fn position(index: usize) -> u64 {
    u64::try_from(index).unwrap_or(u64::MAX)
}
