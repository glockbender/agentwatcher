//! Which of a hook's ancestors is its agent's process, and what kind of session it runs — the
//! cases of `AgentProcessLocatorTests` and `AgentProcessRulesTests`, and the two of
//! `ClaudeUsageProbeTests` about a Claude Code the app started, under the same names. Left on the
//! Swift side: the two cases that ask the kernel about the test's own process, and Codex's
//! `liveSessions`, which finds none; the choice of Claude's is in `live_sessions`. The cases about Codex's
//! `app-server` are Rust's own.

use agent_watch_core::process::{
    AgentProcessRules, ClaudeProcessRules, CodexProcessRules, PathSpelling, ProcessSnapshot,
    SharedHostKind, process_rules,
};
use agent_watch_core::wire::{AgentSource, SessionClientKind};

fn process(process_id: i32, name: &str, path: Option<&str>) -> ProcessSnapshot {
    ProcessSnapshot::new(process_id, name, path)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

fn arguments_by_process(table: &[(i32, &[&str])]) -> impl Fn(i32) -> Option<Vec<String>> + use<> {
    let table: Vec<(i32, Vec<String>)> = table
        .iter()
        .map(|(process_id, list)| (*process_id, words(list)))
        .collect();
    move |process_id| {
        table
            .iter()
            .find(|(id, _)| *id == process_id)
            .map(|(_, list)| list.clone())
    }
}

fn no_arguments(_: i32) -> Option<Vec<String>> {
    None
}

fn by_path_alone() -> ClaudeProcessRules<'static> {
    ClaudeProcessRules::by_path_alone()
}

#[test]
fn finds_claude_process_among_hook_shell_ancestors() {
    let ancestors = [
        process(500, "sh", None),
        process(
            400,
            "claude",
            Some("/private/opaque/claude/versions/claude"),
        ),
        process(300, "zsh", None),
        process(200, "goland", None),
    ];

    assert_eq!(
        by_path_alone().agent_process_id(&ancestors, &|_| None),
        Some(400)
    );
}

#[test]
fn does_not_treat_an_unrelated_ancestor_as_claude() {
    let ancestors = [
        process(500, "sh", None),
        process(300, "zsh", None),
        process(200, "goland", None),
    ];

    assert_eq!(
        by_path_alone().agent_process_id(&ancestors, &|_| None),
        None
    );
}

#[test]
fn does_not_trust_an_ancestor_named_claude_without_an_installation_path() {
    assert_eq!(
        by_path_alone().agent_process_id(&[process(400, "claude", None)], &|_| None),
        None
    );
}

#[test]
fn finds_versioned_claude_executable_from_its_installation_layout() {
    let ancestors = [
        process(500, "sh", None),
        process(
            400,
            "2.1.257",
            Some("/private/opaque/claude/versions/2.1.257"),
        ),
        process(300, "zsh", None),
    ];

    assert_eq!(
        by_path_alone().agent_process_id(&ancestors, &|_| None),
        Some(400)
    );
}

#[test]
fn does_not_treat_an_arbitrary_versioned_executable_as_claude() {
    let ancestors = [process(
        500,
        "2.1.257",
        Some("/private/opaque/not-claude/versions/2.1.257"),
    )];

    assert_eq!(
        by_path_alone().agent_process_id(&ancestors, &|_| None),
        None
    );
}

/// Swift asks the kernel for the arguments of process 400, which runs no helper there; here the
/// system says nothing.
#[test]
fn classifies_claude_hook_as_cli_without_sending_its_host_path() {
    let ancestors = [
        process(500, "sh", None),
        process(
            400,
            "2.1.257",
            Some("/private/opaque/claude/versions/2.1.257"),
        ),
    ];

    assert_eq!(
        by_path_alone().client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn classifies_codex_desktop_from_its_trusted_application_bundle() {
    let ancestors = [
        process(500, "sh", None),
        process(
            400,
            "codex",
            Some("/Applications/ChatGPT.app/Contents/Resources/codex"),
        ),
    ];

    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Desktop)
    );
}

