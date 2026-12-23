//! A Claude process known by its own record where its path no longer says it — the cases of
//! `ClaudeRecordRecognitionTests` under the same names. Swift reads the records from a folder;
//! here the caller's reading is a function that parses the bytes and compares the record's start
//! with the system's, as the sender does. Left on the Swift side: the one line of
//! `a_process_without_a_path_is_known_by_its_command_name` that asks the kernel for the test's
//! own name.

use agent_watch_core::Moment;
use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_core::desktop_session_link::claude_for_record;
use agent_watch_core::process::{
    AgentProcessRules, ClaudeProcessRules, ClaudeSessionRecord, ProcessSnapshot, ancestor_snapshots,
};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::wire::{AgentSource, SessionClientKind};

/// `Mon Sep 14 15:06:01 2026`, the start every record here names.
const STARTED: Moment = Moment::from_unix_seconds(1_789_398_361);

const DESKTOP_AGENT: &str = "/Users/someone/Library/Application Support/Claude/claude-code/2.1.289/ee67e3f1ea60/claude.app/Contents/MacOS/claude";

fn process(process_id: i32, name: &str, path: Option<&str>) -> ProcessSnapshot {
    ProcessSnapshot::new(process_id, name, path)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

fn no_arguments(_: i32) -> Option<Vec<String>> {
    None
}

/// The records of these processes, each with `fields` added, read the way the caller reads
/// them: a record whose start is not the system's start of that process is somebody else's.
fn recording(
    process_ids: &[i32],
    fields: &str,
    system_start: Moment,
) -> impl Fn(i32) -> Option<ClaudeSessionRecord> + use<> {
    let process_ids = process_ids.to_vec();
    let extra = if fields.is_empty() {
        String::new()
    } else {
        format!(",{fields}")
    };
    move |process_id| {
        if !process_ids.contains(&process_id) {
            return None;
        }
        let bytes =
            format!(r#"{{"pid":{process_id},"procStart":"Mon Sep 14 15:06:01 2026"{extra}}}"#);
        let record = ClaudeSessionRecord::from_bytes(bytes.as_bytes())?;
        ClaudeSessionRecord::starts_match(record.started_at?, system_start).then_some(record)
    }
}

#[test]
fn an_agent_whose_version_was_deleted_is_known_by_its_record() {
    let ancestors = [
        process(900, "sh", Some("/bin/sh")),
        process(39806, "2.1.270", None),
        process(39534, "zsh", Some("/bin/zsh")),
    ];
    let records = recording(&[39806], "", STARTED);
    let rules = ClaudeProcessRules::new(&records);
    let claude = |_: i32| Some(words(&["claude"]));

    assert_eq!(rules.agent_process_id(&ancestors, &|_| None), Some(39806));
    assert_eq!(
        rules.client_kind(&ancestors, &claude),
        Some(SessionClientKind::Cli)
    );
    assert_eq!(
        ClaudeProcessRules::by_path_alone().agent_process_id(&ancestors, &|_| None),
        None
    );
}

#[test]
fn an_agent_reported_under_the_bundles_name_is_known_by_its_record() {
    let ancestors = [process(
        11860,
        "claude",
        Some("/private/opaque/claude/ClaudeCode.app/Contents/MacOS/claude"),
    )];
    let records = recording(&[11860], "", STARTED);

    assert_eq!(
        ClaudeProcessRules::new(&records).agent_process_id(&ancestors, &|_| None),
        Some(11860)
    );
    assert_eq!(
        ClaudeProcessRules::by_path_alone().agent_process_id(&ancestors, &|_| None),
        None
    );
}

#[test]
fn the_path_still_knows_a_session_without_a_record() {
    let ancestors = [process(
        400,
        "2.1.282",
        Some("/private/opaque/claude/versions/2.1.282"),
    )];
    let records = recording(&[], "", STARTED);

    assert_eq!(
        ClaudeProcessRules::new(&records).agent_process_id(&ancestors, &|_| None),
        Some(400)
    );
}

#[test]
fn a_process_known_by_its_record_is_still_asked_whether_it_is_a_helper() {
    let ancestors = [
        process(16222, "2.1.269", None),
        process(
            16043,
            "claude",
            Some("/private/opaque/claude/ClaudeCode.app/Contents/MacOS/claude"),
        ),
    ];
    let arguments = |process_id: i32| match process_id {
        16222 => Some(words(&[
            "/private/opaque/claude/versions/2.1.269",
            "--session-id",
            "b95a16c1-0000",
        ])),
        16043 => Some(words(&[
            "claude bg-pty-host",
            "--bg-pty-host",
            "/private/opaque/pty/b95a16c1.sock",
        ])),
        _ => None,
    };
    let records = recording(&[16222, 16043], "", STARTED);

    assert_eq!(
        ClaudeProcessRules::new(&records).client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Background)
    );
}

#[test]
fn the_walk_goes_on_past_a_process_the_kernel_names_no_path_for() {
    let snapshots = [
        process(900, "sh", Some("/bin/sh")),
        process(39806, "2.1.270", None),
        process(39534, "zsh", Some("/bin/zsh")),
    ];
    let parents = [(900, 39806), (39806, 39534), (39534, 4837)];

    let walked = ancestor_snapshots(
        900,
        |process_id| {
            snapshots
                .iter()
                .find(|snapshot| snapshot.process_id == process_id)
                .cloned()
        },
        |process_id| {
            parents
                .iter()
                .find(|(child, _)| *child == process_id)
                .map(|(_, parent)| *parent)
        },
    );

    let walked: Vec<i32> = walked.iter().map(|snapshot| snapshot.process_id).collect();
    assert_eq!(walked, [900, 39806, 39534], "4837 is not running");
}

#[test]
fn a_process_without_a_path_is_known_by_its_command_name() {
    let pathless = ProcessSnapshot::from_system(39806, None, Some("2.1.270")).expect("a process");

    assert_eq!(pathless.executable_name, "2.1.270");
    assert_eq!(pathless.executable_path, None);
    assert_eq!(ProcessSnapshot::from_system(39806, None, None), None);
    assert_eq!(
        ProcessSnapshot::from_system(400, Some("/bin/zsh"), Some("zsh"))
            .map(|snapshot| snapshot.executable_name)
            .as_deref(),
        Some("zsh")
    );
}

#[test]
fn a_session_claude_app_started_is_a_desktop_one() {
    let ancestors = [
        process(900, "sh", Some("/bin/sh")),
        process(8864, "claude", Some(DESKTOP_AGENT)),
        process(
            8863,
            "disclaimer",
            Some("/Applications/Claude.app/Contents/Helpers/disclaimer"),
        ),
        process(
            81418,
            "Claude",
            Some("/Applications/Claude.app/Contents/MacOS/Claude"),
        ),
    ];
    let records = recording(
        &[8864],
        r#""entrypoint":"claude-desktop","hostSessionId":"local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8""#,
        STARTED,
    );
    let rules = ClaudeProcessRules::new(&records);

    assert_eq!(rules.agent_process_id(&ancestors, &|_| None), Some(8864));
    assert_eq!(
        rules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Desktop)
    );
    // The options of a run driven by a program, but no `-p`.
    let app_session = |_: i32| {
        Some(words(&[
            DESKTOP_AGENT,
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
            "--model",
            "claude-opus-5-5",
            "--permission-prompt-tool",
            "stdio",
            "--resume=1e4ffa7d-7801-4cae-aea3-a9b0c2b8b614",
            "--allowedTools",
            "mcp__computer-use",
            "--disallowedTools",
            "SubscribePR",
            "--setting-sources=user,project,local",
            "--permission-mode",
            "auto",
            "--allow-dangerously-skip-permissions",
            "--include-partial-messages",
            "--await-initialize",
            "--thinking-display",
            "omitted",
            "--replay-user-messages",
            "--settings",
            r#"{"deniedMcpServers":[]}"#,
        ]))
    };
    assert_eq!(
        rules.client_kind(&ancestors, &app_session),
        Some(SessionClientKind::Desktop)
    );
}

