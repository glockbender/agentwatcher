//! Reaching a background session, the one row with no window of its own, as Swift's
//! `BackgroundSessionAttach` does it.
//!
//! Claude Code runs such a session apart from every terminal, and its process tree never leads to
//! one. What there is instead is a door: `claude attach <job id>` shows the session in whatever
//! terminal it is typed into, and the session runs on when that terminal closes. The job's
//! identifier is no part of a hook: Claude Code writes it into its own record of the process,
//! beside the session's kind. That record is measured, not documented, so one without the field is
//! answered with nothing rather than with a guess.
//!
//! Nothing here opens a record or starts a terminal: the caller hands over the bytes. Which of
//! Ghostty's tabs shows the session already is Swift's alone.

use crate::foreign_json;
use crate::process::ClaudeSessionRecord;
use crate::time::Moment;

const LONGEST_JOB_ID: usize = 64;

/// The job a process runs, by Claude Code's record of it. An interactive session has a record too
/// and no `jobId` in it, which is the ordinary answer and no fault. One that is not a plain
/// identifier is refused: it is about to be typed into a shell or handed to a program.
pub fn job_id(record: &[u8]) -> Option<String> {
    let document = foreign_json::object(record)?;
    foreign_json::as_str(document.get("jobId"))
        .filter(|job| is_addressable_job_id(job))
        .map(str::to_owned)
}

/// The terminal process that shows this job, or `None` when no live one does.
///
/// `/bg` does not free the terminal it was typed in: the interactive process stays, its own record
/// names the job in `parkedJobId`, and the session is on screen right there, so a click on the row
/// belongs to that terminal and not to a fresh `claude attach`. Only an interactive record counts:
/// the job's own names it as `jobId` and is no viewer of itself. And only a live process, for the
/// file outlives its process: `is_process_alive` is given the number and the start the record
/// names, `None` when it names none, to tell a number handed out again from the original.
pub fn viewer_process_id<'a>(
    job_id: &str,
    records: impl IntoIterator<Item = &'a [u8]>,
    mut is_process_alive: impl FnMut(i32, Option<Moment>) -> bool,
) -> Option<i32> {
    records.into_iter().find_map(|bytes| {
        let document = foreign_json::object(bytes)?;
        let shows = foreign_json::as_str(document.get("kind")) == Some("interactive")
            && foreign_json::as_str(document.get("parkedJobId")) == Some(job_id);
        if !shows {
            return None;
        }
        let record = ClaudeSessionRecord::from_bytes(bytes)?;
        is_process_alive(record.process_id, record.started_at).then_some(record.process_id)
    })
}

/// Letters, digits, `_` and `-`, and nothing else: a shell reads none of those specially. Not
/// starting with `-`, because `claude` would read that as an option rather than a job.
pub fn is_addressable_job_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= LONGEST_JOB_ID
        && !id.starts_with('-')
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// The words `claude` is started with to show the job, or `None` for an identifier that may not be
/// typed.
pub fn attach_words(job_id: &str) -> Option<[&str; 2]> {
    is_addressable_job_id(job_id).then_some(["attach", job_id])
}

/// The line typed into a terminal: `claude` by name, since the person's shell knows where theirs
/// is.
pub fn command(job_id: &str) -> Option<String> {
    attach_words(job_id).map(|words| format!("claude {}", words.join(" ")))
}