#[test]
fn classifies_codex_cli_only_when_the_executable_is_not_the_desktop_bundle() {
    let ancestors = [process(
        400,
        "codex",
        Some("/opt/homebrew/Caskroom/codex/0.140.0/codex-aarch64-apple-darwin"),
    )];

    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn the_agents_own_helpers_are_not_sessions() {
    assert!(ClaudeProcessRules::is_helper_command(&words(&[
        "/private/opaque/.local/bin/claude",
        "daemon",
        "run",
        "--origin",
        "transient",
    ])));
    assert!(
        ClaudeProcessRules::is_helper_command(&words(&[
            "claude bg-pty-host",
            "--bg-pty-host",
            "/private/opaque/spare.pty.sock",
            "200",
            "50",
        ])),
        "a helper renames itself, so its job is written into the first argument rather than the second"
    );
    assert!(ClaudeProcessRules::is_helper_command(&words(&[
        "claude bg-spare",
        "--bg-spare",
        "/private/opaque/claim.sock",
    ])));
}

#[test]
fn a_viewer_attached_to_a_background_session_is_not_a_second_session() {
    assert!(ClaudeProcessRules::is_helper_command(&words(&[
        "claude", "attach", "3345bfdf"
    ])));
    assert!(ClaudeProcessRules::is_helper_command(&words(&[
        "claude attach 3345bfdf"
    ])));
}

#[test]
fn the_words_after_the_program_are_read_the_same_way_in_both_shapes() {
    let read = |list: &[&str]| ClaudeProcessRules::command_words(&words(list));
    assert_eq!(
        read(&["claude", "attach", "3345bfdf"]),
        ["attach", "3345bfdf"]
    );
    assert_eq!(read(&["claude attach 3345bfdf"]), ["attach", "3345bfdf"]);
    assert!(read(&["/private/opaque/.local/bin/claude"]).is_empty());
    assert!(read(&[]).is_empty());
    assert_eq!(
        read(&["/Volumes/My Disk/.local/bin/claude", "daemon", "run"]),
        ["daemon", "run"],
        "a path is one word however many spaces it has; only a renamed process carries words in the program's place"
    );
}

#[test]
fn a_session_is_not_mistaken_for_a_helper() {
    assert!(!ClaudeProcessRules::is_helper_command(&words(&["claude"])));
    assert!(!ClaudeProcessRules::is_helper_command(&words(&[
        "claude", "--resume"
    ])));
    assert!(
        !ClaudeProcessRules::is_helper_command(&words(&[
            "claude",
            "daemon of the lamp, explain yourself"
        ])),
        "a prompt is one argument, and the word it starts with is not a subcommand"
    );
    assert!(!ClaudeProcessRules::is_helper_command(&[]));
}

#[test]
fn a_session_under_the_agents_pty_host_is_reported_as_background() {
    let ancestors = [
        process(
            16222,
            "2.1.269",
            Some("/private/opaque/claude/versions/2.1.269"),
        ),
        process(
            16043,
            "claude",
            Some("/private/opaque/claude/ClaudeCode.app/Contents/MacOS/claude"),
        ),
    ];
    let session: &[&str] = &[
        "/private/opaque/claude/versions/2.1.269",
        "--session-id",
        "b95a16c1-0000",
        "--fork-session",
        "--resume",
        "/private/opaque/projects/x/ab007d7a-0000.jsonl",
        "--permission-mode",
        "auto",
    ];
    let arguments = arguments_by_process(&[
        (16222, session),
        (
            16043,
            &[
                "/private/opaque/claude/ClaudeCode.app/Contents/MacOS/claude",
                "--bg-pty-host",
                "/private/opaque/pty/b95a16c1.sock",
                "86",
                "79",
                "--",
                "/private/opaque/claude/versions/2.1.269",
            ],
        ),
    ]);

    assert_eq!(
        by_path_alone().client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Background)
    );
    // The renamed shape the host had in earlier builds is still a host.
    let renamed = arguments_by_process(&[
        (16222, session),
        (
            16043,
            &[
                "claude bg-pty-host",
                "--bg-pty-host",
                "/private/opaque/pty/b95a16c1.sock",
            ],
        ),
    ]);
    assert_eq!(
        by_path_alone().client_kind(&ancestors, &renamed),
        Some(SessionClientKind::Background)
    );
}

