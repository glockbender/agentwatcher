//! Which of a Codex session's remembered questions are still open after a restart, read from the
//! end of its transcript backwards.
//!
//! The newest question or reply for a remembered question decides it; an interruption or a text
//! the person typed closes all the older ones. Only the questions not yet decided are carried
//! from one block to the next: older conversation content is never kept. Opening the file and
//! reading its bytes are the caller's, through the function it hands in.

use std::collections::BTreeSet;
use std::fmt;

use crate::time::Moment;
use crate::transcript::TranscriptFact;
use crate::transcript_reader::{self, MAXIMUM_INCREMENT_BYTE_COUNT, TranscriptReadError};
use crate::wire::AgentSource;

/// The block read from the end of a transcript at a time: the tail the lookup reads a
/// session's description from, so one read serves both.
pub const BLOCK_BYTE_COUNT: usize = 256 * 1_024;

/// What the read back from the end found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexQuestionRecovery {
    /// The remembered questions asked and neither answered nor closed since.
    pub open: BTreeSet<String>,
    /// Where the first live read starts: just after the last complete line, so a line still
    /// being written is read whole once it ends.
    pub offset: u64,
}

/// Why the transcript could not be read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryError<E> {
    /// The caller's read failed.
    Read(E),
    /// The caller's read gave fewer bytes than asked for: the file is not what it was.
    ShortRead { expected: usize, actual: usize },
    /// The transcript reader refused a block. It cannot happen as `read` cuts its blocks —
    /// what it parses is never past the reader's limit — and stands where Swift's reader would
    /// throw, so a change to either limit shows here rather than as a panic.
    Increment(TranscriptReadError),
}

impl<E: fmt::Display> fmt::Display for RecoveryError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => write!(formatter, "the transcript could not be read: {error}"),
            Self::ShortRead { expected, actual } => write!(
                formatter,
                "{actual} bytes were read where {expected} were asked for"
            ),
            Self::Increment(error) => write!(formatter, "{error}"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for RecoveryError<E> {}

/// Reads the transcript backwards from `end`, the length of the file when the read starts,
/// until every one of `questions` is decided or the beginning is reached. `bytes(start, count)`
/// gives the `count` bytes at `start`.
///
/// # Errors
///
/// When a read fails or gives fewer bytes than asked for.
pub fn read<E>(
    end: u64,
    questions: &BTreeSet<String>,
    mut bytes: impl FnMut(u64, usize) -> Result<Vec<u8>, E>,
) -> Result<CodexQuestionRecovery, RecoveryError<E>> {
    let mut before = |cursor: u64, limit: usize| -> Result<(u64, Vec<u8>), RecoveryError<E>> {
        let count = usize::try_from(cursor).map_or(limit, |cursor| cursor.min(limit));
        let start = cursor.saturating_sub(u64::try_from(count).unwrap_or(u64::MAX));
        let data = bytes(start, count).map_err(RecoveryError::Read)?;
        if data.len() != count {
            return Err(RecoveryError::ShortRead {
                expected: count,
                actual: data.len(),
            });
        }
        Ok((start, data))
    };

    // Leave a trailing fragment for the first live read, even when the file grows meanwhile.
    let mut offset = end;
    while offset > 0 {
        let (start, data) = before(offset, BLOCK_BYTE_COUNT)?;
        if let Some(newline) = data.iter().rposition(|&byte| byte == b'\n') {
            offset = start + position(newline + 1);
            break;
        }
        offset = start;
    }

    let mut cursor = offset;
    let mut limit = BLOCK_BYTE_COUNT;
    let mut unresolved = questions.clone();
    let mut open = BTreeSet::new();
    while cursor > 0 && !unresolved.is_empty() {
        let (start, data) = before(cursor, limit)?;
        let begin = if start == 0 && data.len() <= MAXIMUM_INCREMENT_BYTE_COUNT {
            0
        } else if let Some(newline) = first_newline_before_the_last_byte(&data) {
            newline + 1
        } else {
            // Grow only for a single long record. One past the live reader's limit might hold
            // a reply, so an older question cannot be taken as open.
            if limit > MAXIMUM_INCREMENT_BYTE_COUNT {
                break;
            }
            limit = (limit * 2).min(MAXIMUM_INCREMENT_BYTE_COUNT + 1);
            continue;
        };
        let lines = data.get(begin..).unwrap_or_default();
        let increment = transcript_reader::read(
            lines,
            AgentSource::Codex,
            Moment::from_unix_nanoseconds(i64::MIN),
        )
        .map_err(RecoveryError::Increment)?;
        for fact in increment.facts.iter().rev() {
            match fact {
                TranscriptFact::CodexQuestionAsked { activity_id, .. } => {
                    if unresolved.remove(activity_id) {
                        open.insert(activity_id.clone());
                    }
                }
                TranscriptFact::CodexQuestionAnswered { activity_id, .. } => {
                    unresolved.remove(activity_id);
                }
                TranscriptFact::TurnInterrupted { .. }
                | TranscriptFact::CodexTextSubmitted { .. } => unresolved.clear(),
                _ => {}
            }
        }
        cursor = start + position(begin);
        limit = BLOCK_BYTE_COUNT;
    }
    Ok(CodexQuestionRecovery { open, offset })
}

fn first_newline_before_the_last_byte(data: &[u8]) -> Option<usize> {
    let (_, head) = data.split_last()?;
    head.iter().position(|&byte| byte == b'\n')
}

fn position(index: usize) -> u64 {
    u64::try_from(index).unwrap_or(u64::MAX)
}
