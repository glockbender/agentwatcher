//! Reaching a background session, the one row with no window of its own.
//!
//! Claude Code runs such a session apart from every terminal, and its process tree never leads to
//! one. What there is instead is a door: `claude attach <job id>` shows the session in whatever
//! terminal it is typed into, and the session runs on when that terminal closes. The job's
//! identifier is no part of a hook: Claude Code writes it into its own record of the process,
//! beside the session's kind. That record is measured, not documented, so one without the field is
//! answered with nothing rather than with a guess.
//!
//! Nothing here opens a record or starts a terminal: the caller hands over the bytes. Which of
//! Ghostty's tabs shows the session already is the Mac app's question (`BackgroundSessionAttach`).

use crate::agent_install::shell_quoted;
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

/// What a terminal takes in one line before a shell reads it, `MAX_CANON` of macOS, in bytes.
pub const LONGEST_LINE: usize = 1024;

/// The line typed into a terminal of macOS, or `None` for what may not be typed. `claude` by name:
/// the person's shell knows where theirs is, while the agent's executable would only say which
/// build the session runs.
///
/// `folder` is the Claude folder the job is recorded in, `None` for the default one: a job of
/// another folder is known only to a Claude Code told of it — `claude agents` under one
/// `CLAUDE_CONFIG_DIR` lists none of another's sessions, measured on Claude Code 2.1.354. It is
/// named through `env`, because every shell runs it alike; `env` looks for a program, so a
/// `claude` that is only an alias of the shell is not found. A folder with a quote, a backslash, a
/// `!`, a control character or an invisible one is refused: the line passes through a script and a shell, and each
/// reads those in its own way (`tcsh` expands a `!` even between single quotes). So is one too
/// long for a terminal's line.
pub fn command(job_id: &str, folder: Option<&str>) -> Option<String> {
    let attach = format!("claude {}", attach_words(job_id)?.join(" "));
    let Some(folder) = folder else {
        return Some(attach);
    };
    let refused = |character: char| {
        matches!(character, '\'' | '"' | '\\' | '!' | '\u{2028}' | '\u{2029}')
            || character.is_control()
            || is_format(character)
    };
    if !folder.starts_with('/') || folder.chars().any(refused) {
        return None;
    }
    let line = format!("env CLAUDE_CONFIG_DIR={} {attach}", shell_quoted(folder));
    (line.len() < LONGEST_LINE).then_some(line)
}

/// A character that changes how others are drawn and shows nothing itself (Unicode's `Cf`), of a
/// joined emoji or a line that runs right to left. A terminal shows a line with one in another
/// order or width than it is read. The ranges are Unicode 17's.
const fn is_format(character: char) -> bool {
    matches!(character,
        '\u{AD}' | '\u{600}'..='\u{605}' | '\u{61C}' | '\u{6DD}' | '\u{70F}'
        | '\u{890}'..='\u{891}' | '\u{8E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}'
        | '\u{13430}'..='\u{1343F}' | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// The job a click attaches to, by the record found for the session's process, or why there is
/// none, in the event log's words.
///
/// # Errors
///
/// With no process, no record of it, or a record that names no job.
pub fn job_to_attach(process_id: Option<i32>, record: Option<&[u8]>) -> Result<String, String> {
    let process_id = process_id.ok_or("no agent process to look the job up by")?;
    let record =
        record.ok_or_else(|| format!("Claude Code keeps no record of process {process_id}"))?;
    job_id(record).ok_or_else(|| {
        format!("Claude Code's record of process {process_id} names no job to attach to")
    })
}
