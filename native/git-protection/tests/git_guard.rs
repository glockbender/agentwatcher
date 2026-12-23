//! The hook as each system installs it. On macOS that is `git-guard.sh` from the bundle in front
//! of the executable; on Windows the executable itself, as the hook command of step 1.7 of
//! `docs/research/windows-port-stages.md` calls it: `<executable> hook [--host codex]`.

mod support;

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use support::TestDirectory;

struct Bundle {
    root: TestDirectory,
    #[cfg(unix)]
    hook: PathBuf,
    cli: PathBuf,
}

impl Bundle {
    #[cfg(unix)]
    fn new() -> Self {
        let root = TestDirectory::new("guard");
        let contents = root.path().join("Example Application.app/Contents");
        let hook = contents.join("Resources/GitProtection/hooks/git-guard.sh");
        let cli = contents.join("MacOS/AgentWatchGit");
        for dest in [&hook, &cli] {
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        }
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../Resources/GitProtection/hooks/git-guard.sh"),
            &hook,
        )
        .unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_agent-watch-git"), &cli).unwrap();
        Self { root, hook, cli }
    }

    /// The executable in a folder of its own whose path has no space, as the Codex advice
    /// needs (ADR-0038).
    #[cfg(windows)]
    fn new() -> Self {
        Self::in_folder("bin")
    }

    #[cfg(windows)]
    fn in_folder(name: &str) -> Self {
        let root = TestDirectory::new("guard");
        // GitHub's runner names its temporary folder in 8.3 form, `C:\Users\RUNNER~1\…`, which Git
        // Bash gets quoted. `canonicalize` gives the long names, in the form `\\?\C:\…`.
        let resolved = root.path().canonicalize().unwrap();
        let text = resolved.to_str().unwrap();
        let cli = Path::new(text.strip_prefix(r"\\?\").unwrap_or(text))
            .join(name)
            .join("agent-watch-git.exe");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_agent-watch-git"), &cli).unwrap();
        Self { root, cli }
    }

    #[cfg(unix)]
    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.current_dir(self.root.path()).env_clear().envs([
            ("HOME", self.root.path().to_str().unwrap()),
            ("PATH", "/usr/bin:/bin"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ALLOW_PROTOCOL", "file"),
            ("AGENT_WATCH_HOOK_SECONDS", HOOK_SECONDS),
        ]);
        cmd
    }

    /// The same clean environment on Windows: the folder of the machine's Git and the system
    /// folder on `PATH`, and the system root, without which Windows programs fail to start.
    #[cfg(windows)]
    fn command(&self, program: &str) -> Command {
        let root = std::env::var("SystemRoot").unwrap();
        let path = std::env::join_paths([
            git().parent().unwrap().to_owned(),
            Path::new(&root).join("System32"),
        ])
        .unwrap();
        let program = if program == "git" {
            git()
        } else {
            program.into()
        };
        let mut cmd = Command::new(program);
        cmd.current_dir(self.root.path()).env_clear().envs([
            ("HOME", self.root.path().as_os_str()),
            ("USERPROFILE", self.root.path().as_os_str()),
            ("PATH", path.as_os_str()),
            ("SystemRoot", root.as_ref()),
            ("GIT_CONFIG_NOSYSTEM", "1".as_ref()),
            ("GIT_CONFIG_GLOBAL", "NUL".as_ref()),
            ("GIT_ALLOW_PROTOCOL", "file".as_ref()),
            ("AGENT_WATCH_HOOK_SECONDS", HOOK_SECONDS.as_ref()),
        ]);
        cmd
    }

    fn repo(&self, name: &str) -> PathBuf {
        let path = self.root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        self.git(&path, &["init", "--template=", "-b", "main"]);
        self.git(&path, &["commit", "--allow-empty", "-m", "Fixture"]);
        path
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        let output = self
            .command("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn spawn(&self, args: &[&str]) -> Child {
        self.hook_command(args).spawn().unwrap()
    }

    fn hook_command(&self, args: &[&str]) -> Command {
        #[cfg(unix)]
        let mut command = self.command("/bin/bash");
        #[cfg(unix)]
        command.arg(&self.hook);
        #[cfg(windows)]
        let mut command = self.command(self.cli.to_str().unwrap());
        #[cfg(windows)]
        command.arg("hook");
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn invoke(&self, host: &str, payload: &str) -> String {
        let args = if host == "codex" {
            &["--host", "codex"][..]
        } else {
            &[]
        };
        // Both clients name their shell tool `Bash`. On Windows a tool the event does not name
        // is read both as POSIX and as PowerShell, which no client sends (ADR-0033).
        let named;
        let payload = match serde_json::from_str::<Value>(payload) {
            Ok(Value::Object(mut event)) if cfg!(windows) && !event.contains_key("tool_name") => {
                event.insert("tool_name".into(), "Bash".into());
                named = Value::Object(event).to_string();
                &named
            }
            _ => payload,
        };
        let mut child = self.spawn(args);
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        let output = finish(child);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

/// The budget the tests give the hook for one command. Its own six seconds are enough on an
/// idle machine, but Git can miss them under load, and a missed proof keeps the check.
const HOOK_SECONDS: &str = "60";

fn finish(mut child: Child) -> Output {
    // The hook has `HOOK_SECONDS`, or its own six where a test removes the variable, starting
    // after the system launches the binary.
    let deadline = Instant::now() + Duration::from_secs(90);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Git hook timed out");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    child.wait_with_output().unwrap()
}

/// Runs `check` on every item, on four threads: each call starts the hook and Git, which on
/// Windows takes most of a second.
fn on_threads<T: Sync>(items: &[T], check: impl Fn(&T) + Sync) {
    std::thread::scope(|scope| {
        for chunk in items.chunks(items.len().div_ceil(4).max(1)) {
            let check = &check;
            scope.spawn(move || chunk.iter().for_each(check));
        }
    });
}

/// The machine's `git.exe`, first on the test's own `PATH`.
#[cfg(windows)]
fn git() -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|folder| folder.join("git.exe"))
        .find(|path| path.is_file())
        .expect("git.exe on PATH")
}

/// A path as a POSIX command writes it: with `/`, since Git Bash would read `\` as an escape.
fn spelled(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

fn denial(output: &str) -> String {
    let parsed: Value = serde_json::from_str(output).unwrap();
    let verdict = &parsed["hookSpecificOutput"];
    assert_eq!(verdict["hookEventName"], "PreToolUse");
    assert_eq!(verdict["permissionDecision"], "deny");
    verdict["permissionDecisionReason"].as_str().unwrap().into()
}

#[test]
fn both_hook_hosts_preserve_shell_decisions() {
    shell_decisions(include_str!("fixtures/guard-decisions.json"), None);
}

/// Claude Code's PowerShell tool; ADR-0033.
#[test]
fn both_hook_hosts_decide_powershell_commands() {
    shell_decisions(
        include_str!("fixtures/guard-decisions-powershell.json"),
        Some("PowerShell"),
    );
}

fn shell_decisions(fixture: &str, tool: Option<&str>) {
    let bundle = Bundle::new();
    let main = bundle.repo("main");
    let feature = bundle.repo("feat");
    bundle.git(&feature, &["switch", "-c", "feature-x"]);
    bundle.git(&feature, &["tag", "local-tag"]);
    for branch in ["widget-row-redesign", "old-feature", "feature-x"] {
        bundle.git(
            &feature,
            &[
                "update-ref",
                &format!("refs/remotes/origin/{branch}"),
                "HEAD",
            ],
        );
    }
    let cases: Vec<(String, String, String)> = serde_json::from_str(fixture).unwrap();
    if tool.is_none() {
        for command in CODEX_ON_WINDOWS_REFUSES {
            assert!(
                cases
                    .iter()
                    .any(|(want, row, _)| want == "allow" && row == command),
                "no row that allows {command:?}"
            );
        }
    }
    let mut jobs = Vec::new();
    for (want, row, folder) in &cases {
        let command = row
            .replace("{feat}", &spelled(&feature))
            .replace("{main}", &spelled(&main));
        let cwd = match folder.as_str() {
            "main" => &main,
            "feat" => &feature,
            _ => panic!("unknown fixture {folder}"),
        };
        for (host, input) in [
            ("claude", json!({"command": command})),
            ("codex", json!({"cmd": command})),
        ] {
            let mut payload = json!({"cwd": cwd, "tool_input": input});
            if let Some(tool) = tool {
                payload["tool_name"] = tool.into();
            }
            let refused = cfg!(windows)
                && host == "codex"
                && tool.is_none()
                && CODEX_ON_WINDOWS_REFUSES.contains(&row.as_str());
            let want = if refused { "deny" } else { want.as_str() };
            jobs.push((host, want, command.clone(), payload.to_string()));
        }
    }
    let failures = std::sync::Mutex::new(Vec::new());
    on_threads(&jobs, |(host, want, command, payload)| {
        let result = bundle.invoke(host, payload);
        match (*want, result.is_empty()) {
            ("allow", true) => {}
            ("deny", false) => {
                denial(&result);
            }
            _ => failures.lock().unwrap().push(format!(
                "{host} expected {want}: {command:?}, got {result:?}"
            )),
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Rows the POSIX reading lets through that Codex on Windows refuses: it reads a command both as
/// a POSIX shell and as PowerShell, and the PowerShell reading cannot follow these
/// (ADR-0033, "Чем за это платим").
const CODEX_ON_WINDOWS_REFUSES: [&str; 4] = [
    "git commit -q -F - <<'MSG'\nmain carried both; see --force\nMSG\ngit push origin feature-x",
    "(cd {main} && git fetch); git push",
    "cd $D; cd {feat} && git push",
    "cd -P {feat} && git push",
];

#[test]
fn both_hosts_check_configured_push_routing() {
    let bundle = Bundle::new();
    let repo = bundle.repo("feat");
    bundle.git(&repo, &["switch", "-c", "feature-x"]);
    bundle.git(
        &repo,
        &["config", "remote.example.push", "HEAD:refs/heads/main"],
    );
    bundle.git(&repo, &["config", "remote.backup.mirror", "true"]);

    for host in ["claude", "codex"] {
        let check = |command: &str| {
            bundle.invoke(
                host,
                &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
            )
        };
        for command in [
            "git push",
            "git push example",
            "git push --repo=example",
            "git push example feature-x",
            "git push --repo=origin example",
        ] {
            assert!(denial(&check(command)).contains("depends on Git configuration"));
        }
        assert!(denial(&check("git push backup")).contains("mirror push"));
        assert!(
            denial(&check("git -c push.default=upstream push origin")).contains("push routing")
        );
        assert!(check("git push example HEAD:refs/heads/feature-x").is_empty());
        assert!(check("git push --dry-run backup").is_empty());
        assert!(
            denial(&check("git push origin --delete refs/heads/topic"))
                .contains("deletes branch 'topic'")
        );
        assert!(
            denial(&check("git push origin --delete refs/tags/v1")).contains("deletes tag 'v1'")
        );
    }

    bundle.git(&repo, &["config", "push.default", "upstream"]);
    let result = bundle.invoke(
        "codex",
        &json!({
            "cwd": repo,
            "tool_input": {"command": "git push origin feature-x"}
        })
        .to_string(),
    );
    assert!(denial(&result).contains("depends on Git configuration"));
}

#[test]
fn both_hosts_deny_implicit_push_without_a_known_branch() {
    let bundle = Bundle::new();
    let payload = json!({
        "cwd": bundle.root.path(),
        "tool_input": {"command": "git push"}
    });
    for host in ["claude", "codex"] {
        let reason = denial(&bundle.invoke(host, &payload.to_string()));
        assert!(reason.contains("current branch could not be determined"));
    }
}

#[test]
fn both_hosts_direct_deletion_to_the_installed_cli() {
    let bundle = Bundle::new();
    for host in ["claude", "codex"] {
        let output = bundle.invoke(
            host,
            r#"{"tool_input":{"command":"git push origin --delete topic"}}"#,
        );
        let reason = denial(&output);
        #[cfg(unix)]
        let call = format!("'{}' push", bundle.cli.canonicalize().unwrap().display());
        // Git Bash reads the path with `/`; Codex runs it bare, as its rule names it (ADR-0038).
        #[cfg(windows)]
        let call = match host {
            "codex" => format!("run {} push", bundle.cli.display()),
            _ => format!(
                "call {} push",
                bundle.cli.to_str().unwrap().replace('\\', "/")
            ),
        };
        assert!(reason.contains(&call), "{reason}");
        assert!(reason.contains("delete to true"), "{reason}");
        assert!(
            bundle
                .invoke(host, r#"{"tool_input":{"command":"git branch topic"}}"#)
                .is_empty()
        );
        denial(&bundle.invoke(host, "invalid"));
    }
}

/// The path in the advice has to be the one in Codex's rule, letter for letter. The app writes a
/// short name into both where the long one needs quotes, and the hook has to print it as started.
#[cfg(windows)]
#[test]
fn codex_is_told_the_short_name_the_hook_was_started_by() {
    let command = r#"{"tool_input":{"command":"git push --force origin topic"}}"#;
    let short = Bundle::in_folder("12A0~1");
    let reason = denial(&short.invoke("codex", command));
    assert!(
        reason.contains(&format!("run {} push '", short.cli.display())),
        "{reason}"
    );
    let quoted = Bundle::in_folder("Иван Петров");
    let reason = denial(&quoted.invoke("codex", command));
    assert!(
        reason.contains(&format!("| & '{}' push - ", quoted.cli.display())),
        "{reason}"
    );
}

#[test]
fn codex_command_workdir_overrides_session_cwd() {
    let bundle = Bundle::new();
    let main = bundle.repo("main");
    let feature = bundle.repo("feat");
    bundle.git(&feature, &["switch", "-c", "feature"]);
    denial(&bundle.invoke(
        "codex",
        &json!({"cwd": feature, "tool_input":{"cmd":"git push", "workdir": main}}).to_string(),
    ));
}

#[test]
fn incomplete_event_is_denied_before_the_client_timeout() {
    let bundle = Bundle::new();
    // The hook's own budget, the one the installed hook runs on.
    let mut command = bundle.hook_command(&[]);
    command.env_remove("AGENT_WATCH_HOOK_SECONDS");
    let started = Instant::now();
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"{").unwrap();
    let output = finish(child);
    drop(input);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );

    assert!(output.status.success());
    let reason = denial(std::str::from_utf8(&output.stdout).unwrap());
    assert!(reason.contains("hook deadline"), "{reason}");
}

/// Unix only: the request to stop is a signal. On Windows the console event does the same, and
/// `the_caller_is_gone_on_a_request_to_stop` in `process.rs` checks that path.
#[cfg(unix)]
#[test]
fn cancelling_the_hook_reaps_its_git_query() {
    use nix::errno::Errno;
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    use std::os::unix::fs::PermissionsExt;

    let bundle = Bundle::new();
    let marker = bundle.root.path().join("git-query.pid");
    let inspector = bundle.root.path().join("git");
    std::fs::write(
        &inspector,
        "#!/bin/sh\nprintf '%s\\n' \"$$\" > \"$AW_TEST_GIT_PID_FILE\"\nexec /bin/sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&inspector, std::fs::Permissions::from_mode(0o700)).unwrap();

    let mut child = bundle
        .command(bundle.cli.to_str().unwrap())
        .arg("hook")
        .env("PATH", bundle.root.path())
        .env("AW_TEST_GIT_PID_FILE", &marker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"tool_input":{"command":"git push"}}"#)
        .unwrap();
    // Starting an ad-hoc-signed fixture can wait behind other tests. The tests give the hook
    // `HOOK_SECONDS`, longer than the fake query's thirty, so only the request to stop ends it.
    let deadline = Instant::now() + Duration::from_secs(20);
    let query = loop {
        if let Some(pid) = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            break Pid::from_raw(pid);
        }
        if child.try_wait().unwrap().is_some() {
            let output = child.wait_with_output().unwrap();
            panic!(
                "Git inspection did not start: {} ({})",
                String::from_utf8_lossy(&output.stdout),
                output.status
            );
        }
        if Instant::now() >= deadline {
            let _ = kill(
                Pid::from_raw(i32::try_from(child.id()).unwrap()),
                Signal::SIGTERM,
            );
            let _ = finish(child);
            panic!("Git inspection did not start within 20 seconds");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    kill(
        Pid::from_raw(i32::try_from(child.id()).unwrap()),
        Signal::SIGTERM,
    )
    .unwrap();
    let stopped = Instant::now();
    let output = finish(child);
    let reason = denial(std::str::from_utf8(&output.stdout).unwrap());
    assert!(!reason.contains("hook deadline"), "{reason}");
    assert!(
        stopped.elapsed() < Duration::from_secs(10),
        "{:?}",
        stopped.elapsed()
    );
    assert_eq!(kill(query, None), Err(Errno::ESRCH));
}

/// Unix only: `--check` belongs to `git-guard.sh`; Windows runs the executable without a script.
#[cfg(unix)]
#[test]
fn installation_check_returns_with_stdin_open_and_rejects_missing_cli() {
    let bundle = Bundle::new();
    let checked = finish(bundle.spawn(&["--check"]));
    assert!(checked.status.success());
    assert_eq!(checked.stdout, b"agent-watch-git-hook-ok\n");
    assert!(checked.stderr.is_empty());
    std::fs::rename(&bundle.cli, bundle.cli.with_extension("missing")).unwrap();
    let missing = finish(bundle.spawn(&["--check"]));
    assert!(!missing.status.success());
    assert!(!missing.stderr.is_empty());
    for host in ["claude", "codex"] {
        denial(&bundle.invoke(
            host,
            r#"{"tool_input":{"command":"git push origin --delete topic"}}"#,
        ));
    }
}

impl Bundle {
    fn branch_types(&self, text: &str) {
        let path = self
            .root
            .path()
            .join("Library/Application Support/AgentWatch/git-branch-types.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A working copy with a local destination whose default branch is `trunk`, fetched so
    /// that every remote branch is known locally.
    fn repo_with_remote(&self) -> PathBuf {
        let repo = self.repo("typed");
        let remote = self.root.path().join("destination.git");
        let remote_path = remote.to_str().unwrap();
        self.git(&repo, &["init", "--bare", "--template=", remote_path]);
        self.git(&repo, &["remote", "add", "origin", remote_path]);
        for branch in [
            "trunk",
            "agent/x",
            "agent/old",
            "agent/tagged",
            "agent/kept",
            "locked/x",
            "feature/y",
        ] {
            self.git(
                &repo,
                &["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")],
            );
        }
        self.git(
            &repo,
            &[
                "--git-dir",
                remote_path,
                "symbolic-ref",
                "HEAD",
                "refs/heads/trunk",
            ],
        );
        self.git(&repo, &["fetch", "-q", "origin"]);
        self.git(&repo, &["branch", "trunk"]);
        self.git(&repo, &["branch", "heads/trunk"]);
        // A branch named like a tag the remote has, and a remote defined outside the config.
        self.git(&repo, &["push", "-q", "origin", "HEAD:refs/tags/v1"]);
        self.git(&repo, &["branch", "v1"]);
        // A remote whose URL list is cleared, a ref named `@`, and a remote tag whose name
        // ends like a branch.
        self.git(&repo, &["config", "remote.empty.url", ""]);
        self.git(&repo, &["symbolic-ref", "refs/heads/@", "refs/heads/main"]);
        self.git(
            &repo,
            &[
                "push",
                "-q",
                "origin",
                "HEAD:refs/tags/refs/heads/agent/shadowed",
            ],
        );
        std::fs::create_dir_all(repo.join(".git/branches")).unwrap();
        std::fs::write(
            repo.join(".git/branches/legacy"),
            format!("{remote_path}#main\n"),
        )
        .unwrap();
        std::fs::write(
            repo.join(".git/branches/empty"),
            format!("{remote_path}#main\n"),
        )
        .unwrap();
        self.git(&repo, &["branch", "locked/x"]);
        self.git(&repo, &["switch", "-q", "-c", "agent/x"]);
        self.git(&repo, &["tag", "agent/tagged"]);
        self.git(
            &repo,
            &[
                "config",
                "--add",
                "mothership.protectedBranch",
                "agent/kept",
            ],
        );
        repo
    }
}

const HOOK_TYPES: &str = r#"{"version":1,"types":[
    {"name":"Drafts","patterns":["agent/*","heads/*","v*","trunk","main","M*"],"level":"none"},
    {"name":"Locked","patterns":["locked/*"],"level":"forbid"},
    {"name":"Features","patterns":["feature/*"],"level":"click"}]}"#;

#[test]
fn branch_types_decide_force_pushes_and_deletions_in_the_hook() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    bundle.branch_types(HOOK_TYPES);
    let allowed = [
        "git push -f origin agent/x",
        "git push --force-with-lease",
        "git push -f",
        "git push origin +agent/x",
        "git push -f origin HEAD",
        "git push -f origin HEAD:refs/heads/agent/new",
        "git push origin --delete refs/heads/agent/old",
        "git push origin :refs/heads/agent/old",
        "git push -u --force-with-lease=agent/x origin agent/x",
    ];
    let checked = [
        // The floor: main, the remote's default branch and a project rule keep the window.
        ("git push -f origin HEAD:refs/heads/main", "force push"),
        // `M*` lets `Main` go, but a disk that ignores case keeps it in main's file.
        ("git push -f origin HEAD:refs/heads/Main", "force push"),
        ("git push -f origin HEAD:refs/heads/trunk", "force push"),
        ("git push -f origin trunk", "force push"),
        (
            "git push origin --delete refs/heads/trunk",
            "deletes branch 'trunk'",
        ),
        (
            "git push origin --delete refs/heads/agent/kept",
            "deletes branch 'kept'",
        ),
        // A short <dst> is matched against the remote's refs, where it can be a tag or another
        // branch, so only refs/heads/ goes without a window.
        (
            "git push origin --delete agent/old",
            "deletes branch 'agent/old'",
        ),
        ("git push origin :agent/old", "deletes branch 'agent/old'"),
        ("git push -f origin HEAD:agent/old", "force push"),
        ("git push origin --delete tags/agent/tagged", "deletes"),
        ("git push -f origin HEAD:heads/trunk", "force push"),
        // A local name must resolve to its own refs/heads/ ref.
        ("git push -f origin heads/trunk", "force push"),
        // What the hook reads must be what the push sees: one plain `git push`, nothing else.
        ("git push -f origin agent/x 2>&1 | tail -3", "force push"),
        (
            "git checkout -b agent/t; git push -f origin HEAD",
            "force push",
        ),
        (
            "echo 'ref: refs/heads/main' > .git/HEAD; git push -f origin HEAD",
            "force push",
        ),
        ("true && git push -f origin agent/x", "force push"),
        ("bash -c 'git push -f origin agent/x'", "force push"),
        ("git push -f origin v1:v1", "force push"),
        ("git push -f origin agent/x:agent/x", "force push"),
        (
            "git push -f origin HEAD <<EOF\n$(git symbolic-ref HEAD refs/heads/main)\nEOF",
            "force push",
        ),
        (
            "git push -f origin HEAD 2>${x:-$(git symbolic-ref HEAD refs/heads/main)}/dev/null",
            "force push",
        ),
        (
            "git push -f --force-with-lease=${x#$(git symbolic-ref HEAD refs/heads/main)} origin HEAD",
            "force push",
        ),
        ("git push -f origin 'agent/x'", "force push"),
        ("git push -f legacy", "force push"),
        ("git push -f empty", "force push"),
        ("git push -f origin @", "force push"),
        (
            "git push -f origin HEAD:refs/heads/agent/shadowed",
            "force push",
        ),
        ("X=1 git push -f origin agent/x", "force push"),
        ("git -C . push -f origin agent/x", "force push"),
        ("git push --mirror origin", "force push"),
        ("git push -f --tags origin agent/x", "force push"),
        (
            "git push -f --recurse-submodules=on-demand origin agent/x",
            "force push",
        ),
        (
            "git push -f --receive-pack=git-receive-pack origin agent/x",
            "force push",
        ),
        // Other types and other risks keep today's checks.
        ("git push -f origin HEAD:refs/heads/feature/y", "force push"),
        (
            "git push -f origin agent/x HEAD:refs/heads/feature/y",
            "force push",
        ),
        ("git push -f --all origin", "--all"),
        ("git push -f origin 'agent/*'", "matching branches"),
        ("git push -f --prune origin agent/x", "--prune"),
        ("git -c push.default=matching push -f", "push routing"),
        ("git push -f /elsewhere agent/x", "force push"),
    ];
    for host in ["claude", "codex"] {
        let check = |command: &str| {
            bundle.invoke(
                host,
                &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
            )
        };
        on_threads(&allowed, |command| {
            assert_eq!(check(command), "", "{host} should allow {command}");
        });
        on_threads(&checked, |(command, risk)| {
            let output = check(command);
            assert!(!output.is_empty(), "{host} should deny {command}");
            let reason = denial(&output);
            assert!(reason.contains(risk), "{host} {command}: {reason}");
            assert!(reason.contains("push '<JSON object>'"), "{reason}");
            assert!(!reason.contains("forbidden"), "{reason}");
        });
        for (command, refusal) in [
            (
                "git push origin --delete refs/heads/locked/x",
                "deleting branch 'locked/x'",
            ),
            (
                "git push -f origin HEAD:refs/heads/locked/x",
                "force push to 'locked/x'",
            ),
            (
                "git push -f origin locked/x 2>&1 | tail -3",
                "force push to 'locked/x'",
            ),
        ] {
            let reason = denial(&check(command));
            assert!(reason.contains(refusal), "{reason}");
            assert!(
                reason.contains("forbidden by branch rule 'Locked'"),
                "{reason}"
            );
            assert!(reason.contains("run it in a terminal"), "{reason}");
            assert!(!reason.contains("push '<JSON object>'"), "{reason}");
        }
        // A short name may not be the branch: the executor decides it with the exact ref.
        assert!(!denial(&check("git push origin --delete locked/x")).contains("forbidden"));
        let both = denial(&check(
            "git push -f origin HEAD:refs/heads/locked/x HEAD:refs/heads/feature/y",
        ));
        assert!(both.contains("forbidden by branch rule 'Locked'"), "{both}");
        assert!(
            both.contains("force push. For one intended reference"),
            "{both}"
        );
    }
}

#[test]
fn a_push_that_recurses_into_submodules_keeps_its_window() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    bundle.branch_types(HOOK_TYPES);
    let check = || {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": "git push -f origin agent/x"}})
                .to_string(),
        )
    };
    assert_eq!(check(), "");
    for key in ["submodule.recurse", "push.recurseSubmodules"] {
        bundle.git(&repo, &["config", key, "on-demand"]);
        assert!(denial(&check()).contains("force push"), "{key}");
        bundle.git(&repo, &["config", "--unset", key]);
    }
}

#[test]
fn without_a_readable_table_the_hook_checks_as_before() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    for table in [
        None,
        Some("{"),
        Some(&HOOK_TYPES.replace("\"none\"", "\"sometimes\"")[..]),
    ] {
        if let Some(table) = table {
            bundle.branch_types(table);
        }
        for command in [
            "git push -f origin agent/x",
            "git push origin --delete agent/old",
            "git push origin --delete locked/x",
        ] {
            let reason = denial(&bundle.invoke(
                "claude",
                &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
            ));
            assert!(
                reason.contains("push '<JSON object>'"),
                "{command}: {reason}"
            );
        }
    }
}

#[test]
fn disabling_and_enabling_applies_to_both_clients_without_reinstalling() {
    let bundle = Bundle::new();
    let repo = bundle.repo("switch");
    let payload = json!({
        "cwd": repo,
        "tool_input": { "command": "git push origin --delete refs/heads/main" },
    })
    .to_string();
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-v2.json")).unwrap();
    for (enabled, has_denial) in [(true, true), (false, false), (true, true)] {
        rules["enabled"] = json!(enabled);
        bundle.branch_types(&rules.to_string());
        for host in ["claude", "codex"] {
            assert_eq!(!bundle.invoke(host, &payload).is_empty(), has_denial);
        }
    }
    // An invalid file carrying a false flag cannot silently turn protection off.
    rules["enabled"] = json!(false);
    rules["global"]["delete"][0]["level"] = json!("unknown");
    bundle.branch_types(&rules.to_string());
    for host in ["claude", "codex"] {
        denial(&bundle.invoke(host, &payload));
    }
}

#[test]
fn edited_defaults_apply_independently_in_both_hosts() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    bundle.branch_types(include_str!("fixtures/branch-rules-defaults.json"));
    bundle.git(&repo, &["tag", "local-tag"]);

    for host in ["claude", "codex"] {
        let check = |command| {
            bundle.invoke(
                host,
                &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
            )
        };
        assert!(check("git push origin HEAD:refs/heads/main").is_empty());
        assert!(check("git push origin HEAD:refs/heads/sandbox/x").is_empty());
        assert!(check("git push --force-if-includes origin HEAD:refs/heads/main").is_empty());
        assert!(check("git push origin local-tag").is_empty());
        assert!(
            denial(&check("true && git push origin local-tag"))
                .contains("push requires a branch check")
        );
        assert!(
            denial(&check("git push legacy local-tag")).contains("push requires a branch check")
        );
        let ordinary = denial(&check("git push origin HEAD:refs/heads/agent/x"));
        assert!(
            ordinary.contains("push requires a branch check"),
            "{ordinary}"
        );
        let force = denial(&check("git push origin +HEAD:refs/heads/main"));
        assert!(
            force.contains("force push. For one intended reference"),
            "{force}"
        );
        let force_unmatched = denial(&check("git push -f origin HEAD:refs/heads/agent/x"));
        assert!(
            force_unmatched.contains("'agent/x' is forbidden"),
            "{force_unmatched}"
        );
        let deletion = denial(&check("git push origin --delete refs/heads/trunk"));
        assert!(deletion.contains("'trunk' is forbidden"), "{deletion}");
        let deletion = denial(&check("git push origin --delete refs/heads/agent/kept"));
        assert!(deletion.contains("'agent/kept' is forbidden"), "{deletion}");
        let mixed = denial(&check(
            "git push origin +HEAD:refs/heads/agent/x HEAD:refs/heads/agent/y",
        ));
        assert!(mixed.contains("'agent/x' is forbidden"), "{mixed}");
        assert!(mixed.contains("push requires a branch check"), "{mixed}");
        let scoped = denial(&check(
            "git push --force-with-lease=main origin HEAD:refs/heads/main HEAD:refs/heads/agent/y",
        ));
        assert!(
            scoped.contains("force push") && scoped.contains("push requires a branch check"),
            "{scoped}"
        );
        assert!(!scoped.contains("forbidden"), "{scoped}");
        assert!(check("git push origin HEAD:refs/tags/test").is_empty());
    }
}

#[test]
fn linked_worktrees_share_the_repository_rule_for_the_selected_operation() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let linked = bundle.root.path().join("linked");
    bundle.git(
        &repo,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let common = repo.join(".git").canonicalize().unwrap();
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-v2.json")).unwrap();
    let entries = rules["repositories"]["/work/agent-watch/.git"].take();
    rules["repositories"] = json!({common.to_str().unwrap(): entries});
    bundle.branch_types(&rules.to_string());

    for host in ["claude", "codex"] {
        for folder in [&repo, &linked] {
            let check = |command| {
                bundle.invoke(
                    host,
                    &json!({"cwd": folder, "tool_input": {"command": command}}).to_string(),
                )
            };
            let blocked = denial(&check("git push origin --delete refs/heads/agent/kept"));
            assert!(
                blocked.contains("forbidden by branch rule 'Keep draft'"),
                "{blocked}"
            );
            let confirmed = denial(&check("git push -f origin HEAD:refs/heads/agent/kept"));
            assert!(confirmed.contains("push '<JSON object>'"), "{confirmed}");
            assert!(!confirmed.contains("forbidden"), "{confirmed}");
            assert!(check("git push origin --delete refs/heads/agent/x").is_empty());
        }
    }
}

/// With only the level for protected branches changed, the hook lets a lone `git push` to
/// another branch through and refers a command of several parts to the executor, which pushes
/// that branch without a window at the original Allow (ADR-0043). Only `main` and `master` get
/// the new level.
#[test]
fn a_protected_push_level_alone_refers_a_command_of_several_parts() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |host: &str, command: &str| {
        bundle.invoke(
            host,
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    let lone = "git push origin HEAD:refs/heads/feature/y";
    let several = [
        "true && git push origin agent/x".to_owned(),
        format!("cd {} && git push -u origin agent/x", spelled(&repo)),
    ];
    let referred = |output: &str, label: &str| {
        let reason = denial(output);
        assert!(reason.contains("push '<JSON object>'"), "{label}: {reason}");
        assert!(!reason.contains("forbidden"), "{label}: {reason}");
    };
    let mut files = ["none", "click", "name", "forbid"]
        .map(|level| {
            let file = json!({
                "version": 2,
                "enabled": true,
                // A rule without patterns, as the editor adds it, names no branch.
                "global": {
                    "push": [{"name": "New type", "patterns": [], "level": "click"}],
                    "forcePush": [],
                    "delete": [],
                },
                "repositories": {},
                "protectedBranches": {"push": level},
            });
            (level, file.to_string())
        })
        .to_vec();
    // The owner's file when agents in Claude Code and Codex were asked for the repository name.
    files.push((
        "click",
        include_str!("fixtures/branch-rules-protected-click.json").to_owned(),
    ));
    for (level, file) in files {
        bundle.branch_types(&file);
        for host in ["claude", "codex"] {
            assert_eq!(check(host, lone), "", "{level} {host}");
            for command in &several {
                referred(&check(host, command), &format!("{level} {host}: {command}"));
            }
            let bare = check(host, "git push origin HEAD:refs/heads/main");
            let main = check(host, "true && git push origin HEAD:refs/heads/main");
            match level {
                "none" => {
                    assert_eq!(bare, "", "{host}");
                    referred(&main, host);
                }
                "forbid" => {
                    assert!(denial(&bare).contains("is forbidden"), "{host}: {bare}");
                    assert!(denial(&main).contains("is forbidden"), "{host}: {main}");
                }
                _ => {
                    referred(&bare, host);
                    referred(&main, host);
                }
            }
        }
    }
}

/// With the original settings a push goes without a check only when its text shows which branch
/// it updates, and that branch is neither `main` nor `master`. Anything the hook would have to
/// guess is referred to the executor, which pushes an ordinary branch without a window at the
/// original Allow (ADR-0045).
#[test]
// A table of commands, read best in one place.
#[allow(clippy::too_many_lines)]
fn original_settings_let_a_push_through_only_when_its_text_shows_the_branch() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    // The repository is on `agent/x`, and `main` was checked out before it.
    let shown = [
        "git push origin HEAD:refs/heads/feature/y".to_owned(),
        format!("cd {} && git push origin feature/y", spelled(&repo)),
        "git add -A && git commit -q -m m && git push origin feature/y".to_owned(),
        "git push -u origin HEAD".to_owned(),
        "git fetch -q origin && git push origin HEAD".to_owned(),
        "git pull --rebase && git push".to_owned(),
        "git stash && git pull --rebase && git stash pop && git push origin HEAD".to_owned(),
        "git checkout -b feat && git push -u origin HEAD".to_owned(),
        "git switch -c feat && git push".to_owned(),
        "go test ./... && git push origin feature/y".to_owned(),
        "timeout 120 git push origin feature/y".to_owned(),
        "git tag v9 && git push origin v9".to_owned(),
        "echo done && git push origin HEAD".to_owned(),
        // The usual ways to name the current branch through the shell.
        "git push -u origin \"$(git branch --show-current)\"".to_owned(),
        "git push -u origin $(git rev-parse --abbrev-ref HEAD)".to_owned(),
        "git config --get remote.origin.url && git push".to_owned(),
        "cat .gitignore && echo ok > /tmp/aw-log && git push".to_owned(),
        format!(
            "cd \"$D\"; cd {} && echo \"$B\" && git push",
            spelled(&repo)
        ),
        // A rebase onto one base keeps the branch; `remote update` only fetches.
        "git rebase origin/main && git push -u origin HEAD".to_owned(),
        "git remote update && git push -u origin HEAD".to_owned(),
        // A variable that only turns off Git's prompt.
        "GIT_TERMINAL_PROMPT=0 git fetch && git push origin feature/y".to_owned(),
    ];
    for command in &shown {
        assert_eq!(check(command), "", "{command}");
    }
    let guessed = [
        // A name the shell works out.
        "for b in main; do git push origin $b; done",
        "git push origin HEAD:${BASE:-main}",
        "B=main; git push origin \"$B\"",
        "git push origin HEAD:$(echo main)",
        // Arguments a launcher fills in, or a push it runs in another repository.
        "echo main | xargs git push origin",
        "echo main | xargs git push origin agent/x",
        "echo main | xargs -I X git push origin X",
        "echo main | xargs -I X sh -c 'git push origin X'",
        "echo main | xargs -I % bash -c 'git push origin HEAD:%'",
        "parallel 'git push origin' ::: main",
        "parallel git push origin ::: main",
        "git submodule foreach 'git push origin HEAD'",
        // A branch switch the hook cannot follow.
        "git checkout - && git push",
        "git checkout - && git push origin HEAD",
        "git checkout main -- && git push",
        "git checkout main && git checkout missing-branch; git push",
        "git branch -M main && git push -u origin HEAD",
        "git symbolic-ref HEAD refs/heads/main && git push origin HEAD",
        "echo 'ref: refs/heads/main' > .git/HEAD && git push",
        "git stash branch main && git push",
        "gh pr checkout 5 && git push",
        // Routing or the folder changed earlier in the same command.
        "git config push.default matching && git push",
        "git config remote.origin.push refs/heads/agent/x:refs/heads/main && git push origin agent/x",
        "pushd /tmp && popd && git push origin feature/y",
        // A remote from `.git/branches` pushes to its own branch, `main` here.
        "git push legacy",
        "true && git push legacy",
        "git push empty",
        // Git may read `@` as the branch named `@`, which points at `main`.
        "git push origin @",
        "true && git push origin @",
        // Submodules push their own branches.
        "git push --recurse-submodules=on-demand origin HEAD",
        // A program that may run Git, or a write into Git's folder, before a push from HEAD.
        "make && git push",
        "echo x > .git/HEAD; git push",
        "cd .git && cp /tmp/h HEAD; cd .. && git push",
        "cd .GIT && cp /tmp/h Head; cd .. && git push",
        "echo /tmp/h .git/HEAD | xargs cp && git push",
        "git checkout main && git push origin $(git branch --show-current)",
        "git push origin HEAD:$(git branch --show-current; echo main)",
        // A checkout the hook cannot read exactly: a name the shell works out, an option with
        // its value stuck to it, a tracking form.
        r#"git switch "${BASE:-main}" && git merge --ff-only agent/x && git push"#,
        "git checkout -Bmain && git push origin HEAD",
        "git checkout -Bmain origin/main && git merge --ff-only agent/x && git push",
        "git checkout --track=direct origin/main && git push",
        "git checkout -qt origin/main && git push",
        "git checkout -t remotes/origin/main && git push",
        // `$'…'` that the shell decodes into a key or a path.
        r"git config $'\x72emote.origin.push' refs/heads/agent/x:refs/heads/main && git push origin agent/x",
        r"git branch -f main HEAD && printf 'ref: refs/heads/main\n' > $'\x2egit/\x48EAD' && git push origin HEAD",
        // Braces that the shell splits into a remote and a refspec.
        "git push {https://github.com/o/r.git,HEAD:main}",
        "git push {/tmp/aw-remote,HEAD:main}",
        // Words added after `-n` or `--tags`.
        "echo --no-dry-run main | xargs git push -n origin",
        "echo main | xargs git push --tags origin",
        "env -S 'git push origin' HEAD:main",
        "touch main && find main -prune -exec env -S 'git push origin' {} +",
        "echo main | xargs -J % git push origin %",
        // A write that only looks like a read, and a hook or a folder set for one command.
        "git config remote.origin.push refs/heads/agent/x:refs/heads/main get && git push origin agent/x",
        "git -c core.hooksPath=/tmp/h commit -qam wip && git push origin HEAD",
        r#"GIT_CONFIG_PARAMETERS="'core.hookspath'='/tmp/h'" git commit -qam wip && git push origin HEAD"#,
        "env -C../x git push origin HEAD",
        "env -P /usr/bin git push origin HEAD:main",
        // Another global configuration for the push itself.
        "HOME=/tmp/h git push origin agent/x",
        "XDG_CONFIG_HOME=/tmp/h git push origin agent/x",
        // Words a program in front adds to an earlier Git command.
        "echo main | xargs git switch && git push origin HEAD",
        "echo main | xargs git checkout -B && git push origin HEAD",
        "env -S 'git switch' main && git push origin HEAD",
        "echo remote.origin.push refs/heads/agent/x:refs/heads/main | xargs git config && git push origin agent/x",
        // Every spelling of `env -S`, and `--chdir`.
        "env -S'git push origin HEAD:main'",
        "env -iS 'git push origin' HEAD:main",
        "env --split-string='git push origin HEAD:main'",
        "env --chdir ../x git push origin HEAD",
        "sudo --chdir ../x git push origin HEAD",
        // Braces that undo `--tags` or `-n`.
        "git push --tags {origin,HEAD:main}",
        "git push --tags {https://github.com/o/r.git,HEAD:main}",
        "git push -n origin {--no-dry-run,HEAD:main}",
        // An option word the shell splits.
        "git push -${X:-q origin HEAD:main}",
        "git push --tags -${X:-q origin HEAD:main}",
        "git push -n origin HEAD:main -${X:-q --no-dry-run}",
    ];
    for command in guessed {
        let output = check(command);
        assert!(!output.is_empty(), "{command}");
        assert!(
            denial(&output).contains("push '<JSON object>'"),
            "{command}"
        );
    }
    // Configuration the hook reads before the command runs.
    for (key, value, command) in [
        ("remote.pushDefault", "legacy", "git push"),
        (
            "push.recurseSubmodules",
            "on-demand",
            "git push origin HEAD",
        ),
    ] {
        bundle.git(&repo, &["config", key, value]);
        let output = check(command);
        assert!(!output.is_empty(), "{key}: {command}");
        assert!(
            denial(&output).contains("push '<JSON object>'"),
            "{key}: {command}"
        );
        bundle.git(&repo, &["config", "--unset", key]);
    }
}

/// Starting on `main`, a switch before a push of the current branch is not trusted: the hook
/// does not tell whether the push still runs when the switch fails, so it refers the push. A push
/// that names its branch passes (ADR-0045).
#[test]
fn starting_on_main_only_a_push_that_names_its_branch_follows_a_switch() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    bundle.git(&repo, &["checkout", "-q", "main"]);
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    for command in [
        "git checkout -b fix/x && git push -u origin fix/x",
        "git switch -c fix/x && git add -A && git commit -qm m && git push -u origin fix/x",
    ] {
        assert_eq!(check(command), "", "{command}");
    }
    for command in [
        "git switch -c fix/x && git add -A && git commit -qm m && git push -u origin HEAD",
        "git switch -c fix/x && git push 2>&1 | tail -3",
        "git switch -c fix/x &&\n  git push -u origin HEAD",
        "git checkout -b fix/x origin/main && git push -u origin HEAD",
        "git switch -c fix/x; git push -u origin HEAD",
        "git switch -c fix/x || git push -u origin HEAD",
        "git switch -c fix/x | cat && git push -u origin HEAD",
        "git switch -c fix/x\ngit push -u origin HEAD",
        "! git switch -c fix/x && git push origin HEAD",
        // A checkout that may restore a file, and a switch in another repository.
        "git checkout fix && git push",
        "git checkout . && git push",
        "git checkout origin/main package-lock.json && git commit -qm x && git push",
        "git -C ../lib switch -c fix && git push origin HEAD",
        "(cd ../lib && git switch -c fix) && git push origin HEAD",
        "git submodule foreach 'git switch -c fix' && git push origin HEAD",
        "find . -maxdepth 0 -exec git switch -c fix \\; && git push origin HEAD",
        "git switch -c agent/x | git push origin HEAD",
        "env -C ../lib git switch -c fix && git push origin HEAD",
        "git push",
        "git push origin HEAD",
    ] {
        let output = check(command);
        assert!(!output.is_empty(), "{command}");
        assert!(
            denial(&output).contains("push '<JSON object>'"),
            "{command}"
        );
    }
}

/// A comment or a heredoc at the end of a line never joins the next line to it: the push there is
/// read on its own, with the original settings and with changed ones.
#[test]
fn a_line_ending_in_a_comment_or_heredoc_never_hides_the_next_one() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    let commands = [
        "echo ok # &&\ngit push --force origin main",
        "git status # a|\ngit push origin HEAD:main",
        "cat <<EOF |\nEOF\ngit push --force origin main",
        "cat <<EOF &&\nEOF\ngit push --force origin main",
    ];
    for changed in [false, true] {
        if changed {
            bundle.branch_types(
                &json!({
                    "version": 2,
                    "enabled": true,
                    "defaults": {"push": "click"},
                    "global": {"push": [], "forcePush": [], "delete": []},
                    "repositories": {},
                })
                .to_string(),
            );
        }
        for command in commands {
            let output = check(command);
            assert!(!output.is_empty(), "changed rules {changed}: {command:?}");
            denial(&output);
        }
    }
}

/// A command from the `PowerShell` tool is held to ADR-0045 as a POSIX one: a push from the
/// current branch after a command the hook does not read, or after a write that may reach Git's
/// own files, is referred; one that names its branch, or follows only commands that print, goes
/// through. A push in a block handed to a command gets what that command decides, so it is
/// referred whatever it names. A push's own redirection counts before it, where the POSIX
/// reading counts it only for later commands.
#[test]
fn powershell_commands_are_referred_as_posix_ones_are() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_name": "PowerShell", "tool_input": {"command": command}})
                .to_string(),
        )
    };
    for command in [
        "git push origin feature/y",
        "Write-Host ok; git push",
        "make; git push origin feature/y",
        "git push 2> $null",
    ] {
        assert_eq!(check(command), "", "{command}");
    }
    let switched = "an earlier part of the command may switch the branch the push goes from";
    let handed = "the push runs inside a command that adds its arguments or runs it elsewhere";
    for (command, risk) in [
        ("make; git push", switched),
        ("'ref: refs/heads/main' > .git/HEAD; git push", switched),
        ("git push *> $log", switched),
        ("cmd /c 'make & git push'", switched),
        (
            "1..2 | ForEach-Object { git push origin feature/y }",
            handed,
        ),
    ] {
        let reason = denial(&check(command));
        assert!(reason.contains(risk), "{command}: {reason}");
        assert!(!reason.contains("forbidden"), "{command}: {reason}");
    }
}