#[test]
fn a_fork_names_the_session_it_continues_for_the_session_it_was_started_for() {
    const ORIGINAL: &str = "ab007d7a-9ae2-4888-8b57-2920b3cc1bb9";
    let rules = by_path_alone();
    let launched_by_claude = words(&[
        "/private/opaque/claude/versions/2.1.269",
        "--session-id",
        "b95a16c1-0000",
        "--fork-session",
        "--resume",
        "/private/opaque/projects/x/ab007d7a-9ae2-4888-8b57-2920b3cc1bb9.jsonl",
        "--permission-mode",
        "auto",
    ]);
    assert_eq!(
        rules
            .forked_from_session_id(&launched_by_claude, "b95a16c1-0000")
            .as_deref(),
        Some("ab007d7a-9ae2-4888-8b57-2920b3cc1bb9")
    );
    assert_eq!(
        rules.forked_from_session_id(&launched_by_claude, "stub-0000"),
        None,
        "the two-second session the resume leaves behind continues nothing"
    );
    // Every spelling of `--resume` Claude Code passes, read the same way.
    let resume_equals = format!("--resume={ORIGINAL}");
    for spelling in [
        vec!["--resume", ORIGINAL],
        vec!["-r", ORIGINAL],
        vec![resume_equals.as_str()],
    ] {
        let arguments = words(
            &[
                &["claude", "--session-id", "b95a16c1-0000", "--fork-session"][..],
                &spelling,
            ]
            .concat(),
        );
        assert_eq!(
            rules
                .forked_from_session_id(&arguments, "b95a16c1-0000")
                .as_deref(),
            Some(ORIGINAL),
            "{spelling:?}"
        );
    }
    // Typed by a person, without the `--session-id` Claude Code always passes.
    for typed in [
        vec!["claude", "--resume", ORIGINAL, "--fork-session"],
        vec!["claude", "-r", ORIGINAL, "--fork-session"],
        vec!["claude", "--fork-session", resume_equals.as_str()],
    ] {
        assert_eq!(
            rules.forked_from_session_id(&words(&typed), "any"),
            None,
            "{typed:?}"
        );
    }
    // A plain resume keeps its identifier, so there is nothing to continue from.
    assert_eq!(
        rules.forked_from_session_id(
            &words(&[
                "claude",
                "--resume",
                "/private/opaque/projects/x/ab007d7a-0000.jsonl"
            ]),
            "any"
        ),
        None
    );
    // A fork with nothing to fork from, and a resume that names nothing, say nothing.
    for empty in [
        &["claude", "--fork-session"][..],
        &["claude", "--fork-session", "--resume"],
        &["claude"],
    ] {
        assert_eq!(
            rules.forked_from_session_id(&words(empty), "any"),
            None,
            "{empty:?}"
        );
    }
}

