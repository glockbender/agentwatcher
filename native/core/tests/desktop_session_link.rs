//! The address a desktop client answers with one of its sessions, and what may go into it. The
//! cases named after `DesktopSessionLinkTests` are those cases. Measured on Claude.app 2.26454.0
//! and ChatGPT.app 26.1002.52244 — `docs/session-focus.md`, «Десктопные клиенты».

mod support;

use agent_watch_core::desktop_session_link::{
    claude, claude_for_record, claude_route, codex, codex_route,
};
use agent_watch_core::label_for_raw_identifier;
use agent_watch_core::process::ClaudeSessionRecord;
use agent_watch_core::session_reach::{TabFocusAttempt, TabRoute};
use agent_watch_core::{AgentSource, Moment, SessionMode, SessionPhase};

fn record(text: &str) -> ClaudeSessionRecord {
    ClaudeSessionRecord::from_bytes(text.as_bytes()).expect("a record")
}

/// The record of a process Claude.app started, as Claude Code 2.1.289 wrote it.
#[test]
fn a_record_claude_app_wrote_names_the_session_inside_the_app() {
    let record = record(
        r#"{"pid":8864,"sessionId":"b328413e-5219-4a09-a31d-fa7339d39d6e",
            "procStart":"Wed Oct  7 17:43:39 2026","kind":"interactive",
            "entrypoint":"claude-desktop","hostSessionId":"local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8"}"#,
    );

    assert!(record.is_desktop_session);
    assert_eq!(
        record.desktop_session_id.as_deref(),
        Some("local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8")
    );
}

/// A terminal session's record has no host of its own, and a host other than Claude.app would
/// name the session in a scheme Claude.app's link does not take.
#[test]
fn only_a_record_claude_app_wrote_names_a_session_inside_it() {
    let terminal = record(r#"{"pid":58741,"procStart":"Mon Sep 28 15:58:38 2026"}"#);
    let elsewhere = record(
        r#"{"pid":400,"entrypoint":"cli","hostSessionId":"local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8"}"#,
    );

    assert!(!terminal.is_desktop_session);
    assert_eq!(terminal.desktop_session_id, None);
    assert!(!elsewhere.is_desktop_session);
    assert_eq!(elsewhere.desktop_session_id, None);
}

/// The record is of a live process, but a number handed out again may by now be another of
/// Claude.app's sessions: only the row's own session gets the link.
#[test]
fn claude_app_is_asked_only_for_the_rows_own_session() {
    let record = record(
        r#"{"pid":8864,"sessionId":"b328413e-5219-4a09-a31d-fa7339d39d6e","entrypoint":"claude-desktop",
            "hostSessionId":"local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8"}"#,
    );
    let own = label_for_raw_identifier("b328413e-5219-4a09-a31d-fa7339d39d6e");
    let other = label_for_raw_identifier("a9afa821-f4f2-4a6c-b65e-4535a6e5c1bb");

    assert_eq!(
        claude_for_record(&record, &own).as_deref(),
        Some("claude://code/continue?session=local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8")
    );
    assert_eq!(claude_for_record(&record, &other), None);
}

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

/// Why a click on a row in a desktop client opens no chat, in the event log's words, or that the
/// client simply has none for it.
#[test]
fn a_row_with_no_chat_of_its_own_says_why() {
    let agent = |source| {
        let mut row = support::session(
            source,
            SessionMode::Unknown,
            SessionPhase::Idle,
            Moment::from_unix_seconds(0),
        );
        row.agent_process_id = Some(7);
        row
    };
    let claude = agent(AgentSource::Claude);
    let codex = agent(AgentSource::Codex);
    let missing = |why: &str| TabRoute::NoTab(TabFocusAttempt::Missing(why.to_owned()));
    let nothing = || TabRoute::NoTab(TabFocusAttempt::Unaddressable);

    assert_eq!(
        claude_route(&claude, None),
        missing("Claude Code keeps no record of process 7")
    );
    let in_its_terminal = record(r#"{"pid":7,"sessionId":"s","entrypoint":"cli"}"#);
    assert_eq!(claude_route(&claude, Some(&in_its_terminal)), nothing());
    let another = record(
        r#"{"pid":7,"sessionId":"other","entrypoint":"claude-desktop","hostSessionId":"local_a1"}"#,
    );
    assert_eq!(
        claude_route(&claude, Some(&another)),
        missing("Claude Code's record of process 7 names no session of this row's")
    );
    assert_eq!(claude_route(&codex, Some(&another)), nothing());

    assert_eq!(codex_route(&claude, Some("rollout")), nothing());
    assert_eq!(
        codex_route(&codex, None),
        missing("the thread's transcript has not been found yet")
    );
    assert_eq!(
        codex_route(&codex, Some("rollout-x")),
        missing("the transcript found for this row is named after another thread")
    );
}