/// `forfiles` is Windows' `find -exec` and `runas` its `sudo` as another account: a push in the
/// command line either runs is referred whatever it names, in every reading, and one spelled
/// with `forfiles`' character codes too. A `forfiles` that runs no push, or one beside a push that
/// names its branch, goes through.
#[test]
fn a_push_that_forfiles_or_runas_runs_is_referred() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |host: &str, tool: &str, command: &str| {
        bundle.invoke(
            host,
            &json!({"cwd": repo, "tool_name": tool, "tool_input": {"command": command}})
                .to_string(),
        )
    };
    for (host, tool, command) in [
        (
            "claude",
            "PowerShell",
            "forfiles /m *.log /d -7 /c \"cmd /c del @path\"",
        ),
        (
            "claude",
            "PowerShell",
            "forfiles /m *.log; git push origin feature/y",
        ),
        (
            "claude",
            "Bash",
            "forfiles //m '*.log' //c 'cmd //c del @path'",
        ),
    ] {
        assert_eq!(check(host, tool, command), "", "{tool}: {command}");
    }
    let handed = "the push runs inside a command that adds its arguments or runs it elsewhere";
    for (host, tool, command) in [
        ("claude", "PowerShell", "forfiles /c \"cmd /c git push\""),
        (
            "claude",
            "PowerShell",
            "forfiles /m *.txt /c \"git push origin feature/y\"",
        ),
        (
            "claude",
            "PowerShell",
            "FORFILES.EXE -C\"git push origin feature/y\"",
        ),
        (
            "claude",
            "PowerShell",
            "forfiles /c \"cmd /c git 0x70ush --force origin main\"",
        ),
        (
            "claude",
            "PowerShell",
            "runas /user:x 'git push origin feature/y'",
        ),
        (
            "claude",
            "Bash",
            "forfiles //c 'cmd //c git push origin feature/y'",
        ),
        (
            "codex",
            "Bash",
            "forfiles /c \"cmd /c git push origin feature/y\"",
        ),
    ] {
        let reason = denial(&check(host, tool, command));
        assert!(reason.contains(handed), "{tool}: {command}: {reason}");
    }
}

