#[cfg(unix)]
mod support;

// Unix only until step 1.3 of `docs/windows-plan.md`: the helper `git` is a shell script and the
// cases stop processes with Unix signals.
#[cfg(unix)]
mod unix {
    use super::support;
    use nix::errno::Errno;
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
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
        Signal,
        Output,
        Parent,
    }

    fn cancel_during_preparation(close: Close) {
        let root = support::TestDirectory::new("git-cli");
        let git = root.path().join("git");
        fs::write(
            &git,
            "#!/bin/sh\necho $$ > preparing.pid\nexec /bin/sleep 12\n",
        )
        .unwrap();
        fs::set_permissions(git, fs::Permissions::from_mode(0o700)).unwrap();

        let binary = env!("CARGO_BIN_EXE_agent-watch-git");
        let args = json!({
            "repository": root.path(), "destination": "refs/heads/example", "delete": true
        });
        let mut command = if matches!(close, Close::Parent) {
            // Keep the caller's output open beyond its exit, so only parent loss can stop the CLI.
            let mut parent = Command::new("/bin/sh");
            parent.args(["-c", r#""$@" & echo $! > cli.pid; wait"#, "test", binary]);
            parent
        } else {
            Command::new(binary)
        };
        let mut caller = command
            .arg("push")
            .arg(args.to_string())
            .current_dir(root.path())
            .env_clear()
            .env("PATH", root.path())
            .env("HOME", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let read_pid = |file: &str| {
            eventually(file, || {
                fs::read_to_string(root.path().join(file))
                    .ok()?
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .map(Pid::from_raw)
            })
        };
        let preparing_git = read_pid("preparing.pid");
        let caller_pid = Pid::from_raw(i32::try_from(caller.id()).unwrap());
        let cli_pid = if matches!(close, Close::Parent) {
            read_pid("cli.pid")
        } else {
            caller_pid
        };
        match close {
            Close::Signal => kill(caller_pid, Signal::SIGTERM).unwrap(),
            Close::Output => drop(caller.stdout.take()),
            Close::Parent => kill(caller_pid, Signal::SIGKILL).unwrap(),
        }
        let status = eventually("caller exit", || caller.try_wait().unwrap());
        assert!(!status.success());
        for pid in [preparing_git, cli_pid] {
            eventually("reaped process", || {
                (kill(pid, None) == Err(Errno::ESRCH)).then_some(())
            });
        }
    }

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
    let home = std::env::temp_dir().join(format!("aw-git-hook-{}", std::process::id()));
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
            .env("HOME", &home)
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
        .env("HOME", &home)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let _ = std::fs::remove_dir_all(home);
}

/// Windows has no confirmation window until step 1.5 of `docs/windows-plan.md`: a push that needs
/// one stops there, and the remote keeps what it had.
#[cfg(windows)]
#[test]
fn a_push_that_needs_a_window_stops_where_there_is_none() {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let root = std::env::temp_dir().join(format!("aw-git-no-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let git = |folder: &Path, args: &[&str]| {
        let output = Command::new("git")
            .current_dir(folder)
            .args(args)
            .env("HOME", &root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    git(
        &root,
        &["init", "--bare", "--initial-branch", "main", "remote.git"],
    );
    git(&root, &["init", "--initial-branch", "main", "work"]);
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
        .env("HOME", &root)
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
    let _ = std::fs::remove_dir_all(root);
}