#[test]
fn an_ancestor_of_its_own_with_a_helpers_word_in_it_is_not_the_agents_helper() {
    let ancestors = [
        process(
            600,
            "claude",
            Some("/private/opaque/claude/versions/2.1.269"),
        ),
        process(500, "zsh", Some("/bin/zsh")),
        process(400, "emacs", Some("/opt/homebrew/bin/emacs")),
    ];
    let arguments = arguments_by_process(&[
        (600, &["/private/opaque/claude/versions/2.1.269"]),
        (500, &["-zsh"]),
        (400, &["/opt/homebrew/bin/emacs", "--daemon"]),
    ]);

    assert_eq!(
        by_path_alone().client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn a_helper_is_the_agents_by_its_path_as_well_as_by_its_name() {
    let ancestors = [process(
        600,
        "claude",
        Some("/private/opaque/claude/versions/2.1.269"),
    )];
    let helper = |_: i32| {
        Some(words(&[
            "/private/opaque/claude/versions/2.1.269",
            "bg-spare",
            "--bg-spare",
            "/private/opaque/claim.sock",
        ]))
    };

    assert_eq!(
        by_path_alone().client_kind(&ancestors, &helper),
        Some(SessionClientKind::Background)
    );
}

#[test]
fn a_session_in_the_agents_own_pty_is_reported_as_background() {
    let ancestors = [
        process(500, "zsh", None),
        process(
            400,
            "claude",
            Some("/private/opaque/claude/versions/2.1.268"),
        ),
    ];
    let spare = |_: i32| {
        Some(words(&[
            "claude bg-spare",
            "--bg-spare",
            "/private/opaque/claim.sock",
        ]))
    };
    let plain = |_: i32| Some(words(&["claude"]));

    assert_eq!(
        by_path_alone().client_kind(&ancestors, &spare),
        Some(SessionClientKind::Background)
    );
    assert_eq!(
        by_path_alone().client_kind(&ancestors, &plain),
        Some(SessionClientKind::Cli)
    );
    assert_eq!(
        by_path_alone().client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli),
        "a kernel that will not say what the process was started with leaves the ordinary answer standing"
    );
}

#[test]
fn a_codex_hook_inside_a_claude_session_names_its_own_process_and_no_original() {
    let ancestors = [
        process(700, "codex", Some("/opt/homebrew/bin/codex")),
        process(600, "zsh", None),
        process(
            400,
            "2.1.282",
            Some("/private/opaque/claude/versions/2.1.282"),
        ),
    ];
    let claude_fork = words(&[
        "/private/opaque/claude/versions/2.1.282",
        "--session-id",
        "b95a16c1-0000",
        "--fork-session",
        "--resume",
        "ab007d7a-0000",
    ]);
    let no_record = |_: i32| None;
    let claude = process_rules(AgentSource::Claude, &no_record, PathSpelling::default());
    let codex = process_rules(AgentSource::Codex, &no_record, PathSpelling::default());

    assert_eq!(claude.agent_process_id(&ancestors, &|_| None), Some(400));
    assert_eq!(codex.agent_process_id(&ancestors, &|_| None), Some(700));
    assert_eq!(
        codex.forked_from_session_id(&claude_fork, "b95a16c1-0000"),
        None
    );
    assert_eq!(
        codex.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn a_headless_codex_run_names_its_own_process() {
    let ancestors = [
        process(800, "zsh", Some("/bin/zsh")),
        process(
            700,
            "codex",
            Some("/opt/homebrew/Caskroom/codex/0.153.4/bin/codex"),
        ),
        process(600, "zsh", None),
        process(
            400,
            "2.1.289",
            Some("/private/opaque/claude/versions/2.1.289"),
        ),
    ];

    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &|_| Some(vec![
            "codex".to_owned(),
            "exec".to_owned()
        ])),
        Some(700)
    );
}

#[test]
fn a_codex_thread_in_a_terminal_names_its_own_process() {
    let ancestors = [
        process(
            700,
            "codex",
            Some("/opt/homebrew/Caskroom/codex/0.161.0/bin/codex"),
        ),
        process(600, "zsh", Some("/bin/zsh")),
        process(
            500,
            "ghostty",
            Some("/Applications/Ghostty.app/Contents/MacOS/ghostty"),
        ),
    ];

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &|_| None),
        Some(700)
    );
}

#[test]
fn a_codex_thread_in_the_desktop_application_names_no_process() {
    let ancestors = [
        process(
            43_860,
            "codex",
            Some(
                "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
            ),
        ),
        process(
            43_643,
            "ChatGPT",
            Some("/Applications/ChatGPT.app/Contents/MacOS/ChatGPT"),
        ),
    ];

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &|_| None),
        None
    );
    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Desktop)
    );
}

const WINDOWS_CODEX: &str =
    r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\24dcc9f70415adc7\codex.exe";
const WINDOWS_CODEX_APP: &str =
    r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";

/// The chain of a hook in Codex Desktop, as Windows answers it. Measured on Codex Desktop
/// 26.1218.5643.0, Windows 10.0.22621: the `codex` that holds the threads is outside the package.
#[test]
fn a_codex_thread_in_the_windows_desktop_application_names_no_process() {
    let ancestors = [
        process(84_612, "codex", Some(WINDOWS_CODEX)),
        process(79_580, "ChatGPT", Some(WINDOWS_CODEX_APP)),
        process(83_768, "ChatGPT", Some(WINDOWS_CODEX_APP)),
        process(46_572, "explorer", Some(r"C:\Windows\explorer.exe")),
    ];

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &|_| None),
        None
    );
    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Desktop)
    );
}

/// The desktop application's own `codex` started in a terminal is a terminal's: the folder both
/// lie in says nothing of who runs them.
#[test]
fn the_same_codex_in_a_windows_terminal_is_the_terminals() {
    let ancestors = [
        process(700, "codex", Some(WINDOWS_CODEX)),
        process(600, "cmd", Some(r"C:\Windows\System32\cmd.exe")),
        process(
            500,
            "WindowsTerminal",
            Some(
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.25.3131.0_x64__8wekyb3d8bbwe\WindowsTerminal.exe",
            ),
        ),
    ];

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &|_| None),
        Some(700)
    );
    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &no_arguments),
        Some(SessionClientKind::Cli)
    );
}