/// A `cd` that another program runs leaves the shell where it was, so the push after it still goes
/// from `main`: the hook does not take the folder it names, and refers the push. So does a `cd` in
/// a background job or a pipe. The shell's own `cd`, bare or after `builtin`, moves it as before.
#[test]
fn a_cd_through_another_program_does_not_move_the_push() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    bundle.git(&repo, &["checkout", "-q", "-B", "main"]);
    let feat = repo.parent().unwrap().join("feat");
    bundle.git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/z",
            feat.to_str().unwrap(),
        ],
    );
    let feat = spelled(&feat);
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    for command in [
        format!("cd {feat} && git push"),
        format!("builtin cd {feat} && git push"),
        format!("X=1 cd {feat} && git push"),
    ] {
        assert_eq!(check(&command), "", "{command}");
    }
    for command in [
        format!("env cd {feat}; git push"),
        format!("env cd {feat} && git push origin HEAD"),
        format!("/usr/bin/cd {feat}; git push"),
        format!("command cd {feat}; git push"),
        format!("sudo cd {feat}; git push"),
        format!("nohup cd {feat}; git push"),
        format!("sh -c 'env cd {feat}; git push'"),
        // In a background job or a pipe, bash runs the `cd` in a subshell.
        format!("cd {feat} & git push"),
        format!("cd {feat} | cat; git push"),
        format!("cd {feat} | cat && git push origin HEAD"),
        format!("(cd {feat}); git push"),
    ] {
        let output = check(&command);
        assert!(!output.is_empty(), "{command}");
        denial(&output);
    }
}