#[test]
fn claude_typed_into_a_terminal_under_claude_app_is_no_desktop_session() {
    let ancestors = [
        process(
            400,
            "2.1.289",
            Some("/private/opaque/claude/versions/2.1.289"),
        ),
        process(300, "zsh", Some("/bin/zsh")),
        process(
            81418,
            "Claude",
            Some("/Applications/Claude.app/Contents/MacOS/Claude"),
        ),
    ];
    let records = recording(&[400], r#""entrypoint":"cli""#, STARTED);

    assert_eq!(
        ClaudeProcessRules::new(&records).client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
    assert_eq!(
        ClaudeProcessRules::by_path_alone().client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn a_process_found_running_is_the_session_its_record_names() {
    let session_id = "b328413e-5219-4a09-a31d-fa7339d39d6e";
    let fields = format!(
        r#""sessionId":"{session_id}","entrypoint":"claude-desktop",
        "hostSessionId":"local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8""#
    );
    let records = recording(&[8864], &fields, STARTED);
    let rules = ClaudeProcessRules::new(&records);
    let agent = process(8864, "claude", Some(DESKTOP_AGENT));

    let found = rules.session(8864, STARTED, Some("agent-watch"), &[agent], &no_arguments);
    let row = found.row(0);

    let label = label_for_raw_identifier(session_id);
    assert_eq!(found.known_session_label.as_deref(), Some(label.as_str()));
    assert_eq!(
        row.id(),
        SessionSnapshot::id_for(AgentSource::Claude, &label),
        "the row a hook would build"
    );
    assert_eq!(row.client_kind, Some(SessionClientKind::Desktop));
    let record = records(8864).expect("a live record");
    assert_eq!(
        claude_for_record(&record, row.transcript_label()).as_deref(),
        Some("claude://code/continue?session=local_3f2a9c1e-8b47-4d05-a6e2-91c0d7b4e5f8")
    );
}

#[test]
fn only_a_live_processes_own_record_names_its_session() {
    let stranger = Moment::from_unix_seconds(1_789_398_361 + 3_600);
    let handed_out_again = recording(&[400], r#""sessionId":"b328413e-0000""#, stranger);
    let unnamed = recording(&[401], "", STARTED);
    let handed_out_again = ClaudeProcessRules::new(&handed_out_again);
    let unnamed = ClaudeProcessRules::new(&unnamed);

    for (rules, process_id, started_at) in [
        (handed_out_again, 400, stranger),
        (unnamed, 401, STARTED),
        (ClaudeProcessRules::by_path_alone(), 402, STARTED),
    ] {
        let found = rules.session(
            process_id,
            started_at,
            Some("agent-watch"),
            &[],
            &no_arguments,
        );

        assert_eq!(found.known_session_label, None, "process {process_id}");
        assert_eq!(
            found.session_label(),
            found.process_label(),
            "process {process_id}"
        );
    }
}

#[test]
fn claude_minus_p_run_from_a_claude_app_session_is_headless() {
    let ancestors = [
        process(900, "sh", Some("/bin/sh")),
        process(
            400,
            "2.1.293",
            Some("/private/opaque/claude/versions/2.1.293"),
        ),
        process(300, "zsh", Some("/bin/zsh")),
        process(8864, "claude", Some(DESKTOP_AGENT)),
    ];
    let records = recording(&[400, 8864], r#""entrypoint":"claude-desktop""#, STARTED);
    let arguments = |process_id: i32| {
        (process_id == 400).then(|| {
            words(&[
                "/Users/someone/.local/bin/claude",
                "-p",
                "--model",
                "haiku",
                "Reply with the single word: ok",
            ])
        })
    };

    assert_eq!(
        ClaudeProcessRules::new(&records).client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Headless)
    );
}

#[test]
fn a_run_is_headless_by_its_record_when_its_arguments_do_not_say() {
    let ancestors = [process(
        400,
        "2.1.293",
        Some("/private/opaque/claude/versions/2.1.293"),
    )];

    for entrypoint in ["sdk-cli", "sdk-ts", "sdk-py"] {
        let records = recording(&[400], &format!(r#""entrypoint":"{entrypoint}""#), STARTED);
        assert_eq!(
            ClaudeProcessRules::new(&records).client_kind(&ancestors, &no_arguments),
            Some(SessionClientKind::Headless),
            "{entrypoint}"
        );
    }
}

#[test]
fn claude_minus_p_under_a_background_session_is_headless() {
    let ancestors = [
        process(
            400,
            "2.1.293",
            Some("/private/opaque/claude/versions/2.1.293"),
        ),
        process(350, "zsh", Some("/bin/zsh")),
        process(
            300,
            "2.1.293",
            Some("/private/opaque/claude/versions/2.1.293"),
        ),
        process(
            200,
            "claude",
            Some("/Applications/ClaudeCode.app/Contents/MacOS/claude"),
        ),
    ];
    let arguments = |process_id: i32| match process_id {
        400 => Some(words(&["claude", "--print", "summarise the diff"])),
        300 => Some(words(&[
            "/private/opaque/claude/versions/2.1.293",
            "--fork-session",
            "--resume",
            "a.jsonl",
        ])),
        200 => Some(words(&[
            "/Applications/ClaudeCode.app/Contents/MacOS/claude",
            "--bg-pty-host",
            "3345bfdf",
        ])),
        _ => None,
    };
    let rules = ClaudeProcessRules::by_path_alone();

    assert_eq!(
        rules.client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Headless)
    );
    assert_eq!(
        rules.client_kind(ancestors.get(2..).expect("two processes"), &arguments),
        Some(SessionClientKind::Background),
        "the session that started it stays background"
    );
}

#[test]
fn only_the_print_flag_makes_a_run() {
    let run = |list: &[&str]| ClaudeProcessRules::is_headless_run(&words(list));
    assert!(run(&["claude", "-p", "hi"]));
    assert!(run(&["claude", "--model", "haiku", "--print", "hi"]));
    assert!(!run(&["claude", "explain -p"]));
    assert!(!run(&["claude", "--", "-p"]));
    assert!(!run(&["claude", "--permission-prompt-tool", "stdio"]));
    assert!(!run(&["claude"]));
}
