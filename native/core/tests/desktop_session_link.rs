//! The address a desktop client answers with one of its sessions, and what may go into it. The
//! cases named after `DesktopSessionLinkTests` are those cases; the three about Claude Code's
//! record of a process wait for that record's reader. Measured on Claude.app 2.26454.0 and
//! ChatGPT.app 26.1002.52244 — `docs/session-focus.md`, «Десктопные клиенты».

use agent_watch_core::desktop_session_link::{claude, codex};
use agent_watch_core::label_for_raw_identifier;

#[test]
fn claude_app_is_asked_to_continue_the_session() {
    let link = claude("local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8");

    assert_eq!(
        link.as_deref(),
        Some("claude://code/continue?session=local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8")
    );
}

/// Claude.app refuses anything but `^local_[A-Za-z0-9-]{1,64}$` — after coming forward, so a
/// link built from another shape would look like a click that worked. A value that could add a
/// parameter of its own is the case that matters most.
#[test]
fn only_the_shape_claude_app_accepts_goes_into_its_link() {
    let too_long = format!("local_{}", "a".repeat(65));
    for refused in [
        "",
        "local_",
        "3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8",
        "cse_0123",
        "local_abc&session=last",
        "local_abc/def",
        "local_ab c",
        "local_\u{0430}bc",
        too_long.as_str(),
    ] {
        assert_eq!(claude(refused), None, "{refused}");
    }
    assert!(claude(&format!("local_{}", "a".repeat(64))).is_some());
}

/// The thread is the one the transcript is named after, and only when that is the row's own
/// session: the label is the identifier redacted twice, as the row knows it.
#[test]
fn chat_gpt_is_asked_for_the_thread_the_transcript_is_named_after() {
    let thread = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b";
    let stem = format!("rollout-2026-10-07T20-59-15-{thread}");

    let link = codex(&stem, &label_for_raw_identifier(thread));

    assert_eq!(link, Some(format!("codex://threads/{thread}")));
}

#[test]
fn a_transcript_of_another_session_sends_the_click_nowhere() {
    let transcript = "rollout-2026-10-07T20-59-15-019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b";
    let someone_else = label_for_raw_identifier("01a11136-a671-7840-bade-ed65b91cb0a9");

    assert_eq!(codex(transcript, &someone_else), None);
    assert_eq!(codex("notes", &someone_else), None);
}

/// Each character Claude.app's pattern takes is taken, and the bounds hold at both ends: one
/// character after the prefix and sixty-four.
#[test]
fn every_character_claude_app_takes_goes_into_its_link() {
    assert!(claude("local_AZaz09-").is_some());
    assert!(claude("local_-").is_some());
    assert!(claude("local_a").is_some());
    assert_eq!(claude("local_a_b"), None);
    assert_eq!(claude("LOCAL_abc"), None);
    assert_eq!(claude("xlocal_abc"), None);
}