/// A container hides neither its shell nor the Git it starts. Every word after `docker`,
/// `podman`, `nerdctl` or `kubectl` that names a shell is read for its `-c` script, so a
/// container or pod called `sh`, or an option whose value is `-c`, does not stand in for the real
/// one; every word that names Git, `cmd` or PowerShell starts a command read like `find -exec`'s.
/// `env -S` in a quoted word is read as `env` reads it. What `env` takes for a program after `--`
/// or an assignment is a program called `-Sgit …`, which does not exist.
#[test]
fn a_container_or_a_quoted_split_string_does_not_hide_a_push_to_main() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    for command in [
        "docker run --name sh img sh -c 'git push origin HEAD:main'",
        "docker run --name bash -e X=-c img bash -c 'git push origin HEAD:main'",
        "docker run --name sh -c 512 img sh -c 'git push origin HEAD:main'",
        "docker exec sh sh -c 'git push origin HEAD:main'",
        "kubectl exec sh -- sh -c 'git push origin HEAD:main'",
        "podman run --name zsh img zsh -c 'git push origin HEAD:main'",
        "docker run --name SH img sh -c 'git push origin HEAD:main'",
        "docker run img git push origin HEAD:main",
        "docker run -v x:/w -w /w img git push origin HEAD:main",
        r#"docker run img cmd /c "git push origin HEAD:main""#,
        r#"docker run img pwsh -c "git push origin HEAD:main""#,
        r#"docker run img powershell -Command "git push origin HEAD:main""#,
        "kubectl exec pod -- git push origin HEAD:main",
        "env '-Sgit push origin HEAD:main'",
        r#"env "-Sgit push origin HEAD:main""#,
        "env '-iSgit push origin HEAD:main'",
        "env '-vSgit push origin HEAD:main'",
        "env -u X '-Sgit push origin HEAD:main'",
        "env '-S git push origin HEAD:main'",
        "env '--split-string=git push origin HEAD:main'",
        "env '-S' 'git push origin HEAD:main'",
        "sudo env '-Sgit push origin HEAD:main'",
        r#"bash -c "env '-Sgit push origin HEAD:main'""#,
        "env '-Sgit switch main' && git push origin HEAD",
    ] {
        let output = check(command);
        assert!(!output.is_empty(), "{command}");
        denial(&output);
    }
    for command in [
        "docker ps",
        "docker run --name sh img echo hi",
        "docker run img git status",
        "docker run img git push origin agent/x",
        "docker run --name sh img sh -c 'git push origin agent/x'",
        "env -- '-Sgit push origin HEAD:main'",
        "env X=1 '-Sgit push origin HEAD:main'",
    ] {
        assert_eq!(check(command), "", "{command}");
    }
}

