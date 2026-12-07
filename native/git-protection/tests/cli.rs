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

/// Windows has no confirmation window until step 1.5 of `docs/windows-plan.md`: a push that needs
/// one stops there, and the remote keeps what it had.
#[cfg(windows)]
#[test]
fn a_push_that_needs_a_window_stops_where_there_is_none() {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let folder = support::TestDirectory::new("git-no-window");
    let root = folder.path();
    let git = |folder: &Path, args: &[&str]| {
        let output = Command::new("git")
            .current_dir(folder)
            .args(args)
            .env("HOME", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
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

    let request = serde_json::json!({
        "repository": work, "destination": "refs/heads/example", "delete": true
    });
    let output = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
        .args(["push", &request.to_string()])
        .env("HOME", root)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["status"], "not_pushed", "{answer}");
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .starts_with("The confirmation window could not finish."),
        "{answer}"
    );
    assert!(
        git(&work, &["ls-remote", "origin"]).contains("refs/heads/example"),
        "the branch was deleted"
    );
}
