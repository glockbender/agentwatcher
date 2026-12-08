#[cfg(feature = "mcp-fixture")]
#[path = "support/programs.rs"]
mod programs;
#[cfg(any(windows, feature = "mcp-fixture"))]
mod support;

/// The CLI stops while Git prepares, and Git stops with it. The helper program stands in for Git
/// and for the parent, so the cases need the `mcp-fixture` feature that builds it. A request to
/// stop is a Unix signal here: on Windows a test cannot raise a console event without `unsafe`
/// (ADR-0031), and `process.rs` checks that path through the system module.
#[cfg(feature = "mcp-fixture")]
mod stopping {
    use super::programs::{self, Held};
    use super::support;
    use serde_json::json;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    fn eventually<T>(label: &str, mut read: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = read() {
                return value;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[derive(Clone, Copy)]
    enum Close {
        #[cfg(unix)]
        Signal,
        Output,
        Parent,
    }

    fn cancel_during_preparation(close: Close) {
        let root = support::TestDirectory::new("git-cli");
        let bin = programs::fake_git(root.path(), "hold");
        let preparing_git = Held::git(&bin);

        let binary = env!("CARGO_BIN_EXE_agent-watch-git");
        let args = json!({
            "repository": root.path(), "destination": "refs/heads/example", "delete": true
        });
        let mut command = if matches!(close, Close::Parent) {
            // The CLI shares its parent's output, which stays open beyond the parent's exit, so
            // only the loss of the parent can stop it.
            let mut parent = Command::new(programs::HELPER);
            parent.args(["parent", binary]);
            parent
        } else {
            Command::new(binary)
        };
        let mut caller = command
            .arg("push")
            .arg(args.to_string())
            .current_dir(root.path())
            .env_clear()
            .env("PATH", &bin)
            .env("HOME", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        preparing_git.started();
        let mut output = None;
        match close {
            #[cfg(unix)]
            Close::Signal => {
                use nix::sys::signal::{Signal, kill};
                use nix::unistd::Pid;
                let pid = Pid::from_raw(i32::try_from(caller.id()).unwrap());
                kill(pid, Signal::SIGTERM).unwrap();
            }
            Close::Output => drop(caller.stdout.take()),
            Close::Parent => {
                output = caller.stdout.take();
                caller.kill().unwrap();
            }
        }
        let status = eventually("caller exit", || caller.try_wait().unwrap());
        assert!(!status.success());
        preparing_git.gone();
        if let Some(mut output) = output {
            // The CLI is gone once nobody holds the output it shared with its parent. It answers
            // nobody: the one who asked is gone.
            let (done, ended) = mpsc::channel();
            thread::spawn(move || {
                let mut rest = Vec::new();
                let _ = done.send(output.read_to_end(&mut rest).map(|_| rest));
            });
            let rest = ended
                .recv_timeout(Duration::from_secs(15))
                .expect("the CLI outlived its parent")
                .unwrap();
            assert!(rest.is_empty(), "{}", String::from_utf8_lossy(&rest));
        }
    }

    #[cfg(unix)]
    #[test]
    fn cli_stops_on_signal() {
        cancel_during_preparation(Close::Signal);
    }

    #[test]
    fn cli_stops_when_output_reader_closes() {
        cancel_during_preparation(Close::Output);
    }

    #[test]
    fn cli_stops_when_parent_dies() {
        cancel_during_preparation(Close::Parent);
    }
}

#[cfg(not(feature = "mcp-fixture"))]
#[test]
fn production_binary_requires_an_explicit_command_and_never_serves_mcp() {
    for args in [vec![], vec!["--mcp-forms"], vec!["--client-forms"]] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr).unwrap().contains("Usage:"));
    }
}

/// A repository and a settings folder in a home of its own, and the hook run on events there as
/// the clients run it on Windows.
#[cfg(windows)]
struct WindowsHook {
    folder: support::TestDirectory,
    repository: std::path::PathBuf,
}

#[cfg(windows)]
impl WindowsHook {
    const BINARY: &str = env!("CARGO_BIN_EXE_agent-watch-git");

    fn new() -> Self {
        let folder = support::TestDirectory::new("git-hook");
        let repository = folder.path().join("repo");
        std::fs::create_dir_all(&repository).unwrap();
        let init = std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(init.status.success());
        let hook = Self { folder, repository };
        hook.table(true);
        hook
    }

    fn table(&self, enabled: bool) {
        let settings = self
            .folder
            .path()
            .join("Library/Application Support/AgentWatch");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(
            settings.join("git-branch-types.json"),
            format!(
                r#"{{"version":2,"enabled":{enabled},"global":{{"forcePush":[],"delete":[]}},"repositories":{{}}}}"#
            ),
        )
        .unwrap();
    }

