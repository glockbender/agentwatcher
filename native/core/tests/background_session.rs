//! The cases of `BackgroundSessionAttachTests` in Swift, under its names, but for the five about
//! Ghostty's tabs and the one about where a record lies (`ClaudeSessionRecord::file_name` here).

use agent_watch_core::background_session::{
    attach_words, command, is_addressable_job_id, job_id, viewer_process_id,
};
use agent_watch_core::time::Moment;

const BACKGROUND_RECORD: &[u8] =
    r#"{"pid":"58778","sessionId":"3345bfdf-948a-49e2-9aef-24f7883a6605","kind":"bg",
 "jobId":"3345bfdf","name":"Следующие задачи по плану реализации","status":"idle"}"#
        .as_bytes();

#[test]
fn the_terminal_that_parked_the_job_is_its_viewer() {
    let parked: &[u8] =
        br#"{"pid":81685,"kind":"interactive","name":"agent-watch-31","parkedJobId":"b95a16c1"}"#;
    let other: &[u8] = br#"{"pid":30515,"kind":"interactive","name":"x","parkedJobId":"23f9286d"}"#;
    let job: &[u8] = br#"{"pid":16222,"kind":"bg","jobId":"b95a16c1"}"#;
    assert_eq!(
        viewer_process_id("b95a16c1", [other, job, parked], |_, _| true),
        Some(81685)
    );
}

#[test]
fn a_parked_terminal_whose_process_is_gone_is_no_viewer() {
    let parked: &[u8] = br#"{"pid":81685,"kind":"interactive","parkedJobId":"b95a16c1"}"#;
    assert_eq!(viewer_process_id("b95a16c1", [parked], |_, _| false), None);
}

#[test]
fn only_an_interactive_record_naming_the_job_as_parked_counts() {
    let job: &[u8] = br#"{"pid":16222,"kind":"bg","jobId":"b95a16c1","parkedJobId":"b95a16c1"}"#;
    let quoted: &[u8] = br#"{"pid":"4242","kind":"interactive","parkedJobId":"b95a16c1"}"#;
    assert_eq!(viewer_process_id("b95a16c1", [job], |_, _| true), None);
    assert_eq!(
        viewer_process_id("b95a16c1", [b"not json".as_slice(), quoted], |_, _| true),
        Some(4242)
    );
}

#[test]
fn the_kernels_own_reading_of_the_start_is_preferred() {
    let parked: &[u8] = br#"{"pid":81685,"kind":"interactive","parkedJobId":"b95a16c1",
        "procStart":"Sat Sep 12 09:53:31 2026","startedAt":1789206871829}"#;
    let older: &[u8] =
        br#"{"pid":4242,"kind":"interactive","parkedJobId":"b95a16c1","startedAt":1789206871829}"#;
    let mut starts = Vec::new();
    for record in [parked, older] {
        viewer_process_id("b95a16c1", [record], |process_id, started_at| {
            starts.push((process_id, started_at));
            true
        });
    }
    assert_eq!(
        starts,
        [
            (81685, Some(Moment::from_unix_seconds(1_789_206_811))),
            (4242, Moment::from_unix_milliseconds(1_789_206_871_829.0)),
        ]
    );
}

#[test]
fn the_job_id_is_read_from_the_processs_own_record() {
    assert_eq!(job_id(BACKGROUND_RECORD).as_deref(), Some("3345bfdf"));
}

#[test]
fn a_record_without_a_job_yields_nothing() {
    let interactive = br#"{"pid":"46205","kind":"interactive","name":"chatgpt-history-export"}"#;
    assert_eq!(job_id(interactive), None);
    assert_eq!(job_id(b"not json"), None);
}

#[test]
fn only_a_plain_identifier_is_typed_into_a_shell() {
    assert_eq!(job_id(br#"{"jobId":"3345bfdf; rm -rf ~"}"#), None);
    assert_eq!(job_id(br#"{"jobId":""}"#), None);
    assert_eq!(job_id(br#"{"jobId":"a b"}"#), None);
    assert_eq!(
        command("3345bfdf", None).as_deref(),
        Some("claude attach 3345bfdf")
    );
    assert_eq!(
        command("job_1-A", None).as_deref(),
        Some("claude attach job_1-A")
    );
    assert_eq!(command("3345bfdf\n", None), None);
}

#[test]
fn an_identifier_shaped_like_an_option_is_refused() {
    assert!(!is_addressable_job_id("-x"));
    assert_eq!(attach_words("--help"), None);
    assert!(is_addressable_job_id("job-1"));
}

/// A job of an added Claude folder is known only to a Claude Code told of that folder, so the line
/// names it.
#[test]
fn a_job_of_an_added_folder_is_attached_with_that_folder_named() {
    assert_eq!(
        command("3345bfdf", Some("/Users/someone/Мои агенты/.claude-work")).as_deref(),
        Some(
            "env CLAUDE_CONFIG_DIR='/Users/someone/Мои агенты/.claude-work' claude attach 3345bfdf"
        )
    );
}

/// The path is typed too, through a script and a shell, and each has its own way with these.
#[test]
fn a_folder_whose_name_may_not_be_typed_is_refused() {
    let long = "ы".repeat(500);
    for name in [
        "O'Brien",
        "a\"b",
        "a\\b",
        "a!b",
        "a\nb",
        "a\u{1B}b",
        "a\u{2028}b",
        &long,
    ] {
        let folder = format!("/Users/someone/{name}");
        assert_eq!(command("3345bfdf", Some(&folder)), None, "{name:?}");
    }
    assert_eq!(command("3345bfdf", Some("relative/.claude")), None);
    assert!(command("3345bfdf", Some("/tmp/$(id); x")).is_some());
}
