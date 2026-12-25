//! The address a desktop client answers with one of its own sessions: its window comes forward
//! showing that session, where raising the application shows whichever one was open.
//!
//! Neither address is documented. Both are ones the applications use themselves, read in their
//! `app.asar` and measured by opening them on Claude.app 2.26454.0 and ChatGPT.app 26.1002.52244
//! (`docs/session-focus.md`, «Десктопные клиенты»). A link that stops working one day costs the
//! click no more than raising the application would.
//!
//! An identifier goes into an address only in the shape the application itself checks for: any
//! other value would be refused there too, but after the window came forward, so the click would
//! look like it had worked. Which application is which is the caller's.

use crate::capture::label_for_raw_identifier;
use crate::process::ClaudeSessionRecord;
use crate::session::SessionSnapshot;
use crate::session_reach::{TabFocusAttempt, TabRoute};
use crate::transcript_locator::session_identifier;
use crate::wire::AgentSource;

const CLAUDE_DESKTOP_PREFIX: &str = "local_";
const CLAUDE_DESKTOP_ID_LENGTH: std::ops::RangeInclusive<usize> = 1..=64;

/// `claude://code/continue?session=<local_…>`, for the session's identifier inside Claude.app —
/// the record's `hostSessionId`, not the session's own identifier — or `None` for any identifier
/// Claude.app would refuse.
pub fn claude(desktop_session_id: &str) -> Option<String> {
    is_claude_desktop_session_id(desktop_session_id)
        .then(|| format!("claude://code/continue?session={desktop_session_id}"))
}

/// `codex://threads/<thread>`, for the thread a transcript is named after — given the file's
/// name without its extension — when that is the row's own session.
///
/// The thread's identifier reaches the app only redacted (ADR-0001), but the transcript is named
/// after it, and the file was found by that name in the first place. The label is checked again:
/// a file found for some other row must not send the click to some other thread.
pub fn codex(transcript_stem: &str, session_label: &str) -> Option<String> {
    let thread = session_identifier(transcript_stem, AgentSource::Codex)?;
    (label_for_raw_identifier(thread) == session_label).then(|| format!("codex://threads/{thread}"))
}

/// The same link for the process Claude Code's record speaks of, and only when that record is
/// one Claude.app wrote for the row's own session: the record is of a live process, but a
/// number handed out again may by now be another of Claude.app's sessions.
pub fn claude_for_record(record: &ClaudeSessionRecord, session_label: &str) -> Option<String> {
    if !record.is_desktop_session || record.session_label().as_deref() != Some(session_label) {
        return None;
    }
    claude(record.desktop_session_id.as_deref()?)
}

/// The way to a session in Claude's desktop client, from Claude Code's record of the session's
/// process, read now: the record is there only while the process lives, and a link to a session
/// that is archived or gone would open the client's start page instead.
///
/// A session of another agent, or `claude` typed into the client's own terminal pane, runs under
/// the client and is no chat of its: the ordinary answer, and no fault.
pub fn claude_route(session: &SessionSnapshot, record: Option<&ClaudeSessionRecord>) -> TabRoute {
    let Some(process_id) = session
        .agent_process_id
        .filter(|_| session.source() == AgentSource::Claude)
    else {
        return TabRoute::NoTab(TabFocusAttempt::Unaddressable);
    };
    let missing = |why: String| TabRoute::NoTab(TabFocusAttempt::Missing(why));
    match record {
        None => missing(format!(
            "Claude Code keeps no record of process {process_id}"
        )),
        Some(record) if !record.is_desktop_session => {
            TabRoute::NoTab(TabFocusAttempt::Unaddressable)
        }
        Some(record) => claude_for_record(record, session.transcript_label()).map_or_else(
            || {
                missing(format!(
                    "Claude Code's record of process {process_id} names no session of this row's"
                ))
            },
            TabRoute::DesktopClient,
        ),
    }
}

/// The way to a thread in ChatGPT.app, from the name of the transcript found for it, without its
/// extension: `None` before it is found, in the first moments of a thread.
pub fn codex_route(session: &SessionSnapshot, transcript_stem: Option<&str>) -> TabRoute {
    if session.source() != AgentSource::Codex {
        return TabRoute::NoTab(TabFocusAttempt::Unaddressable);
    }
    let missing = |why: &str| TabRoute::NoTab(TabFocusAttempt::Missing(why.to_owned()));
    let Some(stem) = transcript_stem else {
        return missing("the thread's transcript has not been found yet");
    };
    codex(stem, session.transcript_label()).map_or_else(
        || missing("the transcript found for this row is named after another thread"),
        TabRoute::DesktopClient,
    )
}

/// `^local_[A-Za-z0-9-]{1,64}$`, the pattern Claude.app checks the parameter against.
fn is_claude_desktop_session_id(value: &str) -> bool {
    value
        .strip_prefix(CLAUDE_DESKTOP_PREFIX)
        .is_some_and(|rest| {
            CLAUDE_DESKTOP_ID_LENGTH.contains(&rest.len())
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}