#[test]
fn a_desktop_application_is_known_by_its_folder() {
    let codex = |path| CodexProcessRules.desktop_application(path);
    let rules = by_path_alone();
    let claude = |path| rules.desktop_application(path);

    assert_eq!(
        codex("/Applications/ChatGPT.app/Contents/MacOS/ChatGPT"),
        Some("ChatGPT.app")
    );
    assert_eq!(
        codex("/applications/codex.app/Contents/MacOS/Codex"),
        Some("Codex.app")
    );
    assert_eq!(
        claude("/Applications/Claude.app/Contents/MacOS/Claude"),
        Some("Claude.app")
    );
    assert_eq!(codex(WINDOWS_CODEX_APP), Some("ChatGPT"));
    // Another drive, version and architecture, and another case.
    assert_eq!(
        codex(r"d:\windowsapps\openai.codex_30.1.0.0_arm64__2p2nqsd0c76g0\app\chatgpt.exe"),
        Some("ChatGPT")
    );
    assert_eq!(
        claude(
            r"C:\Program Files\WindowsApps\Claude_19.39161.7.0_x64__pzs8sxrjxfjjc\app\claude.exe"
        ),
        Some("Claude")
    );
    for stranger in [
        WINDOWS_CODEX,
        r"C:\Program Files\WindowsApps\OpenAI.CodexTools_1.0.0.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__8wekyb3d8bbwe\app\ChatGPT.exe",
        r"C:\Tools\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0",
        r"C:\Program Files\WindowsApps",
        "",
    ] {
        assert_eq!(codex(stranger), None, "{stranger}");
        assert_eq!(claude(stranger), None, "{stranger}");
    }
}

fn parent_in(table: &[(i32, i32)]) -> impl Fn(i32) -> Option<i32> + '_ {
    move |process_id| {
        table
            .iter()
            .find(|(child, _)| *child == process_id)
            .map(|(_, parent)| *parent)
    }
}

#[test]
fn a_claude_the_app_started_is_not_a_session() {
    let parents = [(700, 42), (701, 1)];
    assert!(ClaudeProcessRules::is_started_by_this_process(
        700,
        parent_in(&parents),
        42
    ));
    assert!(!ClaudeProcessRules::is_started_by_this_process(
        701,
        parent_in(&parents),
        42
    ));
    assert!(!ClaudeProcessRules::is_started_by_this_process(
        702,
        parent_in(&parents),
        42
    ));
}

#[test]
fn a_claude_under_a_shim_the_app_started_is_not_a_session_either() {
    let parents = [(800, 799), (799, 42), (42, 1)];
    assert!(ClaudeProcessRules::is_started_by_this_process(
        800,
        parent_in(&parents),
        42
    ));
}

