//! What the Usage by profile page says about each agent folder.
//!
//! The case of `UsageProfilesViewTests` on the Swift side, under its name, and the rules it
//! leaves open; which case has no pair there is listed in `docs/rust-core-reads.md`. Reading a
//! folder's Codex quota from its transcripts is `CodexProfileUsage` of the lookup, step 4: a
//! label stands in for the reading here.

use agent_watch_core::usage_profiles::{
    CodexStatus, claude_note, codex_note, codex_status, remaining_percent,
};

/// While a profile is being read for the first time the page says so, instead of saying that
/// no quota was found; a reading already shown stays through the next read.
#[test]
fn a_codex_profile_says_it_is_reading_until_the_read_ends() {
    let usage = "chat";
    assert_eq!(codex_status::<&str>(true, None, true), CodexStatus::Reading);
    assert_eq!(codex_status::<&str>(true, None, false), CodexStatus::None);
    assert_eq!(
        codex_status(true, Some(usage), true),
        CodexStatus::Found(usage)
    );
    assert_eq!(
        codex_status(false, Some(usage), true),
        CodexStatus::TranscriptsOff
    );
}

#[test]
fn a_reading_found_after_the_read_stays_found() {
    assert_eq!(
        codex_status(true, Some("chat"), false),
        CodexStatus::Found("chat")
    );
    assert_eq!(
        codex_status::<&str>(false, None, false),
        CodexStatus::TranscriptsOff
    );
}

#[test]
fn a_codex_folder_says_why_it_shows_no_reading() {
    assert_eq!(
        codex_note(&CodexStatus::<&str>::TranscriptsOff),
        Some("Transcript reading is off in General settings.")
    );
    assert_eq!(
        codex_note(&CodexStatus::<&str>::Reading),
        Some("Reading this profile’s transcripts…")
    );
    assert_eq!(codex_note(&CodexStatus::Found("chat")), None);
    assert_eq!(
        codex_note(&CodexStatus::<&str>::None),
        Some("No dated quota found in observed chats in this profile.")
    );
}

/// Claude's quota is read for the default folder alone: another folder says so whether or not
/// a reading exists.
#[test]
fn only_the_default_claude_folder_shows_a_quota() {
    assert_eq!(
        claude_note(false, true),
        Some("Claude quota is available for the default profile.")
    );
    assert_eq!(
        claude_note(false, false),
        Some("Claude quota is available for the default profile.")
    );
    assert_eq!(claude_note(true, true), None);
    assert_eq!(
        claude_note(true, false),
        Some("No quota recorded for the default profile.")
    );
}

#[test]
fn what_is_left_is_the_rest_of_a_hundred() {
    assert!((remaining_percent(30.0) - 70.0).abs() < f64::EPSILON);
    assert!((remaining_percent(100.0)).abs() < f64::EPSILON);
    assert!((remaining_percent(12.5) - 87.5).abs() < f64::EPSILON);
}

#[test]
fn figures_are_written_short_and_grouped() {
    use agent_watch_core::usage_profiles::{remaining_text, tokens_text};

    assert_eq!(remaining_text(42.5), "57.5% remaining at reading");
    assert_eq!(remaining_text(0.0), "100% remaining at reading");
    assert_eq!(
        tokens_text(None, 999),
        "Tokens in the observed chat at this reading: 999"
    );
    assert_eq!(
        tokens_text(Some("Fix"), 1_234_567),
        "Tokens in Fix at this reading: 1,234,567"
    );
}