    /// The reason the hook refuses `command` with, or `None` when it lets it through.
    fn decide(&self, args: &[&str], tool: &str, command: &str) -> Option<String> {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let event = serde_json::json!({
            "tool_name": tool,
            "tool_input": {"command": command},
            "cwd": self.repository,
        });
        let mut child = Command::new(Self::BINARY)
            .args(args)
            .env("HOME", self.folder.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{args:?}");
        if output.stdout.is_empty() {
            return None;
        }
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        Some(
            answer["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }
}

/// How each client's tool is run: Claude's Bash, Claude's PowerShell, Codex.
#[cfg(windows)]
const WINDOWS_TOOLS: [(&[&str], &str); 3] = [
    (&["hook"], "Bash"),
    (&["hook", "--host", "claude"], "PowerShell"),
    (&["hook", "--host", "codex"], "Bash"),
];

/// The hook on Windows, as the clients run it (step 1.7 of `docs/windows-plan.md`): it lets a
/// command that pushes nothing through, refuses a push with advice in the language the command
/// runs in, follows a switched-off table, and answers `--check`.
#[cfg(windows)]
#[test]
fn the_hook_reads_windows_commands_and_advises_each_shell() {
    let hook = WindowsHook::new();
    let pipe = "$OutputEncoding = [Text.Encoding]::UTF8; '<JSON object>' | & ";
    // The path is the one the system names the running executor by, whose separators Cargo's
    // name for it may spell otherwise.
    let plain = " push '<JSON object>' as a plain call";
    // Codex gets a plain call where the path stands without quotes (ADR-0038), else the pipe.
    let bare = !WindowsHook::BINARY.contains([' ', '\'']);
    let push = "git push --force origin main";
    for (args, tool) in WINDOWS_TOOLS {
        assert_eq!(
            hook.decide(args, tool, "git status"),
            None,
            "{args:?} {tool}"
        );
        let reason = hook
            .decide(args, tool, push)
            .expect("a force push is refused");
        let posix = tool == "Bash" && args.len() == 1;
        let codex = args.contains(&"codex") && bare;
        assert_eq!(reason.contains(pipe), !posix && !codex, "{reason}");
        assert_eq!(reason.contains(plain), codex, "{reason}");
        assert_eq!(reason.contains("reference call "), posix, "{reason}");
    }
    hook.table(false);
    assert_eq!(
        hook.decide(&["hook", "--host", "codex"], "Bash", push),
        None
    );
    let output = std::process::Command::new(WindowsHook::BINARY)
        .args(["hook", "--check"])
        .env("HOME", hook.folder.path())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "agent-watch-git-hook-ok"
    );
}

/// Git Bash finds the repository at `/c/…`. PowerShell, and Codex's reading in it, look in
/// `\c\…` on the current drive, where there is none, and refuse because they cannot read it.
#[cfg(windows)]
#[test]
fn only_git_bash_finds_a_repository_at_its_drive_path() {
    let hook = WindowsHook::new();
    let written = hook.repository.to_string_lossy().replace('\\', "/");
    let (drive, rest) = written.split_once(":/").unwrap();
    let command = format!(
        "cd /{}/{rest}; git push --force origin main",
        drive.to_ascii_lowercase()
    );
    for (args, tool) in WINDOWS_TOOLS {
        let found = tool == "Bash" && args.len() == 1;
        let reason = hook
            .decide(args, tool, &command)
            .expect("a force push is refused");
        assert_eq!(
            reason.contains("could not be read"),
            !found,
            "{args:?} {tool}: {reason}"
        );
    }
}

/// `push -` takes the request from standard input, past the byte order marks PowerShell writes
/// and its line end, and refuses what is not one request.
#[test]
fn a_push_request_comes_through_standard_input() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let push = |input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["push", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let parse_error = "Expected one JSON object containing valid push arguments.";
    // A relative repository is refused only once the request is read.
    let request = r#"{"repository":"relative","destination":"refs/heads/main","reason":"я"}"#;
    for input in [
        format!("{request}\r\n"),
        format!("\u{feff}{request}"),
        format!("\u{feff}\u{feff}{request}\r\n"),
    ] {
        let stderr = push(input.as_bytes());
        assert!(
            stderr.contains("repository must be an absolute path"),
            "{stderr}"
        );
    }
    for input in [&b""[..], b"push", b"{} {}", b"\xff\xfe{}"] {
        let stderr = push(input);
        assert!(
            stderr.contains(parse_error) || stderr.contains("not UTF-8"),
            "{stderr}"
        );
    }
}

/// The process numbers of `parent`'s children that run this executable: its windows.
#[cfg(windows)]
fn children(parent: u32) -> Vec<u32> {
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "(Get-CimInstance Win32_Process -Filter \"ParentProcessId={parent} AND Name='agent-watch-git.exe'\").ProcessId"
            ),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[cfg(windows)]
fn running(pid: u32) -> bool {
    let output = std::process::Command::new("tasklist.exe")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

#[cfg(windows)]
fn run_git(home: &std::path::Path, folder: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .current_dir(folder)
        .args(args)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A working copy in `root` whose remote holds `main` and `example`.
#[cfg(windows)]
fn repository_with_branch(root: &std::path::Path) -> std::path::PathBuf {
    let git = |folder: &std::path::Path, args: &[&str]| run_git(root, folder, args);
    git(
        root,
        &["init", "--bare", "--initial-branch", "main", "remote.git"],
    );
    git(root, &["init", "--initial-branch", "main", "work"]);
    let work = root.join("work");
    // A drive path reads as an SSH host to the push checks, so the remote is a `file` URL.
    let remote = format!("file:///{}", root.join("remote.git").display()).replace('\\', "/");
    git(&work, &["remote", "add", "origin", &remote]);
    git(
        &work,
        &[
            "-c",
            "user.name=Agent Watch",
            "-c",
            "user.email=agent-watch@example.invalid",
            "commit",
            "--allow-empty",
            "--message",
            "first",
        ],
    );
    git(
        &work,
        &[
            "push",
            "origin",
            "HEAD:refs/heads/main",
            "HEAD:refs/heads/example",
        ],
    );
    work
}
/// The confirmation window of a push on Windows, played for real: the case opens it twice on
/// this desktop. A window that is ended without an answer gives no consent, and a window whose
/// executor is ended goes with it (ADR-0031). It opens real windows, so it runs only when asked:
/// `cargo test --test cli -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "opens a real confirmation window on this desktop"]
fn a_window_without_an_answer_pushes_nothing_and_goes_with_its_executor() {
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let folder = support::TestDirectory::new("git-window");
    let root = folder.path();
    let work = repository_with_branch(root);
    let git = |folder: &Path, args: &[&str]| run_git(root, folder, args);

    let request = serde_json::json!({
        "repository": work, "destination": "refs/heads/example", "delete": true
    });
    let push = || {
        Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["push", &request.to_string()])
            .env("HOME", root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let window_of = |executor: u32| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(&window) = children(executor).first() {
                return window;
            }
            assert!(Instant::now() < deadline, "no window opened");
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    // The window is ended from outside: the push stops, and the remote keeps the branch.
    let executor = push();
    let window = window_of(executor.id());
    let ended = Command::new("taskkill.exe")
        .args(["/F", "/PID", &window.to_string()])
        .output()
        .unwrap();
    assert!(ended.status.success(), "{ended:?}");
    let output = executor.wait_with_output().unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["status"], "not_pushed", "{answer}");
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .starts_with("The confirmation window could not finish."),
        "{answer}"
    );

    // The executor is ended: its window goes with it.
    let mut executor = push();
    let window = window_of(executor.id());
    executor.kill().unwrap();
    executor.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(window) {
        assert!(
            Instant::now() < deadline,
            "the window outlived its executor"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        git(&work, &["ls-remote", "origin"]).contains("refs/heads/example"),
        "the branch was deleted"
    );
}

/// A person, not a program, presses each Windows confirmation window: no program can, since the
/// window takes only input from a device (ADR-0035) unless the rules file turned program input
/// on (ADR-0037), which these requests do not. Run it at the machine, not over a remote
/// desktop, and follow what it prints:
/// `cargo test --test cli -- --ignored --nocapture a_person_answers`.
#[cfg(windows)]
#[test]
#[ignore = "a person presses the windows it opens"]
fn a_person_answers_each_window_by_mouse_and_by_keyboard() {
    use serde_json::json;
    use std::process::{Command, Stdio};

    let risk = json!({
        "message": "Шаг 1 из 1: Удаление ветки\n\nУдалить ветку «feature-login»\nРепозиторий: example-app\n\nПроверка окна: Здесь ничего не удаляется.",
        "schema": {"properties": {"decision": {"oneOf": [
            {"const": "stop", "title": "Отменить всю операцию"},
            {"const": "continue", "title": "Удалить ветку"}
        ]}}}
    });
    let name = json!({
        "message": "Шаг 3 из 3: выполнить операцию\n\nПринудительно обновить ветку «main»\nРепозиторий: example-app\n\nПроверка окна: Здесь ничего не отправляется.",
        "schema": {"properties": {"repository_name": {"title": "Для выполнения введите: example-app"}}}
    });
    let accepted = json!({"action": "accept", "content": {"decision": "continue"}});
    let named = json!({"action": "accept", "content": {"repository_name": "example-app"}});
    let declined = json!({"action": "decline"});
    let cases = [
        ("Мышью нажмите «Удалить ветку».", &risk, &accepted),
        (
            "Клавиатурой: Tab до «Удалить ветку», затем пробел.",
            &risk,
            &accepted,
        ),
        ("Нажмите Escape.", &risk, &declined),
        (
            "Наберите example-app и нажмите мышью «Выполнить».",
            &name,
            &named,
        ),
        (
            "Наберите example-app, Tab до «Выполнить», затем Enter.",
            &name,
            &named,
        ),
        (
            "Вставьте имя через Ctrl+V (оно уже в буфере обмена) и нажмите мышью «Выполнить».",
            &name,
            &named,
        ),
    ];
    for (number, (how, request, expected)) in cases.into_iter().enumerate() {
        if how.contains("Ctrl+V") {
            let mut clip = Command::new("clip.exe")
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            std::io::Write::write_all(clip.stdin.as_mut().unwrap(), b"example-app").unwrap();
            drop(clip.stdin.take());
            clip.wait().unwrap();
        }
        eprintln!("\n{}. {how}", number + 1);
        // The person looks at the window, not at the terminal: the window says what to do.
        let mut request = request.clone();
        let message = request["message"].as_str().unwrap().to_owned();
        request["message"] = json!(message.replace(
            "Проверка окна:",
            &format!("Проверка {} из 6. {how}", number + 1)
        ));
        let output = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["--confirmation-window", &request.to_string()])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        // A debug build says which input it refused.
        let refused: Vec<_> = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| line.ends_with("refused") && !line.starts_with("input 0x200"))
            .map(str::to_owned)
            .collect();
        assert_eq!(
            &answer,
            expected,
            "case {}; refused input: {refused:?}",
            number + 1
        );
    }
}

/// Presses the permission button of the window of process `window` from a program, after
/// writing the repository name into its field when `write_name`.
///
/// UI Automation finds the controls by their identifiers, 100 the permission and 101 the
/// name field. From PowerShell 5.1 it offers no pattern on them, Invoke included (Measured on
/// Windows 10.0.22621), so the press is `BM_CLICK` and the name `WM_SETTEXT`, sent by
/// PowerShell: a test of this package has no `unsafe` (ADR-0031).
#[cfg(windows)]
fn press_from_a_program(window: u32, write_name: bool) {
    use std::process::{Command, Stdio};

    let write = if write_name {
        "[void][Probe.W]::SendMessageW((Find '101'), 0x000C, [IntPtr]::Zero, 'example-app')"
    } else {
        ""
    };
    let script = format!(
        r"$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -Namespace Probe -Name W -MemberDefinition @'
[DllImport(`user32.dll`)] public static extern System.IntPtr SendMessageW(System.IntPtr h, uint m, System.IntPtr w, System.IntPtr l);
[DllImport(`user32.dll`, CharSet = CharSet.Unicode)] public static extern System.IntPtr SendMessageW(System.IntPtr h, uint m, System.IntPtr w, string l);
'@
$A = [Windows.Automation.AutomationElement]
$c = New-Object Windows.Automation.PropertyCondition($A::ProcessIdProperty, [int]{window})
$w = $null; $end = (Get-Date).AddSeconds(30)
while (-not $w -and (Get-Date) -lt $end) {{
  $w = $A::RootElement.FindFirst([Windows.Automation.TreeScope]::Children, $c)
  if (-not $w) {{ Start-Sleep -Milliseconds 100 }}
}}
function Find($id) {{
  [IntPtr]$w.FindFirst([Windows.Automation.TreeScope]::Descendants,
    (New-Object Windows.Automation.PropertyCondition($A::AutomationIdProperty, $id))).Current.NativeWindowHandle
}}
{write}
[void][Probe.W]::SendMessageW((Find '100'), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
'pressed'"
    )
    .replace('`', "\"");
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("pressed"),
        "{output:?}"
    );
}

/// A program presses the permission button with a message to it: the window ignores the press,
/// unless the request carries the program input the rules file turned on (ADR-0037); then the
/// press accepts, with a name a program wrote into the field.
/// It opens real windows, so it runs only when asked:
/// `cargo test --test cli -- --ignored a_program_press`.
#[cfg(windows)]
#[test]
#[ignore = "opens real confirmation windows on this desktop"]
fn a_program_press_counts_only_where_the_rules_turn_program_input_on() {
    use serde_json::json;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let risk = json!({
        "message": "Шаг 1 из 1: Удаление ветки\n\nУдалить ветку «feature-login»\n\nПроверка окна: Здесь ничего не удаляется.",
        "schema": {"properties": {"decision": {"oneOf": [
            {"const": "stop", "title": "Отменить всю операцию"},
            {"const": "continue", "title": "Удалить ветку"}
        ]}}}
    });
    let name = json!({
        "message": "Шаг 1 из 1: выполнить операцию\n\nПринудительно обновить ветку «main»\n\nПроверка окна: Здесь ничего не отправляется.",
        "schema": {"properties": {"repository_name": {"title": "Для выполнения введите: example-app"}}}
    });
    let cases = [
        (&risk, false, false, None),
        (
            &risk,
            true,
            false,
            Some(json!({"action": "accept", "content": {"decision": "continue"}})),
        ),
        (&name, false, true, None),
        (
            &name,
            true,
            true,
            Some(json!({"action": "accept", "content": {"repository_name": "example-app"}})),
        ),
    ];
    for (number, (request, open, write_name, expected)) in cases.into_iter().enumerate() {
        let mut request = request.clone();
        if open {
            request["accepts_program_input"] = json!(true);
        }
        let mut window = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["--confirmation-window", &request.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        press_from_a_program(window.id(), write_name);
        // A press that counts ends the window at once; one that does not leaves it open.
        let deadline = Instant::now() + Duration::from_secs(if open { 10 } else { 2 });
        while window.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let still_open = window.try_wait().unwrap().is_none();
        if still_open {
            window.kill().unwrap();
        }
        let output = window.wait_with_output().unwrap();
        if let Some(expected) = expected {
            assert!(!still_open, "case {}: the press was ignored", number + 1);
            let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(answer, expected, "case {}", number + 1);
        } else {
            assert!(still_open, "case {}: the window ended", number + 1);
            assert!(output.stdout.is_empty(), "case {}", number + 1);
        }
    }
}

/// The setting goes the whole way a person sets it: from the rules file through the executor to
/// its window. A program presses the window of a branch delete; the branch goes only when the
/// rules file turned program input on (ADR-0037). It opens real windows, so it runs only when
/// asked: `cargo test --test cli -- --ignored program_input_from_the_rules_file`.
#[cfg(windows)]
#[test]
#[ignore = "opens real confirmation windows on this desktop"]
fn program_input_from_the_rules_file_lets_a_program_confirm_a_delete() {
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    for open in [false, true] {
        let folder = support::TestDirectory::new("git-window-program-input");
        let root = folder.path();
        let work = repository_with_branch(root);
        let git = |folder: &Path, args: &[&str]| run_git(root, folder, args);
        // An unpackaged executor reads the rules from under `HOME`.
        let rules = root.join("Library/Application Support/AgentWatch");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("git-branch-types.json"),
            serde_json::json!({
                "version": 2, "enabled": true,
                "global": {"forcePush": [], "delete": []}, "repositories": {},
                "windowAcceptsProgramInput": open
            })
            .to_string(),
        )
        .unwrap();
        let request = serde_json::json!({
            "repository": work, "destination": "refs/heads/example", "delete": true
        });
        let executor = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["push", &request.to_string()])
            .env("HOME", root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let window = loop {
            if let Some(&window) = children(executor.id()).first() {
                break window;
            }
            assert!(Instant::now() < deadline, "no window opened");
            std::thread::sleep(Duration::from_millis(100));
        };
        press_from_a_program(window, false);
        // A press that counts ends the window at once. One that does not leaves it open until it
        // is ended from outside, before anyone at this desktop could press it instead.
        let deadline = Instant::now() + Duration::from_secs(if open { 20 } else { 2 });
        while running(window) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ignored = running(window);
        if ignored {
            Command::new("taskkill.exe")
                .args(["/F", "/PID", &window.to_string()])
                .output()
                .unwrap();
        }
        assert_eq!(ignored, !open, "a program's press counted: {}", !ignored);
        let output = executor.wait_with_output().unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let expected = if open { "completed" } else { "not_pushed" };
        assert_eq!(answer["status"], expected, "{answer}");
        assert_eq!(
            git(&work, &["ls-remote", "origin"]).contains("refs/heads/example"),
            !open,
            "{answer}"
        );
    }
}
