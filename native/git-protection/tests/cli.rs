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

/// The hook refuses on Windows until step 1.4 of `docs/windows-plan.md` teaches it Windows
/// commands, and says so to `--check`: a switched-off table does not let a command through.
#[cfg(windows)]
#[test]
fn the_hook_refuses_on_windows_until_it_reads_windows_commands() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let binary = env!("CARGO_BIN_EXE_agent-watch-git");
    let folder = support::TestDirectory::new("git-hook");
    let home = folder.path();
    let settings = home.join("Library/Application Support/AgentWatch");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("git-branch-types.json"),
        r#"{"version":2,"enabled":false,"global":{"forcePush":[],"delete":[]},"repositories":{}}"#,
    )
    .unwrap();
    let event = serde_json::json!({
        "tool_input": {"command": "git.exe push --force origin main"},
        "cwd": home,
    });
    for args in [
        &["hook"][..],
        &["hook", "--host", "codex"],
        &["hook", "--host", "claude"],
    ] {
        let mut child = Command::new(binary)
            .args(args)
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The hook refuses before reading: a closed pipe is no failure here.
        let _ = child
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{args:?}");
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let decision = &answer["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "deny", "{args:?}");
        assert!(
            decision["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .contains("does not read Windows commands"),
            "{answer}"
        );
    }
    let output = Command::new(binary)
        .args(["hook", "--check"])
        .env("HOME", home)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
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
/// window takes only input from a device (ADR-0035). Run it at the machine, not over a remote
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
