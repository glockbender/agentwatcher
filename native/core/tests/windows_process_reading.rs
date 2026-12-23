//! How the core reads what Windows says about a process: a command line kept as one string, and
//! paths whose parts `\` separates. Swift never meets either, so every case here is Rust's own
//! (`docs/agent-processes-windows.md`). The command lines are the ones measured on Windows
//! 10.0.22621, with the account's name replaced.

use agent_watch_core::process::{
    AgentProcessRules, ClaudeProcessRules, CodexProcessRules, PathSpelling, ProcessSnapshot,
    command_line_arguments,
};
use agent_watch_core::wire::SessionClientKind;

const WINDOWS: PathSpelling = PathSpelling {
    backslash_separates: true,
    program_suffix: ".exe",
};

fn split(line: &str) -> Vec<String> {
    command_line_arguments(line)
}

/// A program in quotes because its path has a space, and one without: Claude.app's helper and the
/// Claude Code it runs for a session.
#[test]
fn a_measured_command_line_reads_as_its_program_and_arguments() {
    assert_eq!(
        split(
            r#""C:\Program Files\WindowsApps\Claude_18.35363.2.0_x64__pzs8sxrjxfjjc\app\claude.exe" --type=utility --lang=ru"#
        ),
        [
            r"C:\Program Files\WindowsApps\Claude_18.35363.2.0_x64__pzs8sxrjxfjjc\app\claude.exe",
            "--type=utility",
            "--lang=ru",
        ]
    );
    assert_eq!(
        split(
            r"C:\Users\someone\AppData\Local\Claude-Data\claude_pzs8sxrjxfjjc\claude-code\2.1.335\b4d854cb6e07\claude.exe --output-format stream-json"
        ),
        [
            r"C:\Users\someone\AppData\Local\Claude-Data\claude_pzs8sxrjxfjjc\claude-code\2.1.335\b4d854cb6e07\claude.exe",
            "--output-format",
            "stream-json",
        ]
    );
}