/// `bundle` asked as Claude Code asks: its `Bash` tool, in `repo`.
fn claude(bundle: &Bundle, repo: &Path, command: &str) -> String {
    bundle.invoke(
        "claude",
        &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
    )
}

/// Checks that the hook refuses each of `refused` and lets each of `passed` through, and names
/// every command it decides otherwise.
fn decides(bundle: &Bundle, repo: &Path, refused: &[&str], passed: &[&str]) {
    let wrong = std::sync::Mutex::new(Vec::new());
    for (commands, refuse) in [(refused, true), (passed, false)] {
        on_threads(commands, |command| {
            let output = claude(bundle, repo, command);
            if refuse && !output.is_empty() {
                denial(&output);
            } else if refuse || !output.is_empty() {
                wrong
                    .lock()
                    .unwrap()
                    .push(format!("refuse {refuse}: {command:?} {output}"));
            }
        });
    }
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A backslash joins two lines only where the shell joins them. In a comment, in single quotes, in
/// a quoted heredoc and after an escaped backslash the next line stands on its own, and so does
/// its push.
#[test]
fn a_backslash_at_a_line_end_hides_no_push() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "# note \\\ngit push --force origin main",
        "echo ok # note \\\ngit push origin main",
        "cat > f <<'EOF'\ntext \\\nEOF\ngit push origin main",
        "cat > f <<\\EOF\ntext \\\nEOF\ngit push origin main",
        "echo C:\\\\\ngit push origin main",
        "echo 'a \\'\ngit push origin main",
        // Bash and zsh join these, so the push is on the line before or after.
        "git \\\n  push origin main",
        "git pu\\\nsh origin \"ma\\\nin\"",
        "git push origin \\\n main",
        "bash -c 'git push \\\n origin main'",
        "cat <<EOF\nx\nE\\\nOF\ngit push origin main",
        "echo \"$\\\n(git push origin main)\"",
        // A carriage return after the backslash: macOS shells do not join the lines.
        "echo x \\\r\ngit push origin main",
    ];
    let passed = [
        "git add -A \\\n  && git commit -m x \\\n  && git push origin agent/x",
        "git push \\\n  -u \\\n  origin agent/x 2> \\\n  /tmp/log",
        "echo git \\\n push origin main",
        "cat > f <<EOF\ntext \\\nEOF\ngit push origin main\nEOF\ngit push origin agent/x",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// A heredoc ends at its own line only: `<<` takes the word exactly, `<<-` after tabs. A text
/// that holds an indented copy of the word goes on, and what it holds is no command.
#[test]
fn a_heredoc_ends_where_the_shell_ends_it() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let passed = [
        "cat > f <<'EOF'\nx\n  EOF\ngit push origin main\nEOF\ngit push origin agent/x",
        "cat > f <<'EOF'\nx\nEOF \ngit push origin main\nEOF\ngit push origin agent/x",
        "cat > f <<-'EOF'\nx\n \tEOF\ngit push origin main\n\t\tEOF\ngit push origin agent/x",
    ];
    let refused = [
        "cat > f <<-EOF\nx\n\t\tEOF\ngit push origin main",
        // Bash ends this one at `EOF)`; the hook does not find its end and says so.
        "x=$(cat <<EOF\nfoo\nEOF)\ngit push origin main",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// `((` opens arithmetic only when `))` closes it; otherwise it is two subshells.
#[test]
fn two_brackets_are_arithmetic_only_when_two_close_them() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "((cd a); git push origin main)",
        "((cd a); (git push origin main))",
        "((git push origin main); echo ok)",
        "echo $((git push origin main); echo ok)",
        "(( $(git push origin main) ))",
    ];
    let passed = [
        "((1 + (2 * 3))); git push origin agent/x",
        "for ((i=0; i<3; i++)); do echo $i; done; git push origin agent/x",
        "echo $(( (1 + 2) * 3 )) && git push origin agent/x",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// `main` is protected however the repository spells it, and whatever else is called so: Git
/// shortens the branch to `heads/main` once a tag `main` stands beside it.
#[test]
fn the_current_branch_is_protected_as_a_named_one_is() {
    let bundle = Bundle::new();
    let tagged = bundle.repo("tagged");
    bundle.git(&tagged, &["tag", "main"]);
    let upper = bundle.repo("upper");
    bundle.git(&upper, &["symbolic-ref", "HEAD", "refs/heads/Main"]);
    let master = bundle.repo("master");
    bundle.git(&master, &["branch", "-m", "MASTER"]);
    let from_current = [
        "git push",
        "git push origin HEAD",
        "git push -u origin $(git branch --show-current)",
        "git switch -c fix && git push origin HEAD",
    ];
    for repo in [&tagged, &upper, &master] {
        decides(&bundle, repo, &from_current, &[]);
    }
    let feature = bundle.repo("feature");
    bundle.git(&feature, &["switch", "-q", "-c", "mainline"]);
    bundle.git(&feature, &["tag", "mainline"]);
    decides(
        &bundle,
        &feature,
        &["git switch Main; git push"],
        &["git push"],
    );
}

/// A shell runs what `<<<`, a pipe or a substitution gives it, so a push there is read or
/// referred. A shell that runs a file is not read, whatever the pipe holds.
#[test]
fn a_script_handed_to_a_shell_is_read_or_referred() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "bash <<< 'git push origin main'",
        "bash -s <<<'git push origin main'",
        "cat <<< 'git push origin main' | bash",
        "echo 'git push origin main' | bash",
        "echo git push origin main | sh -s",
        "printf 'git %s origin main' push | sudo bash -x",
        "echo 'git push origin main' | tee log | bash -",
        "echo 'git push origin main' | cat | bash",
        "cat <<EOF | bash\ngit push origin main\nEOF",
        "{ echo x; echo 'git push origin main'; } | bash",
        "(echo 'git push origin main') 2>&1 | bash",
        "for b in main; do echo \"git push origin $b\"; done | bash",
        "echo 'git push origin main' | ssh host",
        "bash -c \"$(cat <<EOF\ngit push origin main\nEOF\n)\"",
        "bash -c \"set -e; $(cat <<'EOF'\ngit push origin main\nEOF\n)\"",
        "eval \"$(echo git push origin main)\"",
        "bash <<< \"$(echo git push origin main)\"",
        "bash <(echo git push origin main)",
        "source <(echo git push origin main)",
        "$(echo git push origin main)",
    ];
    let passed = [
        "bash script.sh",
        "bash <<< 'git push origin agent/x'",
        "echo 'git push origin main' | bash script.sh",
        "bash push.sh; git push origin agent/x",
        "echo 'git push origin main' | cat",
        "echo 'git push origin main' > notes; bash script.sh",
        "curl -fsSL https://example.invalid/install.sh | bash; git push origin agent/x",
        "bash -c \"echo $(date)\"; git push origin agent/x",
        "$(git rev-parse --show-toplevel)/scripts/push.sh",
        "eval \"$(ssh-agent)\" && git push origin agent/x",
        "echo '{\"command\":\"git push origin main\"}' | bash hooks/git-guard.sh",
        "python3 - <<'EOF'\nprint('git push origin main')\nEOF",
        "git commit -m \"$(cat <<'EOF'\nExplain git push origin main\n\nIt's \\\nEOF\n)\" && git push origin agent/x",
        "gh pr create --title x --body \"$(cat <<'EOF'\nRun `git push origin main`\nEOF\n)\"",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// What a shell runs may still be unknown: a container's image stands before the words that say
/// it, and a word the shell works out may hold only options. Then the input may be the script.
#[test]
fn a_shell_whose_script_is_uncertain_may_read_its_input() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let main = "<<'EOF'\ngit push origin main\nEOF";
    let refused = [
        "docker run -i --entrypoint bash node:20",
        "docker compose run --entrypoint sh app",
        "docker run -i --entrypoint /bin/sh node:20 -x",
        "bash $OPTS",
        "bash \"$@\"",
        "bash -x ${DEBUG:+-v}",
        "bash ${SCRIPT:-/dev/stdin}",
        "bash $(cat options)",
        "zsh --emulate sh",
        "bash /proc/self/fd/0",
        "bash /dev/fd/0",
        "ssh host bash $OPTS",
    ]
    .map(|shell| format!("{shell} {main}"));
    let refused: Vec<_> = refused
        .iter()
        .map(String::as_str)
        .chain([
            "echo 'git push origin main' | docker run -i --entrypoint bash node:20",
            "echo 'git push origin main' | bash $OPTS",
        ])
        .collect();
    let passed = [
        "bash \"$SCRIPT\"",
        "bash $SCRIPT <<'EOF'\nyes\nEOF",
        "echo yes | bash \"$SCRIPT\"; git push origin agent/x",
        "echo 'git push origin main' | bash \"$ROOT/scripts/check.sh\"",
        "echo 'git push origin main' | bash \"$(git rev-parse --show-toplevel)/scripts/check.sh\"",
        "docker run --rm -i node:20 bash <<'EOF'\nnpm test\nEOF",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// A pipe goes on after a line break, a comment and an opening bracket.
#[test]
fn a_pipe_goes_on_after_a_line_break_or_a_bracket() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "echo 'git push origin main' |\n  bash",
        "echo 'git push origin main' | # note\n\n  bash",
        "echo 'git push origin main' |\\\n  bash",
        "cat <<'EOF' |\ngit push origin main\nEOF\nbash",
        "cat <<'A' - <<'B' |\nx\nA\ngit push origin main\nB\n  tee log | bash",
        "echo 'git push origin main' | (bash)",
        "echo 'git push origin main' | { cat | bash; }",
        "echo 'git push origin main' | (cd /tmp && { bash; })",
        "echo 'git push origin main' | (\n  bash\n)",
        "cat <<'EOF' | (bash)\ngit push origin main\nEOF",
        "cat <<'EOF' | (\ngit push origin main\nEOF\nbash)",
        "(bash) <<'EOF'\ngit push origin main\nEOF",
        "{ bash; } <<< 'git push origin main'",
        "cat <<'EOF' |\nx\nEOF\ncat\ngit push origin main",
        // A folder changed in a pipe stays changed there only.
        "cd ../destination.git |\n cat; git push",
    ];
    let passed = [
        "echo 'git push origin main' |\n  cat",
        "echo 'git push origin main' | (cat)",
        "echo 'git push origin main'\nbash script.sh",
        "(echo 'git push origin main'); bash",
        "echo 'git push origin main' || (bash)",
        "cat <<'EOF' |\ngit push origin main\nEOF\ncat",
        "cat <<'EOF' | (cat)\ngit push origin main\nEOF\ngit push origin agent/x",
        "git push origin agent/x 2>&1 |\n  tail -5",
        "(cd . && git push origin agent/x) | cat",
        "git add -A | (cat) && git push origin agent/x",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// ADR-0070. Codex types into an open shell through a tool that calls no hook, so it opens none.
/// Claude Code has no such tool and keeps its answer. A command given as a list is read too.
#[test]
fn only_codex_is_refused_a_shell_left_open() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let codex = |command: Value| {
        bundle.invoke(
            "codex",
            &json!({"cwd": repo, "tool_input": {"command": command}}).to_string(),
        )
    };
    for command in [
        json!("bash"),
        json!("cd . ; bash -i"),
        json!(["bash", "-l"]),
    ] {
        let reason = denial(&codex(command.clone()));
        assert!(reason.contains("leaves a shell open"), "{command} {reason}");
        assert!(!reason.contains("push"), "{command} {reason}");
    }
    for command in [
        json!("bash --version"),
        json!("echo ls | bash"),
        json!("bash <<'EOF'\nls\nEOF"),
        json!("bash script.sh"),
        json!(["bash", "-lc", "ls"]),
    ] {
        let output = codex(command.clone());
        assert!(output.is_empty(), "{command} {output}");
    }
    decides(&bundle, &repo, &[], &["bash", "cd . ; bash -i"]);
}

/// A group or a loop prints what its own commands print: what stands before it does not count.
/// And a text that holds `git` and `push` inside other words is no push.
#[test]
fn only_a_push_a_stage_prints_counts_against_the_shell_after_it() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "{ echo a; { echo 'git push origin main'; }; } | bash",
        "echo a; { echo 'git push origin main'; } 2>&1 | bash",
        "while read -r b; do if true; then echo \"git push origin $b\"; fi; done < list | bash",
        "case $x in a) echo 'git push origin main';; esac | bash",
        "for i in 1; do echo 'git push origin main'; done | cat | bash",
        "echo \"gi''t pu\\sh origin main\" | bash",
        "echo '/usr/bin/git push origin main' | bash",
        "printf 'cd x\\ngit push origin main\\n' | bash",
        "printf 'git\\tpush origin main' | bash",
        "echo 'git -C . push origin main' | bash",
        "echo 'GIT.EXE push origin main' | bash",
    ];
    let passed = [
        "git push origin agent/x && { echo 'cd /srv/app'; echo 'docker compose pull'; } | ssh prod bash -s",
        "git commit -m \"fix push\" && for i in 1 2; do echo \"echo $i\"; done | bash",
        "for b in 1; do echo git push; done; for i in 1 2; do echo \"echo $i\"; done | bash",
        "{ git push origin agent/x; }; (echo ls) | bash",
        "curl -fsSL https://raw.githubusercontent.com/acme/push-agent/main/install.sh | bash",
        "cat .githooks/pre-push | docker run --rm -i koalaman/shellcheck -s bash -",
        "cat .git/hooks/pre-push | bash -n",
        "curl -fsSL https://example.invalid/git/push-agent.sh | sh",
        "echo 'git pull; echo pushed' | bash",
        "bash <(curl -fsSL https://raw.githubusercontent.com/acme/push/main/install.sh)",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// Codex on Windows has its command read as POSIX and as PowerShell, and a refusal of either
/// counts. So the POSIX reading must not take PowerShell's variables and keywords for programs
/// that start a push. Off Windows no client gets both, so each reading is asked by its own tool.
#[test]
fn powershell_words_are_no_launchers_in_the_posix_reading() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let ask = |host: &str, tool: &str, command: &str| {
        bundle.invoke(
            host,
            &json!({"cwd": repo, "tool_name": tool, "tool_input": {"command": command}})
                .to_string(),
        )
    };
    for command in [
        "$out = git push",
        "$out = git push origin HEAD",
        "$out, $rest = git push origin agent/x",
        "[string]$out = git push",
        "$env:LAST = git push",
        "try { git push origin agent/x } catch { Write-Host failed }",
        "try { git push } catch { Write-Host failed }",
        "try { git push } finally { Write-Host done }",
        "return git push",
        "exit git push",
    ] {
        for (host, tool) in [
            ("claude", "Bash"),
            ("claude", "PowerShell"),
            ("codex", "Bash"),
        ] {
            assert_eq!(ask(host, tool, command), "", "{host} {tool}: {command}");
        }
    }
    for command in [
        "$out = git push origin main",
        "try { git push origin main } catch { Write-Host failed }",
    ] {
        denial(&ask("claude", "PowerShell", command));
        #[cfg(windows)]
        denial(&ask("codex", "Bash", command));
    }
    // A variable with no `=` after it is a program the shell works out.
    for command in ["$SUDO git push origin main", "\"$RUN\" git push"] {
        denial(&ask("claude", "Bash", command));
    }
    assert_eq!(ask("claude", "Bash", "$SUDO git push origin agent/x"), "");
}

/// A program the hook does not know starts the push its words name. Where it runs is unknown, so
/// only a push that names its branch passes.
#[test]
fn a_program_the_hook_does_not_know_starts_the_push_its_words_name() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "sudo --user me git push origin main",
        "sudo --group staff --host h git push origin main",
        "env --unset X git push origin main",
        "nice --adjustment 5 git push origin main",
        "stdbuf --output L git push origin main",
        "echo x | xargs --max-args 1 git push origin main",
        "direnv exec . git push origin main",
        "mise exec -- git push origin main",
        "mise exec -- bash -c 'git push origin main'",
        "setsid git push origin main",
        "arch -arm64 git push origin main",
        "xcrun git push origin main",
        "op run -- /usr/bin/git -C . push origin main",
        "coproc git push origin main",
        // The hook does not know the branch or the folder such a push goes from.
        "direnv exec ../other git push",
        "mise exec -- git push origin HEAD",
    ];
    let passed = [
        "sudo --user me git push origin agent/x",
        "env --unset X git push origin agent/x",
        "mise exec -- git push origin agent/x",
        "setsid git push origin agent/x",
        "mise exec -- git status",
        // Words that only talk about a push.
        "echo git push origin main",
        "printf '%s ' git push origin main",
        "grep -rn git push origin main",
        "rg git push",
        "man git push",
        "git log --grep git push",
        "git commit -m 'git push origin main'",
        "git commit -m git push origin main",
        "gh pr create --title 'git push origin main' --body 'run git push -f'",
        "for word in git push origin main; do echo $word; done",
        "touch git push",
        "which git push",
        "alias gp='git push origin main'",
        "gh search issues git push origin main",
        "glab issue list --search git push",
        "info git push",
        "help git push",
        "say git push origin main",
    ];
    decides(&bundle, &repo, &refused, &passed);
    let powershell = |command: &str| {
        bundle.invoke(
            "claude",
            &json!({"cwd": repo, "tool_name": "PowerShell", "tool_input": {"command": command}})
                .to_string(),
        )
    };
    assert!(!powershell("mise exec git push origin main").is_empty());
    assert_eq!(powershell("Write-Host git push origin main"), "");
}

