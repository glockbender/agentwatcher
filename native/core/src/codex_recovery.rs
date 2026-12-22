//! Which of a Codex session's remembered questions are still open after a restart, read from the
//! end of its transcript backwards.
//!
//! The newest question or reply for a remembered question decides it; an interruption or a text
//! the person typed closes all the older ones. Only the questions not yet decided are carried
//! from one block to the next: older conversation content is never kept. Opening the file and
//! reading its bytes are the caller's, through the function it hands in.

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;

use serde::{Deserialize, Serialize};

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

/// A read back from the end, one block at a time: it says which bytes it needs next and takes
/// them, so a caller that cannot hand in a function — the app across the bridge — can drive it.
/// The state is plain data the caller may keep between calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    /// Whether the end of the last complete line, where the live read starts, is still sought.
    seeking_offset: bool,
    offset: u64,
    cursor: u64,
    limit: usize,
    unresolved: BTreeSet<String>,
    open: BTreeSet<String>,
}

/// What a recovery needs next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The `count` bytes at `start`.
    Read { start: u64, count: usize },
    /// Nothing more: what the read back found.
    Done(CodexQuestionRecovery),
}

impl Recovery {
    /// A read back from `end`, the length of the file when the read starts, deciding
    /// `questions`.
    pub fn new(end: u64, questions: BTreeSet<String>) -> Self {
        Self {
            seeking_offset: end > 0,
            offset: end,
            cursor: 0,
            limit: BLOCK_BYTE_COUNT,
            unresolved: questions,
            open: BTreeSet::new(),
        }
    }

    /// What it needs next.
    pub fn next(&self) -> Step {
        if self.seeking_offset {
            return span(self.offset, BLOCK_BYTE_COUNT);
        }
        if self.cursor > 0 && !self.unresolved.is_empty() {
            return span(self.cursor, self.limit);
        }
        Step::Done(CodexQuestionRecovery {
            open: self.open.clone(),
            offset: self.offset,
        })
    }

    /// Takes the bytes `next` asked for.
    ///
    /// # Errors
    ///
    /// When `data` is not as long as asked for, or the reader refuses a block.
    pub fn take(&mut self, data: &[u8]) -> Result<(), RecoveryError<Infallible>> {
        let Step::Read { start, count } = self.next() else {
            return Ok(());
        };
        if data.len() != count {
            return Err(RecoveryError::ShortRead {
                expected: count,
                actual: data.len(),
            });
        }
        if self.seeking_offset {
            // Leave a trailing fragment for the first live read, even when the file grows
            // meanwhile.
            if let Some(newline) = data.iter().rposition(|&byte| byte == b'\n') {
                self.offset = start + position(newline + 1);
                self.seeking_offset = false;
            } else {
                self.offset = start;
                self.seeking_offset = start > 0;
            }
            self.cursor = self.offset;
            return Ok(());
        }
        let begin = if start == 0 && data.len() <= MAXIMUM_INCREMENT_BYTE_COUNT {
            0
        } else if let Some(newline) = first_newline_before_the_last_byte(data) {
            newline + 1
        } else {
            // Grow only for a single long record. One past the live reader's limit might hold
            // a reply, so an older question cannot be taken as open.
            if self.limit > MAXIMUM_INCREMENT_BYTE_COUNT {
                self.unresolved.clear();
            } else {
                // `max(1)`: a state handed back with no block at all still grows.
                self.limit = (self.limit.max(1) * 2).min(MAXIMUM_INCREMENT_BYTE_COUNT + 1);
            }
            return Ok(());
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
                    if self.unresolved.remove(activity_id) {
                        self.open.insert(activity_id.clone());
                    }
                }
                TranscriptFact::CodexQuestionAnswered { activity_id, .. } => {
                    self.unresolved.remove(activity_id);
                }
                TranscriptFact::TurnInterrupted { .. }
                | TranscriptFact::TurnFailed { .. }
                | TranscriptFact::CodexTextSubmitted { .. } => self.unresolved.clear(),
                _ => {}
            }
        }
        self.cursor = start + position(begin);
        self.limit = BLOCK_BYTE_COUNT;
        Ok(())
    }
}

/// The `limit` bytes before `cursor`, or fewer at the beginning of the file.
fn span(cursor: u64, limit: usize) -> Step {
    let count = usize::try_from(cursor).map_or(limit, |cursor| cursor.min(limit));
    Step::Read {
        start: cursor.saturating_sub(position(count)),
        count,
    }
}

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
    let mut recovery = Recovery::new(end, questions.clone());
    loop {
        match recovery.next() {
            Step::Done(found) => return Ok(found),
            Step::Read { start, count } => {
                let data = bytes(start, count).map_err(RecoveryError::Read)?;
                recovery.take(&data).map_err(|error| match error {
                    RecoveryError::Read(never) => match never {},
                    RecoveryError::ShortRead { expected, actual } => {
                        RecoveryError::ShortRead { expected, actual }
                    }
                    RecoveryError::Increment(error) => RecoveryError::Increment(error),
                })?;
            }
        }
    }
}

fn first_newline_before_the_last_byte(data: &[u8]) -> Option<usize> {
    let (_, head) = data.split_last()?;
    head.iter().position(|&byte| byte == b'\n')
}

fn position(index: usize) -> u64 {
    u64::try_from(index).unwrap_or(u64::MAX)
}