/// The desktop application's `codex app-server` holds many threads, and so does the background
/// server of the terminals; an `app-server` that is neither, the desktop's other `codex` processes
/// and any other program are no shared host. Claude never is: one `claude` process is one session.
#[test]
fn a_shared_host_says_whose_it_is() {
    let desktop = || {
        Some("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex".to_owned())
    };
    let daemon = || Some(CODEX_DAEMON.to_owned());
    let app_server = || Some(words(&["codex", "app-server"]));
    let managed = || Some(daemon_words());
    let exec_server = || Some(words(&["codex", "exec-server"]));
    // It runs beside the server from the same folder and holds no threads.
    let updater = || Some(words(&["codex", "app-server", "daemon", "pid-update-loop"]));
    let client = || Some(words(&["codex", "Tidy the notes"]));
    let unasked = || -> Option<String> { panic!("the name alone answers") };
    let no_path = || None;
    let no_words = || None;
    let alone = Vec::new;
    let codex = CodexProcessRules;
    let application = Some(SharedHostKind::Application);
    let server = Some(SharedHostKind::Server);

    assert_eq!(
        codex.shared_host("codex", &desktop, &alone, &app_server),
        application
    );
    assert_eq!(
        codex.shared_host("codex", &daemon, &alone, &managed),
        server
    );
    assert_eq!(
        codex.shared_host("codex", &desktop, &alone, &managed),
        application
    );
    assert_eq!(
        codex.shared_host("codex", &daemon, &alone, &app_server),
        None
    );
    assert_eq!(
        codex.shared_host("codex", &desktop, &alone, &exec_server),
        None
    );
    assert_eq!(codex.shared_host("codex", &daemon, &alone, &updater), None);
    assert_eq!(codex.shared_host("codex", &daemon, &alone, &client), None);
    assert_eq!(codex.shared_host("codex", &daemon, &alone, &no_words), None);
    assert_eq!(
        codex.shared_host("codex", &no_path, &alone, &app_server),
        None
    );
    assert_eq!(
        codex.shared_host("zsh", &unasked, &alone, &app_server),
        None
    );
    assert_eq!(
        by_path_alone().shared_host("claude", &desktop, &alone, &app_server),
        None
    );

    // On Windows the host is outside the package and the application's program is above it.
    let outside = || Some(WINDOWS_CODEX.to_owned());
    let under_the_app = || vec![WINDOWS_CODEX_APP.to_owned()];
    let under_a_shell = || vec![r"C:\Windows\System32\cmd.exe".to_owned()];
    assert_eq!(
        codex.shared_host("codex", &outside, &under_the_app, &app_server),
        application
    );
    assert_eq!(
        codex.shared_host("codex", &outside, &under_the_app, &exec_server),
        None
    );
    assert_eq!(
        codex.shared_host("codex", &outside, &under_a_shell, &app_server),
        None
    );
    assert_eq!(
        codex.shared_host("codex", &outside, &under_a_shell, &managed),
        server
    );
}

const CODEX_DAEMON: &str = "/Users/someone/.codex/packages/app-server-daemon/releases/0.179.0-aarch64-apple-darwin/bin/codex";

/// The words of the server, as measured on Codex 0.179.0.
fn daemon_words() -> Vec<String> {
    words(&[
        CODEX_DAEMON,
        "app-server",
        "--listen",
        "unix://",
        "--analytics-default-enabled",
        "--managed-daemon",
    ])
}

/// Measured on Codex 0.179.0, macOS 26.6.2: plain `codex` is a client, and its hooks are children
/// of a server with nothing above it but the system. The server is every terminal's.
#[test]
fn a_thread_in_the_shared_server_names_the_server_and_no_process_of_its_own() {
    let ancestors = [process(897, "codex", Some(CODEX_DAEMON))];
    let arguments = |process_id: i32| (process_id == 897).then(daemon_words);

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &arguments),
        None
    );
    assert_eq!(
        CodexProcessRules.shared_host_process_id(&ancestors, &arguments),
        Some(897)
    );
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &arguments),
        None,
        "ending a run would end the server"
    );
    assert_eq!(
        CodexProcessRules.client_kind(&ancestors, &arguments),
        Some(SessionClientKind::Cli)
    );
}

/// A server a client started may keep standing under it, as a parent's number does on Windows.
/// The client shows one of the server's threads, and nothing says which.
#[test]
fn a_client_above_the_shared_server_is_not_the_threads() {
    let ancestors = [
        process(800, "zsh", Some("/bin/zsh")),
        process(897, "codex", Some(CODEX_DAEMON)),
        process(700, "codex", Some("/opt/homebrew/bin/codex")),
        process(600, "zsh", Some("/bin/zsh")),
    ];
    let arguments = |process_id: i32| match process_id {
        897 => Some(daemon_words()),
        700 => Some(words(&["codex", "Tidy the notes"])),
        _ => None,
    };

    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &arguments),
        None
    );
    assert_eq!(
        CodexProcessRules.shared_host_process_id(&ancestors, &arguments),
        Some(897)
    );
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &arguments),
        None
    );
}