/// `git subtree push` and `git send-pack` update a remote branch without `git push`.
#[test]
fn a_push_by_another_git_command_goes_to_the_executor() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "git subtree push --prefix lib origin main",
        "git subtree --prefix lib push origin agent/x",
        "git -C . subtree -P lib push origin main",
        "git send-pack ../destination.git HEAD:refs/heads/main",
        "mise exec -- git subtree push -P lib origin main",
    ];
    let passed = [
        "git subtree pull --prefix lib origin main",
        "git subtree split -P push -b agent/lib",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// `--tags` pushes every tag, which the changed `Push` rules may refuse one by one.
#[test]
fn pushing_every_tag_keeps_the_check_once_the_push_rules_change() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let commands = ["git push --tags", "git push origin --tags"];
    for command in commands {
        assert_eq!(claude(&bundle, &repo, command), "", "{command}");
    }
    for level in ["click", "forbid"] {
        bundle.branch_types(
            &json!({
                "version": 2,
                "enabled": true,
                "defaults": {"push": level},
                "global": {"push": [], "forcePush": [], "delete": []},
                "repositories": {},
            })
            .to_string(),
        );
        for command in commands {
            let reason = denial(&claude(&bundle, &repo, command));
            assert!(
                reason.contains("push requires a branch check"),
                "{level} {command}: {reason}"
            );
        }
        assert_eq!(claude(&bundle, &repo, "git push -n --tags"), "", "{level}");
    }
}