/// The rules of the C runtime, which Rust's own `std::env::args` read the same way on every line
/// here (measured on Windows 10.0.22621): backslashes count only before a quote, and inside quotes
/// `""` is one quote. `CommandLineToArgvW` reads `""` inside quotes as a quote that also ends them,
/// so the last two lines split differently there.
#[test]
fn quotes_and_backslashes_read_as_the_c_runtime_reads_them() {
    let cases: [(&str, &[&str]); 9] = [
        (r#"p "a b" c"#, &["p", "a b", "c"]),
        (r"p a\\b c", &["p", r"a\\b", "c"]),
        (r#"p a\"b"#, &["p", r#"a"b"#]),
        (r#"p a\\"b c"#, &["p", r"a\b c"]),
        (r#"p a\\\"b"#, &["p", r#"a\"b"#]),
        (r#"p a "" b"#, &["p", "a", "", "b"]),
        (
            r#"p --settings "{\"a\":[]}""#,
            &["p", "--settings", r#"{"a":[]}"#],
        ),
        (r#"p "a""b" c"#, &["p", r#"a"b"#, "c"]),
        (r#"p x """ y"#, &["p", "x", r#"" y"#]),
    ];
    for (line, arguments) in cases {
        assert_eq!(split(line), arguments, "{line}");
    }
    assert!(split("").is_empty());
}

#[test]
fn a_program_on_windows_is_named_without_its_suffix() {
    let codex = ProcessSnapshot::from_system_spelled(
        17,
        Some(r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\0a1b2c\codex.exe"),
        None,
        WINDOWS,
    )
    .expect("a process");
    assert_eq!(codex.executable_name, "codex");
    let shouting = ProcessSnapshot::from_system_spelled(18, Some(r"C:\x\CODEX.EXE"), None, WINDOWS);
    assert_eq!(
        shouting.map(|snapshot| snapshot.executable_name).as_deref(),
        Some("CODEX")
    );
    let only_a_suffix = ProcessSnapshot::from_system_spelled(19, Some(r"C:\x\.exe"), None, WINDOWS);
    assert_eq!(
        only_a_suffix
            .map(|snapshot| snapshot.executable_name)
            .as_deref(),
        Some(".exe")
    );
    // Read as Swift reads a path, `\` is part of a name.
    let unix = ProcessSnapshot::from_system(20, Some(r"/opt/odd\name"), None).expect("a process");
    assert_eq!(unix.executable_name, r"odd\name");
}

/// `codex exec` on Windows: PowerShell runs the hook, and the nearest `codex` above it is the run.
#[test]
fn a_codex_exec_hook_on_windows_names_its_codex() {
    let ancestors: Vec<ProcessSnapshot> = [
        (
            300,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ),
        (
            200,
            r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\0a1b2c\codex.exe",
        ),
        (
            100,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ),
    ]
    .into_iter()
    .filter_map(|(process_id, path)| {
        ProcessSnapshot::from_system_spelled(process_id, Some(path), None, WINDOWS)
    })
    .collect();

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &|_| None),
        Some(200)
    );
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &|_| Some(vec![
            "codex".to_owned(),
            "exec".to_owned()
        ])),
        Some(200)
    );
    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &|_| None),
        Some(SessionClientKind::Cli)
    );
}

/// A program path with a space is no name a process gave itself, and its helper's words are the
/// next arguments.
#[test]
fn a_windows_helper_is_known_by_its_words_and_its_program() {
    let session = ProcessSnapshot::new(
        16222,
        "claude",
        Some(r"C:\Users\someone\.local\bin\claude.exe"),
    );
    let host = ProcessSnapshot::new(16043, "claude", Some(r"C:\Program Files\Claude\claude.exe"));
    let records = |process_id: i32| {
        (process_id == 16222).then(|| {
            agent_watch_core::process::ClaudeSessionRecord::from_bytes(
                br#"{"pid":16222,"procStart":"134410381991809794"}"#,
            )
            .expect("a record")
        })
    };
    let arguments = |process_id: i32| match process_id {
        16222 => Some(split(
            r"C:\Users\someone\.local\bin\claude.exe --session-id b95a16c1-0000",
        )),
        16043 => Some(split(
            r#""C:\Program Files\Claude\claude.exe" --bg-pty-host 3345bfdf"#,
        )),
        _ => None,
    };
    let rules = ClaudeProcessRules::new(&records).spelling(WINDOWS);

    assert_eq!(
        rules.client_kind(&[session.clone(), host.clone()], &arguments),
        Some(SessionClientKind::Background)
    );
    // Read with `/` alone, the host's path is a name with words in it, and the helper is missed.
    assert_eq!(
        ClaudeProcessRules::new(&records).client_kind(&[session, host], &arguments),
        Some(SessionClientKind::Cli)
    );
}

/// The original of a copy named by its transcript's Windows path is the transcript's name.
#[test]
fn a_windows_fork_names_its_original_by_the_transcripts_name() {
    let arguments = split(
        r"C:\Users\someone\.local\bin\claude.exe --session-id b95a16c1-0000 --fork-session --resume C:\Users\someone\.claude\projects\x\ab007d7a-9ae2-4888-8b57-2920b3cc1bb9.jsonl",
    );
    let windows = ClaudeProcessRules::by_path_alone().spelling(WINDOWS);

    assert_eq!(
        windows
            .forked_from_session_id(&arguments, "b95a16c1-0000")
            .as_deref(),
        Some("ab007d7a-9ae2-4888-8b57-2920b3cc1bb9")
    );
    assert_eq!(
        ClaudeProcessRules::by_path_alone()
            .forked_from_session_id(&arguments, "b95a16c1-0000")
            .as_deref(),
        Some(r"C:\Users\someone\.claude\projects\x\ab007d7a-9ae2-4888-8b57-2920b3cc1bb9.jsonl"),
        "read with `/` alone, the whole path would be the original"
    );
}