/// The client that started the server may have been typed in the desktop application's own
/// terminal: the threads of every other terminal are not the application's for that.
#[test]
fn the_desktop_application_above_the_shared_server_is_not_the_threads() {
    let mac_app = "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT";
    for application in [mac_app, WINDOWS_CODEX_APP] {
        let ancestors = [
            process(800, "zsh", Some("/bin/zsh")),
            process(897, "codex", Some(CODEX_DAEMON)),
            process(700, "codex", Some("/opt/homebrew/bin/codex")),
            process(600, "zsh", Some("/bin/zsh")),
            process(500, "ChatGPT", Some(application)),
        ];
        let arguments = |process_id: i32| match process_id {
            897 => Some(daemon_words()),
            700 => Some(words(&["codex", "Tidy the notes"])),
            _ => None,
        };
        let rules = CodexProcessRules;
        assert_eq!(rules.agent_process_id(&ancestors, &arguments), None);
        assert_eq!(
            rules.shared_host_process_id(&ancestors, &arguments),
            Some(897),
            "{application}"
        );
        assert_eq!(
            rules.client_kind(&ancestors, &arguments),
            Some(SessionClientKind::Cli),
            "{application}"
        );
        assert_eq!(
            rules.shared_host(
                "codex",
                &|| Some(CODEX_DAEMON.to_owned()),
                &|| vec![application.to_owned()],
                &|| Some(daemon_words()),
            ),
            Some(SharedHostKind::Server),
            "{application}"
        );
    }
}

/// A server without the mark of the background one is its starter's, as an IDE's extension's
/// would be: its threads name it, so that a click climbs to the starter's window. Not measured on
/// an extension. A run, whose process a click ends, names no server at all.
#[test]
fn a_server_some_program_started_for_itself_is_named_as_its_threads_process() {
    let ancestors = [
        process(
            700,
            "codex",
            Some("/Users/someone/.vscode/extensions/openai.chatgpt/bin/codex"),
        ),
        process(
            600,
            "Code Helper (Plugin)",
            Some(
                "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)",
            ),
        ),
    ];
    let arguments = |process_id: i32| {
        (process_id == 700).then(|| words(&["codex", "app-server", "--analytics-default-enabled"]))
    };
    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &arguments),
        Some(700)
    );
    assert_eq!(
        CodexProcessRules.shared_host_process_id(&ancestors, &arguments),
        None
    );
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &arguments),
        None
    );
}

/// `codex exec` typed by a thread's own command stands under the server, and is still the run.
#[test]
fn a_headless_run_under_the_shared_server_names_itself() {
    let ancestors = [
        process(950, "codex", Some("/opt/homebrew/bin/codex")),
        process(940, "zsh", Some("/bin/zsh")),
        process(897, "codex", Some(CODEX_DAEMON)),
    ];
    let arguments = |process_id: i32| match process_id {
        897 => Some(daemon_words()),
        950 => Some(words(&["codex", "exec", "go"])),
        _ => None,
    };
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &arguments),
        Some(950)
    );
    assert_eq!(
        CodexProcessRules.shared_host_process_id(&ancestors, &arguments),
        None
    );
}

/// Words the system will not give: a terminal's `codex` is still taken for the thread's own, and
/// a run names nothing, since its process is one a click ends.
#[test]
fn a_codex_whose_arguments_are_not_given_is_never_one_to_end() {
    let ancestors = [process(700, "codex", Some("/opt/homebrew/bin/codex"))];
    assert_eq!(
        CodexProcessRules.agent_process_id(&ancestors, &no_arguments),
        Some(700)
    );
    assert_eq!(
        CodexProcessRules.shared_host_process_id(&ancestors, &no_arguments),
        None
    );
    assert_eq!(
        CodexProcessRules.headless_run_process_id(&ancestors, &no_arguments),
        None
    );
}

#[test]
fn the_last_part_of_a_path_is_read_as_foundation_reads_it() {
    let windows = PathSpelling {
        backslash_separates: true,
        program_suffix: ".exe",
    };
    let unix = PathSpelling::default();
    assert_eq!(unix.last_component(""), "");
    assert_eq!(unix.last_component("/"), "/");
    assert_eq!(unix.last_component("//"), "/");
    assert_eq!(unix.last_component("/usr/bin/zsh/"), "zsh");
    assert_eq!(unix.last_component("zsh"), "zsh");
    assert_eq!(
        unix.last_component("C:\\Tools\\bash.exe"),
        "C:\\Tools\\bash.exe"
    );
    assert_eq!(windows.last_component("C:\\Tools\\bash.exe"), "bash.exe");
    assert_eq!(windows.last_component("C:\\Tools\\"), "Tools");
    assert_eq!(windows.last_component("\\\\"), "/");
}