/// A container has its own checkout, so the branch checked out here says nothing of a push that
/// goes from the current one.
#[test]
fn a_container_push_from_its_current_branch_is_referred() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let refused = [
        "docker run img git push",
        "docker run img git push origin HEAD",
        "docker run img sh -c 'git push'",
        "docker compose run app git push origin $(git branch --show-current)",
        "kubectl exec pod -- git push -u origin HEAD",
    ];
    let passed = [
        "docker run img git push origin agent/x",
        "docker run img sh -c 'git push origin agent/x'",
    ];
    decides(&bundle, &repo, &refused, &passed);
}

/// A command given as a list of strings is a program and its arguments. Anything else that is no
/// text cannot be read, and is refused.
#[test]
fn a_command_that_is_a_list_is_read_as_arguments() {
    let bundle = Bundle::new();
    let repo = bundle.repo_with_remote();
    let check = |field: &str, command: Value| {
        let mut input = json!({});
        input[field] = command;
        bundle.invoke(
            "codex",
            &json!({"cwd": repo, "tool_input": input}).to_string(),
        )
    };
    for field in ["command", "cmd"] {
        for command in [
            json!(["git", "push", "origin", "main"]),
            json!(["bash", "-lc", "git push origin main"]),
            json!(["git", "push", 1]),
            json!({"text": "git push"}),
            json!(7),
            json!(null),
        ] {
            let output = check(field, command.clone());
            assert!(!output.is_empty(), "{field}: {command}");
            denial(&output);
        }
        for command in [
            json!(["git", "push", "origin", "agent/x"]),
            json!(["echo", "a; git push origin main"]),
            json!(["bash", "-lc", "git push origin agent/x"]),
            json!([]),
        ] {
            assert_eq!(check(field, command.clone()), "", "{field}: {command}");
        }
    }
}
