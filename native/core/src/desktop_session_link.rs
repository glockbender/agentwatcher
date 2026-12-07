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
//! look like it had worked. The link from Claude Code's record of a process waits for that
//! record's reader; which application is which is the caller's.

use crate::capture::label_for_raw_identifier;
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
