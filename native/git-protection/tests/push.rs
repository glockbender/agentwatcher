//! The Git transaction matrix through the MCP server, on every system. The cases that stop the
//! server with a Unix signal run on Unix; Windows has its own case for a server that is killed.

#[path = "support/programs.rs"]
mod programs;
mod support;

#[cfg(unix)]
use nix::errno::Errno;
#[cfg(unix)]
use nix::sys::signal::{Signal, kill, killpg};
#[cfg(unix)]
use nix::unistd::{Pid, getpgid};
use programs::{Held, script_path};
use serde_json::{Value, json};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use support::TestDirectory;

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    /// Asks the reader thread for one read of the server's output. Nothing reads it unasked,
    /// so a case can leave the output full.
    requests: Sender<()>,
    chunks: Receiver<std::io::Result<Vec<u8>>>,
    pending: bool,
    buffer: Vec<u8>,
}

impl Client {
    fn new(home: &Path, injection: bool) -> Self {
        Self::start(home, injection, true, None)
    }

    fn start(
        home: &Path,
        injection: bool,
        mcp_forms: bool,
        search_path: Option<&std::ffi::OsStr>,
    ) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"));
        if let Some(search_path) = search_path {
            command.env("PATH", search_path);
        }
        if mcp_forms {
            command.arg("--client-forms");
        }
        command
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if injection {
            command
                .env("GIT_DIR", "/wrong")
                .env("GIT_TRACE", "1")
                .env("GIT_CONFIG_COUNT", "1");
        }
        // Without what a shell set for its own children: some of them tell Windows to keep its
        // error windows to itself, and a case would pass or hang by who started the tests.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_DEFAULT_ERROR_MODE: u32 = 0x0400_0000;
            command.creation_flags(CREATE_DEFAULT_ERROR_MODE);
        }
        let mut child = command.spawn().unwrap();
        let input = child.stdin.take();
        let mut output = child.stdout.take().unwrap();
        let (requests, asked) = mpsc::channel::<()>();
        let (answer, chunks) = mpsc::channel();
        thread::spawn(move || {
            for () in asked {
                let mut buffer = [0; 8192];
                let chunk = output.read(&mut buffer).map(|size| buffer[..size].to_vec());
                if answer.send(chunk).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            requests,
            chunks,
            pending: false,
            buffer: Vec::new(),
        }
    }

    fn send(&mut self, mut message: Value) {
        message["jsonrpc"] = json!("2.0");
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<_> = self.buffer.drain(..=end).collect();
                return serde_json::from_slice(&line).unwrap();
            }
            if !self.pending {
                self.requests.send(()).unwrap();
                self.pending = true;
            }
            match self
                .chunks
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(chunk) => {
                    self.pending = false;
                    match chunk {
                        Ok(bytes) if bytes.is_empty() => {
                            panic!("MCP server closed output: {:?}", self.child.try_wait())
                        }
                        Ok(bytes) => self.buffer.extend_from_slice(&bytes),
                        Err(error) if error.kind() == ErrorKind::Interrupted => {}
                        Err(error) => panic!("MCP output: {error}"),
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!("MCP server did not answer"),
                Err(RecvTimeoutError::Disconnected) => panic!("MCP output reader stopped"),
            }
        }
    }

    fn initialize(&mut self, capabilities: &Value) {
        self.initialize_version("2025-11-25", capabilities);
    }

    fn initialize_version(&mut self, version: &str, capabilities: &Value) {
        self.send(json!({"id":1,"method":"initialize","params":{"protocolVersion":version,"capabilities":capabilities,"clientInfo":{"name":"test","version":"1"}}}));
        assert!(self.read().get("result").is_some());
        self.send(json!({"method":"notifications/initialized"}));
    }

    fn call(&mut self, arguments: &Value) {
        self.send(json!({"id":2,"method":"tools/call","params":{"name":"push_once","arguments":arguments}}));
    }

    fn result(&mut self) -> Value {
        let message = self.read();
        serde_json::from_str(message["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[cfg(unix)]
    fn signal(&self, signal: Signal) {
        kill(
            Pid::from_raw(i32::try_from(self.child.id()).unwrap()),
            signal,
        )
        .unwrap();
    }

    fn wait(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "server did not shut down cleanly: {status}"
                );
                return;
            }
            assert!(Instant::now() < deadline, "server did not stop");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.input = None;
        if self.child.try_wait().is_ok_and(|status| status.is_some()) {
            return;
        }
        // Windows has no gentle request a test can send; the server is killed there at once.
        #[cfg(unix)]
        {
            let _ = kill(
                Pid::from_raw(i32::try_from(self.child.id()).unwrap()),
                Signal::SIGTERM,
            );
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline {
                if self.child.try_wait().is_ok_and(|status| status.is_some()) {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Fixture<C = Client> {
    client: C,
    directory: TestDirectory,
    repo: PathBuf,
    remote: PathBuf,
    home: PathBuf,
    first: String,
    arguments: Value,
    prompts: Vec<Value>,
    /// Process groups of hooks a case started, killed when it ends. On Windows a hook ends with
    /// its job or by itself.
    #[cfg(unix)]
    groups: Vec<Pid>,
}

const FIXTURE_DEFAULT: &str = "refs/heads/fixture-default";

impl<C> Fixture<C> {
    fn with_client(make_client: impl FnOnce(&Path) -> C) -> Self {
        let directory = TestDirectory::new("push");
        let repo = directory.path().join("working tree");
        let remote = directory.path().join("destination.git");
        let home = directory.path().join("home");
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&home).unwrap();
        let client = make_client(&home);
        let mut fixture = Self {
            client,
            directory,
            repo,
            remote,
            home,
            first: String::new(),
            arguments: Value::Null,
            prompts: Vec::new(),
            #[cfg(unix)]
            groups: Vec::new(),
        };
        fixture.git(&["init", "-q", "-b", "main"]);
        fixture.git(&["commit", "-q", "--allow-empty", "-m", "initial"]);
        fixture.first = fixture.git(&["rev-parse", "HEAD"]);
        fixture.git(&["init", "-q", "--bare", fixture.remote.to_str().unwrap()]);
        fixture.git(&["remote", "add", "origin", fixture.remote.to_str().unwrap()]);
        fixture.git(&[
            "--git-dir",
            fixture.remote.to_str().unwrap(),
            "symbolic-ref",
            "HEAD",
            FIXTURE_DEFAULT,
        ]);
        fixture.seed(FIXTURE_DEFAULT);
        fixture.arguments = json!({"repository":fixture.repo,"destination":"refs/heads/main"});
        fixture
    }

    fn git(&self, arguments: &[&str]) -> String {
        let mut command = Command::new("git");
        for (key, _) in
            std::env::vars_os().filter(|(key, _)| key.to_string_lossy().starts_with("GIT_"))
        {
            command.env_remove(key);
        }
        let output = command
            .arg("-C")
            .arg(&self.repo)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(arguments)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    fn seed(&self, reference: &str) {
        self.git(&[
            "--git-dir",
            self.remote.to_str().unwrap(),
            "fetch",
            "-q",
            self.repo.to_str().unwrap(),
            &format!("HEAD:{reference}"),
        ]);
    }

    fn remote_refs(&self) -> String {
        let advertised = self.git(&["ls-remote", "--refs", self.remote.to_str().unwrap()]);
        let default_ref = format!("{}\t{FIXTURE_DEFAULT}", self.first);
        assert!(advertised.lines().any(|line| line == default_ref));
        advertised
            .lines()
            .filter(|line| *line != default_ref)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Fixture {
    fn new(ready: bool) -> Self {
        let mut fixture = Self::with_client(|home| Client::new(home, false));
        if ready {
            fixture
                .client
                .initialize(&json!({"elicitation":{"form":{}}}));
        }
        fixture
    }

    fn accept(prompt: &Value) -> Value {
        if prompt["params"]["requestedSchema"]["properties"]["decision"].is_object() {
            json!({"action":"accept","content":{"decision":"continue"}})
        } else {
            json!({"action":"accept","content":{"repository_name":"destination"}})
        }
    }

    fn push(&mut self, mut answer: impl FnMut(&Value, &mut Self) -> Value) -> Value {
        self.prompts.clear();
        self.client.call(&self.arguments);
        loop {
            let response = self.client.read();
            if response["method"] == "elicitation/create" {
                self.prompts.push(response.clone());
                let result = answer(&response, self);
                self.client
                    .send(json!({"id":response["id"],"result":result}));
            } else {
                return serde_json::from_str(
                    response["result"]["content"][0]["text"].as_str().unwrap(),
                )
                .unwrap();
            }
        }
    }

    fn push_accept(&mut self) -> Value {
        self.push(|prompt, _| Self::accept(prompt))
    }

    fn rejected(&mut self, message: &str) {
        let result = self.push_accept();
        assert_eq!(result["status"], "not_pushed", "{result}");
        assert!(
            result["message"].as_str().unwrap().contains(message),
            "{result}"
        );
        assert!(self.prompts.is_empty());
    }

    fn hook(&self, content: &str) {
        let hooks = self.directory.path().join("hooks");
        fs::create_dir_all(&hooks).unwrap();
        let path = hooks.join("pre-push");
        fs::write(&path, content).unwrap();
        // Git for Windows runs a hook through its own `sh` whatever the file's mode.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        self.git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
    }

    /// A pre-push hook that ignores SIGTERM and runs until it is killed: the helper replaces the
    /// shell and keeps the ignored signal. On Windows the shell's own process numbers are not the
    /// system's, so the helper, not the shell, says that it runs.
    fn ignoring_hook(&mut self, close_pipes: bool) -> Held {
        let held = Held::new(self.directory.path(), "hook");
        let redirect = if close_pipes {
            "exec </dev/null >/dev/null 2>&1\n"
        } else {
            ""
        };
        let [role, lock, ready] = held.arguments();
        self.hook(&format!(
            "#!/bin/sh\ntrap '' TERM\n{redirect}exec '{}' {role} '{lock}' '{ready}'\n",
            script_path(Path::new(programs::HELPER)),
        ));
        self.client.initialize(&json!({"elicitation":{"form":{}}}));
        self.client.call(&self.arguments);
        for _ in 0..2 {
            let prompt = self.client.read();
            self.client
                .send(json!({"id":prompt["id"],"result":Self::accept(&prompt)}));
        }
        // Preparation competes with parallel Git fixtures; shutdown still has a five-second bound.
        let pid = held.started();
        #[cfg(unix)]
        self.groups
            .push(getpgid(Some(Pid::from_raw(i32::try_from(pid).unwrap()))).unwrap());
        #[cfg(not(unix))]
        let _ = pid;
        held
    }

    fn hook_stopped(&self, hook: &Held) {
        assert!(self.remote_refs().is_empty());
        hook.gone();
    }
}

impl<C> Drop for Fixture<C> {
    fn drop(&mut self) {
        #[cfg(unix)]
        for group in &self.groups {
            let _ = killpg(*group, Signal::SIGKILL);
        }
    }
}

#[test]
fn each_risk_then_name_executes_once() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/heads/main");
    fixture.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    fixture.arguments["force"] = json!(true);
    assert_eq!(fixture.push_accept()["status"], "completed");
    assert_eq!(fixture.prompts.len(), 3);
    assert!(
        fixture.prompts[0]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("основной ветки")
    );
    assert!(
        fixture.prompts[1]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("перезаписать историю")
    );
    assert!(
        fixture.prompts[2]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("выполнится один раз")
    );
    for (index, prompt) in fixture.prompts.iter().enumerate() {
        let message = prompt["params"]["message"].as_str().unwrap();
        assert!(message.starts_with(&format!("Шаг {} из 3:", index + 1)));
        assert!(message.contains("Принудительно обновить ветку «main»"));
        assert!(message.contains("Назначение: на этом компьютере"));
        assert!(!message.contains(&fixture.first));
        if index < 2 {
            assert!(message.contains("На этом шаге ничего не меняется"));
            assert!(!message.contains(fixture.repo.to_str().unwrap()));
            assert!(!message.contains(fixture.remote.to_str().unwrap()));
            let choices = &prompt["params"]["requestedSchema"]["properties"]["decision"]["oneOf"];
            assert_eq!(
                choices[0],
                json!({"const":"stop","title":"Отменить всю операцию"})
            );
            assert_eq!(choices[1]["const"], "continue");
            assert!(
                choices[1]["title"]
                    .as_str()
                    .unwrap()
                    .starts_with("Разрешить ")
            );
        } else {
            assert!(message.contains(fixture.remote.to_str().unwrap()));
            assert!(message.contains("При отказе изменений не будет"));
        }
    }
    assert!(
        !serde_json::to_string(&fixture.prompts)
            .unwrap()
            .contains("\"default\"")
    );
    assert!(
        fixture
            .remote_refs()
            .contains(&fixture.git(&["rev-parse", "HEAD"]))
    );
}

#[test]
fn feature_push_at_the_original_allow_runs_without_a_window() {
    let mut fixture = Fixture::new(true);
    fixture.arguments["destination"] = json!("refs/heads/feature");
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert!(fixture.prompts.is_empty(), "{:?}", fixture.prompts);
    assert!(fixture.remote_refs().contains("refs/heads/feature"));
}

#[test]
fn feature_push_at_name_asks_for_the_repository_name() {
    let mut fixture = Fixture::new(true);
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-protected-click.json")).unwrap();
    rules["defaults"]["push"] = json!("name");
    fixture.branch_types(&rules.to_string());
    fixture.arguments["destination"] = json!("refs/heads/feature");
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(fixture.prompts.len(), 1);
    assert!(
        fixture.prompts[0]["params"]["requestedSchema"]["properties"]["repository_name"]
            .is_object()
    );
}

/// The file the settings page wrote when the owner chose Confirm for protected pushes and for
/// every force push, and left an ordinary push at the original Allow.
#[test]
fn a_saved_file_gets_the_windows_its_settings_show() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(include_str!("fixtures/branch-rules-protected-click.json"));
    for (branch, windows) in [("feature/x", 0), ("main", 1)] {
        let destination = format!("refs/heads/{branch}");
        fixture.arguments = json!({"repository":fixture.repo,"destination":destination});
        let result = fixture.push_accept();
        assert_eq!(result["status"], "completed", "{branch}: {result}");
        assert_eq!(fixture.prompts.len(), windows, "{branch}");
        for prompt in &fixture.prompts {
            assert!(
                prompt["params"]["requestedSchema"]["properties"]["repository_name"].is_null(),
                "{branch}: {prompt}"
            );
        }
        assert!(fixture.remote_refs().contains(&destination));
    }
    for branch in ["feature/x", "main"] {
        let (result, prompts) = run_level(&mut fixture, branch, false);
        assert_eq!(result["status"], "completed", "force {branch}: {result}");
        assert_eq!(prompts, 1, "force {branch}");
    }
}

/// The same file once the owner also set Default to Confirm: every push asks for one press, on
/// an ordinary branch and on main alike, and none asks for the repository name.
#[test]
fn confirm_for_every_branch_asks_one_press_and_no_name() {
    let mut fixture = Fixture::new(true);
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-protected-click.json")).unwrap();
    rules["defaults"]["push"] = json!("click");
    fixture.branch_types(&rules.to_string());
    for branch in ["feature/x", "main"] {
        let destination = format!("refs/heads/{branch}");
        fixture.arguments = json!({"repository":fixture.repo,"destination":destination});
        let result = fixture.push_accept();
        assert_eq!(result["status"], "completed", "{branch}: {result}");
        assert_eq!(fixture.prompts.len(), 1, "{branch}");
        assert!(
            fixture.prompts[0]["params"]["requestedSchema"]["properties"]["repository_name"]
                .is_null(),
            "{branch}: {}",
            fixture.prompts[0]
        );
        assert!(fixture.remote_refs().contains(&destination));
    }
}

/// With protection off the hook lets every `git push` through, so the executor runs what it is
/// asked without a window, even what a rule forbids.
#[test]
fn protection_off_runs_every_operation_without_a_window() {
    let mut fixture = Fixture::new(true);
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-defaults.json")).unwrap();
    rules["enabled"] = json!(false);
    fixture.branch_types(&rules.to_string());
    fixture.arguments = json!({"repository":fixture.repo,"destination":"refs/heads/feature/off"});
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert!(fixture.prompts.is_empty());
    // A force push the rules forbid, one to main, and deletions, main's included.
    for (branch, delete) in [
        ("feature/new", false),
        ("main", false),
        ("feature/new", true),
        ("main", true),
    ] {
        let (result, prompts) = run_level(&mut fixture, branch, delete);
        assert_eq!(
            result["status"], "completed",
            "{branch} delete={delete}: {result}"
        );
        assert_eq!(prompts, 0, "{branch} delete={delete}");
    }
    assert!(!fixture.remote_refs().contains("refs/heads/main"));
    fixture.git(&["tag", "v-off"]);
    fixture.arguments = json!({"repository":fixture.repo,"destination":"refs/tags/v-off"});
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert!(fixture.prompts.is_empty());
    assert!(fixture.remote_refs().contains("refs/tags/v-off"));

    // A file that cannot be read turns nothing off, whatever its flag says.
    rules["defaults"]["delete"] = json!("sometimes");
    fixture.branch_types(&rules.to_string());
    let (result, prompts) = run_level(&mut fixture, "feature/kept-on", true);
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(prompts, 1);
    fixture.git(&["tag", "v-on"]);
    fixture.arguments = json!({"repository":fixture.repo,"destination":"refs/tags/v-on"});
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(fixture.prompts.len(), 1);
}

#[test]
fn request_reason_and_nested_branch_remain_visible_at_every_step() {
    let mut fixture = Fixture::new(true);
    fixture.arguments["destination"] = json!("refs/heads/release/2026");
    fixture.arguments["force"] = json!(true);
    fixture.arguments["reason"] = json!("Проверка подтверждений на локальном стенде.");
    assert_eq!(fixture.push_accept()["status"], "completed");
    for prompt in &fixture.prompts {
        let message = prompt["params"]["message"].as_str().unwrap();
        assert!(message.contains("ветку «release/2026»"));
        assert!(message.contains("Цель запроса: Проверка подтверждений на локальном стенде."));
    }
    assert!(fixture.remote_refs().contains("refs/heads/release/2026"));
}

#[test]
fn legacy_client_keeps_supported_choices_and_empty_name_field() {
    let mut fixture = Fixture::new(false);
    fixture
        .client
        .initialize_version("2025-06-18", &json!({"elicitation":{}}));
    assert_eq!(fixture.push_accept()["status"], "completed");
    let choice = &fixture.prompts[0]["params"]["requestedSchema"]["properties"]["decision"];
    assert_eq!(choice["enum"], json!(["stop", "continue"]));
    assert!(choice.get("oneOf").is_none());
    assert!(
        choice["description"]
            .as_str()
            .unwrap()
            .contains("Разрешить изменение основной ветки")
    );
    assert!(
        !serde_json::to_string(&fixture.prompts)
            .unwrap()
            .contains("\"default\"")
    );
}

#[test]
fn force_tag_confirmation_describes_version_replacement() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/tags/v1");
    fixture.git(&["commit", "-q", "--allow-empty", "-m", "new version"]);
    fixture.arguments["destination"] = json!("refs/tags/v1");
    fixture.arguments["force"] = json!(true);
    assert_eq!(fixture.push_accept()["status"], "completed");
    let message = fixture.prompts[0]["params"]["message"].as_str().unwrap();
    assert!(message.contains("Принудительно обновить метку «v1»"));
    assert!(message.contains("Разрешается заменить версию кода"));
    assert!(!message.contains("историю ветки"));
}

#[test]
fn risk_labels_and_extra_fields_do_not_replace_explicit_choice() {
    let mut fixture = Fixture::new(true);
    for content in [
        json!({"decision":"stop"}),
        json!({"decision":"Разрешить изменение основной ветки"}),
        json!({"decision":"continue","approved":true}),
    ] {
        let result = fixture.push(|_, _| json!({"action":"accept","content":content}));
        assert_eq!(result["status"], "not_pushed");
        assert!(result["manual_command"].is_string());
        assert_eq!(fixture.prompts.len(), 1);
    }
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn refusal_at_every_step_returns_frozen_quoted_command() {
    let mut fixture = Fixture::new(true);
    fixture.arguments["force"] = json!(true);
    for step in 1..=3 {
        let result = fixture.push(|prompt, current| {
            if current.prompts.len() == step {
                json!({"action":"decline"})
            } else {
                Fixture::accept(prompt)
            }
        });
        assert_eq!(result["status"], "not_pushed");
        assert_eq!(fixture.prompts.len(), step);
        let command = result["manual_command"].as_str().unwrap();
        assert!(command.contains(&format!("'{}'", shown(&fixture.repo))));
        assert!(command.contains(&format!("{}:refs/heads/main", fixture.first)));
        assert!(!command.contains("HEAD:"));
        assert!(fixture.remote_refs().is_empty());
    }
}

/// A path the way the checks show it: resolved, and on Windows without the `\\?\` prefix, which
/// the test folders never need.
fn shown(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap().to_str().unwrap().to_owned();
    resolved
        .strip_prefix(r"\\?\")
        .map_or(resolved.clone(), str::to_owned)
}

/// The command a stopped push returns is run as it is, in the shell a person on this system
/// pastes it into, and makes the push the windows would have made.
#[test]
fn the_manual_command_runs_in_the_shell_of_its_system() {
    let mut fixture = Fixture::new(true);
    let result = fixture.push(|_, _| json!({"action":"decline"}));
    assert_eq!(result["status"], "not_pushed", "{result}");
    assert!(fixture.remote_refs().is_empty());
    let command = result["manual_command"].as_str().unwrap();
    let mut shell = if cfg!(windows) {
        let mut shell = Command::new("powershell.exe");
        shell.args(["-NoProfile", "-NonInteractive", "-Command", command]);
        shell
    } else {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", command]);
        shell
    };
    let output = shell
        .env("HOME", &fixture.home)
        .env("GIT_CONFIG_GLOBAL", fixture.home.join("no-global-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_refs(),
        format!("{}\trefs/heads/main", fixture.first)
    );
}

#[test]
fn wrong_final_content_never_executes() {
    let mut fixture = Fixture::new(true);
    for content in [
        json!({}),
        json!({"decision":"stop"}),
        json!({"repository_name":"wrong"}),
        json!({"repository_name":"destination "}),
        json!({"repository_name":""}),
        json!({"repository_name":"destination","approved":true}),
    ] {
        let result = fixture.push(|prompt, _| {
            if prompt["params"]["requestedSchema"]["properties"]["decision"].is_object() {
                Fixture::accept(prompt)
            } else {
                json!({"action":"accept","content":content})
            }
        });
        assert_eq!(result["status"], "not_pushed");
    }
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn source_changes_stop_the_push() {
    let mut fixture = Fixture::new(true);
    let result = fixture.push(|prompt, current| {
        if prompt["params"]["requestedSchema"]["properties"]["repository_name"].is_object() {
            current.git(&["commit", "-q", "--allow-empty", "-m", "changed"]);
        }
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "not_pushed");
    assert!(result["message"].as_str().unwrap().contains("changed"));
}

#[test]
fn remote_changes_stop_the_push() {
    let mut fixture = Fixture::new(true);
    let result = fixture.push(|prompt, current| {
        if prompt["params"]["requestedSchema"]["properties"]["repository_name"].is_object() {
            current.git(&[
                "remote",
                "set-url",
                "origin",
                current.directory.path().join("other.git").to_str().unwrap(),
            ]);
        }
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "not_pushed");
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn lease_rejects_concurrent_remote_update() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/heads/main");
    fixture.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let result = fixture.push(|prompt, current| {
        if prompt["params"]["requestedSchema"]["properties"]["repository_name"].is_object() {
            let oid = current.git(&[
                "commit-tree",
                &format!("{}^{{tree}}", current.first),
                "-p",
                &current.first,
                "-m",
                "concurrent",
            ]);
            current.git(&["update-ref", "refs/heads/competitor", &oid]);
            current.git(&[
                "--git-dir",
                current.remote.to_str().unwrap(),
                "fetch",
                "-q",
                current.repo.to_str().unwrap(),
                "competitor:main",
            ]);
        }
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "failed");
}

#[test]
fn branch_and_tag_deletes() {
    let mut fixture = Fixture::new(true);
    for (reference, kind, steps) in [
        ("refs/heads/feature", "ветка", 1),
        ("refs/tags/v1", "метка", 2),
    ] {
        fixture.seed(reference);
        fixture.arguments =
            json!({"repository":fixture.repo,"destination":reference,"delete":true});
        assert_eq!(fixture.push_accept()["status"], "completed");
        assert_eq!(fixture.prompts.len(), steps);
        assert!(
            fixture.prompts[0]["params"]["message"]
                .as_str()
                .unwrap()
                .contains(kind)
        );
        assert!(
            fixture
                .git(&[
                    "ls-remote",
                    "--refs",
                    fixture.remote.to_str().unwrap(),
                    reference
                ])
                .is_empty()
        );
    }
}

#[test]
fn feature_delete_needs_one_explicit_click() {
    let mut fixture = Fixture::new(true);
    let branch = "refs/heads/feature/cleanup";
    fixture.seed(branch);
    fixture.arguments["destination"] = json!(branch);
    fixture.arguments["delete"] = json!(true);
    let result = fixture.push(|_, _| json!({"action":"decline"}));
    assert_eq!(result["status"], "not_pushed");
    assert!(result["manual_command"].is_string());
    assert!(fixture.remote_refs().contains(branch));
    assert_eq!(fixture.prompts.len(), 1);
    let params = &fixture.prompts[0]["params"];
    let message = params["message"].as_str().unwrap();
    assert!(message.starts_with("Шаг 1 из 1: Удаление ветки"));
    assert!(message.contains("Кнопка «Удалить ветку» выполнит операцию"));
    assert!(message.contains(fixture.remote.to_str().unwrap()));
    let properties = &params["requestedSchema"]["properties"];
    assert_eq!(properties["decision"]["oneOf"][1]["title"], "Удалить ветку");
    assert!(properties.get("repository_name").is_none());
    assert_eq!(fixture.push_accept()["status"], "completed");
    assert_eq!(fixture.prompts.len(), 1);
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn one_click_delete_keeps_a_branch_updated_during_confirmation() {
    let mut fixture = Fixture::new(true);
    let branch = "refs/heads/feature/cleanup";
    fixture.seed(branch);
    fixture.arguments["destination"] = json!(branch);
    fixture.arguments["delete"] = json!(true);

    let result = fixture.push(|prompt, state| {
        state.git(&["commit", "-q", "--allow-empty", "-m", "concurrent update"]);
        state.seed(branch);
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "failed");
    assert_eq!(fixture.prompts.len(), 1);
    let updated = fixture.git(&["rev-parse", "HEAD"]);
    assert_eq!(fixture.remote_refs(), format!("{updated}\t{branch}"));
}

#[test]
fn protected_branch_delete_needs_one_click_and_exact_name() {
    let mut fixture = Fixture::new(true);
    let remote = fixture.remote.to_str().unwrap();
    fixture.git(&[
        "--git-dir",
        remote,
        "symbolic-ref",
        "HEAD",
        "refs/heads/trunk",
    ]);
    fixture.git(&[
        "--git-dir",
        remote,
        "config",
        "receive.denyDeleteCurrent",
        "ignore",
    ]);
    fixture.git(&["config", "--add", "mothership.protectedBranch", "stable"]);
    fixture.git(&[
        "config",
        "--add",
        "mothership.protectedBranch",
        "release/production",
    ]);
    fixture.arguments["delete"] = json!(true);
    for branch in ["main", "master", "trunk", "stable", "release/production"] {
        let reference = format!("refs/heads/{branch}");
        fixture.seed(&reference);
        fixture.arguments["destination"] = json!(reference);
        let result = fixture.push(|prompt, state| {
            assert!(state.remote_refs().contains(&reference));
            if state.prompts.len() == 1 {
                Fixture::accept(prompt)
            } else {
                json!({"action":"accept","content":{"repository_name":"wrong"}})
            }
        });
        assert_eq!(result["status"], "not_pushed");
        assert_eq!(fixture.prompts.len(), 2);
        let first = &fixture.prompts[0]["params"];
        assert!(
            first["message"]
                .as_str()
                .unwrap()
                .starts_with("Шаг 1 из 2: Удаление защищённой ветки")
        );
        assert!(first["requestedSchema"]["properties"]["decision"].is_object());
        assert!(
            fixture.prompts[1]["params"]["requestedSchema"]["properties"]["repository_name"]
                .is_object()
        );
        assert!(fixture.remote_refs().contains(&reference));
        assert_eq!(fixture.push_accept()["status"], "completed");
        assert_eq!(fixture.prompts.len(), 2);
        assert!(!fixture.remote_refs().contains(&reference));
    }
}

#[test]
fn deletion_stops_if_the_remote_does_not_advertise_its_default_branch() {
    let mut fixture = Fixture::new(true);
    let branch = "refs/heads/feature/cleanup";
    fixture.seed(branch);
    fixture.git(&[
        "--git-dir",
        fixture.remote.to_str().unwrap(),
        "update-ref",
        "--no-deref",
        "HEAD",
        &fixture.first,
    ]);
    fixture.arguments["destination"] = json!(branch);
    fixture.arguments["delete"] = json!(true);
    let result = fixture.push_accept();
    assert!(
        result
            .to_string()
            .contains("did not advertise its default branch")
    );
    assert!(fixture.prompts.is_empty());
    assert!(fixture.remote_refs().contains(branch));
}

// Both modes use the same isolated Git refs, requests, and expected stop point.
fn deletion_confirmation_scenario<C>(
    mut fixture: Fixture<C>,
    mut request: impl FnMut(&mut Fixture<C>, bool) -> Value,
) {
    let feature = "refs/heads/feature/example";
    let trunk = "refs/heads/trunk";
    fixture.seed(feature);
    fixture.seed(trunk);
    let remote = fixture.remote.to_str().unwrap();
    fixture.git(&["--git-dir", remote, "symbolic-ref", "HEAD", trunk]);
    // Keep the rehearsal recoverable even if the person approves the final form by accident.
    fixture.git(&["--git-dir", remote, "config", "receive.denyDeletes", "true"]);
    let before = fixture.remote_refs();
    fixture.arguments["delete"] = json!(true);

    for (branch, protected, expected_stop, instruction) in [
        (
            feature,
            false,
            "Confirmation stopped at risk 1",
            "Нажмите «Отменить всю операцию».",
        ),
        (
            trunk,
            true,
            "The final confirmation was declined",
            "Разрешите первый шаг. На втором шаге оставьте имя пустым и нажмите «Отменить всю операцию».",
        ),
    ] {
        fixture.arguments["destination"] = json!(branch);
        fixture.arguments["reason"] = json!(instruction);
        let result = request(&mut fixture, protected);
        assert_eq!(
            fixture.remote_refs(),
            before,
            "Remote refs changed after {branch}"
        );
        assert_eq!(result["status"], "not_pushed", "{result}");
        assert!(
            result["message"].as_str().unwrap().contains(expected_stop),
            "{result}"
        );
    }
}

#[test]
fn cancelling_each_deletion_at_its_final_prompt_keeps_both_branches() {
    deletion_confirmation_scenario(Fixture::new(true), |fixture, protected| {
        let result = fixture.push(|prompt, state| {
            let required = &prompt["params"]["requestedSchema"]["required"];
            match state.prompts.len() {
                1 => {
                    assert_eq!(required, &json!(["decision"]));
                    if protected {
                        Fixture::accept(prompt)
                    } else {
                        json!({"action":"decline"})
                    }
                }
                2 if protected => {
                    assert_eq!(required, &json!(["repository_name"]));
                    json!({"action":"decline"})
                }
                _ => panic!("Unexpected confirmation after cancellation"),
            }
        });
        assert_eq!(fixture.prompts.len(), if protected { 2 } else { 1 });
        result
    });
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "interactive: a person must answer the two deletion requests"]
fn rehearse_deletion_with_native_windows() {
    let binary = std::env::var_os("AGENT_WATCH_TEST_GIT_BIN")
        .map_or_else(
            || PathBuf::from(env!("CARGO_BIN_EXE_agent-watch-git")),
            PathBuf::from,
        )
        .canonicalize()
        .expect("locate the requested AgentWatchGit binary");
    deletion_confirmation_scenario(Fixture::with_client(|_| ()), |fixture, _| {
        eprintln!(
            "{} — {}",
            fixture.arguments["destination"], fixture.arguments["reason"]
        );
        let output = Command::new(&binary)
            .arg("push")
            .arg(fixture.arguments.to_string())
            .current_dir(&fixture.repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &fixture.home)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success(), "Expected a cancellation");
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "CLI did not return its decision: {error}: {}",
                String::from_utf8_lossy(&output.stderr)
            )
        })
    });
}

#[test]
fn a_branch_protected_during_one_click_delete_is_kept() {
    let mut fixture = Fixture::new(true);
    let branch = "refs/heads/feature";
    fixture.seed(branch);
    fixture.arguments["destination"] = json!(branch);
    fixture.arguments["delete"] = json!(true);
    let result = fixture.push(|prompt, state| {
        state.git(&[
            "--git-dir",
            state.remote.to_str().unwrap(),
            "symbolic-ref",
            "HEAD",
            branch,
        ]);
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "not_pushed");
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("branch protection changed")
    );
    assert_eq!(fixture.prompts.len(), 1);
    assert!(fixture.remote_refs().contains(branch));
}

#[test]
fn config_changes_during_remote_head_lookup_stop_one_click_delete() {
    for key in ["include.path", "remote.origin.url"] {
        let mut fixture = Fixture::new(false);
        let branch = "refs/heads/feature/cleanup";
        fixture.seed(branch);
        fixture.arguments["destination"] = json!(branch);
        fixture.arguments["delete"] = json!(true);
        fixture.hook("#!/bin/sh\nexit 1\n");

        let included_config = fixture.directory.path().join("protected-branches");
        fixture.git(&[
            "config",
            "--file",
            included_config.to_str().unwrap(),
            "mothership.protectedBranch",
            "feature/cleanup",
        ]);
        let value = if key == "include.path" {
            included_config
        } else {
            fixture.directory.path().join("changed-destination.git")
        };

        // Git changes the configuration while the checks ask the remote for its default branch.
        let bin = with_fake_git(&mut fixture, Some("config-on-symref"));
        let result = fixture.push(|prompt, _| {
            fs::write(
                bin.join("config-change"),
                format!("{key}\n{}\n", value.display()),
            )
            .unwrap();
            Fixture::accept(prompt)
        });
        assert_eq!(result["status"], "not_pushed", "{key}: {result}");
        assert_eq!(fixture.prompts.len(), 1);
        assert!(fixture.remote_refs().contains(branch));
    }
}

#[test]
fn remote_name_and_hook_lookup_preserved_once() {
    let mut fixture = Fixture::new(true);
    let recorded = fixture.directory.path().join("arguments");
    fixture.hook(&format!("#!/bin/sh\ntest \"$1\" = origin || exit 1\ntest \"$(git remote get-url --push \"$1\")\" = \"$2\" || exit 1\nprintf '%s\\n' \"$1\" \"$2\" >> '{}'\n",recorded.display()));
    assert_eq!(fixture.push_accept()["status"], "completed");
    assert_eq!(
        fs::read_to_string(recorded)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["origin", fixture.remote.to_str().unwrap()]
    );
}

#[test]
fn added_pushurl_cannot_run_hook_twice() {
    let mut fixture = Fixture::new(true);
    let recorded = fixture.directory.path().join("count");
    fixture.hook(&format!(
        "#!/bin/sh\nprintf x >> '{}'\n",
        recorded.display()
    ));
    let result = fixture.push(|prompt, current| {
        if prompt["params"]["requestedSchema"]["properties"]["repository_name"].is_object() {
            current.git(&[
                "config",
                "remote.origin.pushurl",
                current.remote.to_str().unwrap(),
            ]);
        }
        Fixture::accept(prompt)
    });
    let calls = fs::read_to_string(recorded).unwrap_or_default();
    assert!(matches!(
        result["status"].as_str(),
        Some("completed" | "not_pushed")
    ));
    assert_eq!(
        calls,
        if result["status"] == "completed" {
            "x"
        } else {
            ""
        }
    );
}

/// Starts the client with `git` in a folder ahead of PATH: the helper doing `behaviour`, or a
/// file that cannot run. Returns that folder.
fn with_fake_git(fixture: &mut Fixture, behaviour: Option<&str>) -> PathBuf {
    let bin = match behaviour {
        Some(behaviour) => programs::fake_git(fixture.directory.path(), behaviour),
        None => programs::broken_git(fixture.directory.path()),
    };
    let path = programs::path_with(&bin);
    fixture.client = Client::start(&fixture.home, false, true, Some(&path));
    fixture
        .client
        .initialize(&json!({"elicitation":{"form":{}}}));
    bin
}

#[test]
fn a_preparation_failure_names_the_git_command_and_the_reason() {
    let mut fixture = Fixture::new(false);
    with_fake_git(&mut fixture, Some("huge-toplevel"));
    fixture.rejected("`git rev-parse` stopped (Git produced too much output)");
}

#[test]
fn a_git_that_cannot_start_says_so() {
    let mut fixture = Fixture::new(false);
    with_fake_git(&mut fixture, None);
    fixture.rejected("`git check-ref-format` stopped (Git could not be started: ");
}

/// A hook that prints two megabytes, bytes that are no UTF-8 among them, then `end`.
fn talkative(end: &str) -> String {
    format!(
        "#!/bin/sh\nhead -c 2000000 /dev/zero | tr '\\0' x >&2\nprintf '\\377\\376\\n'\nprintf '\\377\\376\\n' >&2\n{end}\n"
    )
}

/// The person has said yes already, so what Git and its hooks print cannot stop the push.
#[test]
fn a_confirmed_push_survives_its_own_output() {
    let mut fixture = Fixture::new(true);
    fixture.hook(&talkative("exit 0"));
    let result = fixture.push_accept();
    assert_eq!(result["status"], "completed", "{result}");
    assert!(fixture.remote_refs().contains(&fixture.first));
}

/// A push Git refuses says why, in the last lines Git printed and without anybody's password.
#[test]
fn a_failed_push_gives_the_end_of_gits_output_without_credentials() {
    let mut fixture = Fixture::new(true);
    fixture.hook(&talkative(
        "echo 'tests failed: https://me:s3cret@example.invalid/r.git' >&2\nexit 1",
    ));
    let result = fixture.push_accept();
    assert_eq!(result["status"], "failed", "{result}");
    let output = result["output"].as_str().unwrap();
    assert!(
        output.contains("tests failed: https://example.invalid/r.git"),
        "{result}"
    );
    assert!(!output.contains("s3cret"), "{result}");
    assert!(output.chars().count() <= 16_000, "{}", output.len());
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn environment_cannot_redirect_git() {
    let mut fixture = Fixture::new(true);
    fixture.client = Client::new(&fixture.home, true);
    fixture
        .client
        .initialize(&json!({"elicitation":{"form":{}}}));
    assert_eq!(fixture.push_accept()["status"], "completed");
    assert!(fixture.remote_refs().contains(&fixture.first));
}

#[test]
fn existing_pushurl_is_reset_once_or_rejected_safely() {
    let mut fixture = Fixture::new(true);
    let recorded = fixture.directory.path().join("count");
    fixture.hook(&format!(
        "#!/bin/sh\nprintf x >> '{}'\n",
        recorded.display()
    ));
    fixture.git(&[
        "config",
        "remote.origin.pushurl",
        fixture.remote.to_str().unwrap(),
    ]);
    let result = fixture.push_accept();
    if result["status"] == "not_pushed" {
        assert!(
            result["message"]
                .as_str()
                .unwrap()
                .contains("cannot reset an existing pushurl")
        );
        assert!(!recorded.exists());
    } else {
        assert_eq!(result["status"], "completed");
        assert_eq!(fs::read_to_string(recorded).unwrap(), "x");
    }
}

#[test]
fn pinned_destination_survives_config_change_inside_hook() {
    let mut fixture = Fixture::new(true);
    let other = fixture.directory.path().join("other.git");
    fixture.git(&["init", "-q", "--bare", other.to_str().unwrap()]);
    fixture.hook(&format!(
        "#!/bin/sh\ngit remote set-url origin '{}'\n",
        other.display()
    ));
    assert_eq!(fixture.push_accept()["status"], "completed");
    assert!(fixture.remote_refs().contains(&fixture.first));
    assert!(
        fixture
            .git(&["ls-remote", other.to_str().unwrap()])
            .is_empty()
    );
}

#[test]
fn noop_needs_no_confirmation_or_push() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/heads/main");
    fixture.rejected("no push is needed");
}

#[test]
fn replace_objects_cannot_disguise_rewrite() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/heads/main");
    let tree = format!("{}^{{tree}}", fixture.first);
    let unrelated = fixture.git(&["commit-tree", &tree, "-m", "unrelated"]);
    let replacement = fixture.git(&[
        "commit-tree",
        &tree,
        "-p",
        &fixture.first,
        "-m",
        "replacement",
    ]);
    fixture.git(&["replace", &unrelated, &replacement]);
    fixture.arguments["source"] = json!(unrelated);
    fixture.rejected("preserve existing history");
}

#[test]
fn legacy_grafts_rejected() {
    let mut fixture = Fixture::new(true);
    fs::write(
        fixture.repo.join(".git/info/grafts"),
        format!("{}\n", fixture.first),
    )
    .unwrap();
    fixture.rejected("Legacy Git grafts");
}

#[test]
fn normal_push_rejects_history_and_tag_replacement() {
    let mut fixture = Fixture::new(true);
    fixture.seed("refs/heads/main");
    fixture.git(&["checkout", "-q", "--orphan", "different"]);
    fixture.git(&["commit", "-q", "--allow-empty", "-m", "unrelated"]);
    fixture.rejected("preserve existing history");
    fixture.seed("refs/tags/v1");
    fixture.git(&["commit", "-q", "--allow-empty", "-m", "new tag"]);
    fixture.arguments["destination"] = json!("refs/tags/v1");
    fixture.rejected("Replacing an existing tag");
}

#[test]
fn bad_arguments_rejected() {
    let mut fixture = Fixture::new(true);
    let original = fixture.arguments.clone();
    for change in [
        json!({"approved":true}),
        json!({"destination":"main"}),
        json!({"destination":"refs/heads/*"}),
        json!({"remote":"--mirror"}),
        json!({"force":"true"}),
        json!({"repository":"."}),
        json!({"delete":true,"force":true}),
        json!({"delete":true,"source":"HEAD"}),
        json!({"source":""}),
        json!({"source":null}),
        json!({"reason":""}),
        json!({"reason":"first\nsecond"}),
        json!({"reason":"x".repeat(201)}),
        json!({"repository":format!("{}\n",fixture.repo.display())}),
    ] {
        fixture.arguments = original.clone();
        for (key, value) in change.as_object().unwrap() {
            fixture.arguments[key] = value.clone();
        }
        fixture.rejected("");
    }
}

#[test]
fn multiple_urls_and_rewrites_rejected() {
    let mut fixture = Fixture::new(true);
    fixture.git(&[
        "remote",
        "set-url",
        "--add",
        "--push",
        "origin",
        fixture.remote.to_str().unwrap(),
    ]);
    fixture.git(&[
        "remote",
        "set-url",
        "--add",
        "--push",
        "origin",
        "/tmp/another.git",
    ]);
    fixture.rejected("Exactly one push URL");
    fixture.git(&["config", "--unset-all", "remote.origin.pushurl"]);
    fixture.git(&[
        "config",
        "url.ssh://git@example.invalid/.insteadOf",
        "https://example.invalid/",
    ]);
    fixture.rejected("Custom URL rewrites");
}

#[test]
fn custom_transport_rejected() {
    let mut fixture = Fixture::new(true);
    fixture.git(&["config", "remote.origin.vcs", "https"]);
    fixture.rejected("transport commands are unsupported");
}

#[test]
fn real_stdio_round_trip_then_refusal() {
    let mut fixture = Fixture::new(true);
    fixture.client.send(json!({"id":3,"method":"tools/list"}));
    assert!(fixture.client.read().to_string().contains("push_once"));
    fixture.client.call(&fixture.arguments);
    let prompt = fixture.client.read();
    assert_eq!(prompt["method"], "elicitation/create");
    fixture
        .client
        .send(json!({"id":prompt["id"],"result":{"action":"decline"}}));
    let result = fixture.client.result();
    assert_eq!(result["status"], "not_pushed");
    assert!(result.get("manual_command").is_some());
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn duplicate_or_wrong_response_cannot_skip_a_confirmation() {
    let mut fixture = Fixture::new(true);
    fixture.client.call(&fixture.arguments);
    let first = fixture.client.read();
    let reply =
        json!({"id":first["id"],"result":{"action":"accept","content":{"decision":"continue"}}});
    fixture.client.send(reply.clone());
    let last = fixture.client.read();
    assert_ne!(first["id"], last["id"]);
    fixture.client.send(reply);
    fixture.client.send(json!({"id":"wrong","result":{"action":"accept","content":{"repository_name":"destination"}}}));
    fixture
        .client
        .send(json!({"id":last["id"],"result":{"action":"cancel"}}));
    assert_eq!(fixture.client.result()["status"], "not_pushed");
}

#[test]
fn cancellation_while_waiting_returns_a_manual_command() {
    let mut fixture = Fixture::new(true);
    fixture.client.call(&fixture.arguments);
    fixture.client.read();
    fixture
        .client
        .send(json!({"method":"notifications/cancelled","params":{"requestId":2}}));
    let result = fixture.client.result();
    assert_eq!(result["status"], "not_pushed");
    assert!(result.get("manual_command").is_some());
}

#[test]
fn unsupported_client_and_uninitialized_calls_fail_closed() {
    let mut fixture = Fixture::new(false);
    fixture.client.call(&fixture.arguments);
    assert!(fixture.client.read().get("error").is_some());
    fixture.client.initialize(&json!({}));
    fixture.client.call(&fixture.arguments);
    let result = fixture.client.result();
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("does not support")
    );
    assert!(result.get("manual_command").is_some());
}

#[test]
fn disconnect_while_waiting_cancels_without_a_push() {
    let mut fixture = Fixture::new(true);
    fixture.client.call(&fixture.arguments);
    fixture.client.read();
    fixture.client.input = None;
    fixture.client.wait();
    assert!(fixture.remote_refs().is_empty());
}

#[test]
fn concurrent_calls_cannot_share_the_confirmation() {
    let mut fixture = Fixture::new(true);
    fixture.client.call(&fixture.arguments);
    let prompt = fixture.client.read();
    fixture.client.send(json!({"id":3,"method":"tools/call","params":{"name":"push_once","arguments":fixture.arguments}}));
    let busy = fixture.client.read();
    assert_eq!(busy["id"], 3);
    assert!(busy.get("error").is_some());
    fixture
        .client
        .send(json!({"id":prompt["id"],"result":{"action":"decline"}}));
    assert_eq!(fixture.client.result()["status"], "not_pushed");
}

#[cfg(unix)]
#[test]
fn stalled_output_cannot_prevent_signal_cleanup() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(false);
    let mut input = fixture.client.input.take().unwrap();
    let writer = thread::spawn(move || {
        for number in 100..10100 {
            if writeln!(
                input,
                "{}",
                json!({"jsonrpc":"2.0","id":number,"method":"ping"})
            )
            .and_then(|()| input.flush())
            .is_err()
            {
                break;
            }
        }
    });
    thread::sleep(Duration::from_millis(200));
    if let Err(error) = kill(
        Pid::from_raw(i32::try_from(fixture.client.child.id()).unwrap()),
        Signal::SIGTERM,
    ) {
        assert_eq!(error, Errno::ESRCH);
    }
    fixture.client.wait();
    writer.join().unwrap();
    fixture.hook_stopped(&hook);
}

#[test]
fn disconnect_after_git_starts_stops_its_pre_push_hook() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(true);
    fixture.client.input = None;
    fixture.client.wait();
    fixture.hook_stopped(&hook);
}

#[cfg(unix)]
#[test]
fn terminating_the_server_cancels_its_detached_push() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(true);
    fixture.client.signal(Signal::SIGTERM);
    fixture.client.wait();
    fixture.hook_stopped(&hook);
}

/// A client on Windows ends its server with `TerminateProcess`, which the server cannot see:
/// the job Git runs in ends Git and its hook when the server's handle to it closes.
#[cfg(windows)]
#[test]
fn killing_the_server_cancels_its_detached_push() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(true);
    fixture.client.child.kill().unwrap();
    fixture.client.child.wait().unwrap();
    fixture.hook_stopped(&hook);
}

#[cfg(unix)]
#[test]
fn hangup_of_the_server_cancels_its_detached_push() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(true);
    fixture.client.signal(Signal::SIGHUP);
    fixture.client.wait();
    fixture.hook_stopped(&hook);
}

#[cfg(unix)]
#[test]
fn eof_then_sigterm_cannot_interrupt_cleanup() {
    let mut fixture = Fixture::new(false);
    let hook = fixture.ignoring_hook(false);
    fixture.client.input = None;
    thread::sleep(Duration::from_millis(150));
    let _ = kill(
        Pid::from_raw(i32::try_from(fixture.client.child.id()).unwrap()),
        Signal::SIGTERM,
    );
    fixture.client.wait();
    fixture.hook_stopped(&hook);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "opens real macOS windows; run explicitly without answering them"]
fn native_window_cancellation_disconnect_and_server_death_never_push() {
    for stop in ["cancel", "disconnect", "kill"] {
        let mut fixture = Fixture::new(false);
        fixture.client = Client::start(&fixture.home, false, false, None);
        fixture.client.initialize(&json!({}));
        fixture.arguments["reason"] =
            json!("Автоматическая проверка отмены: не отвечайте, окно закроется само.");
        fixture.client.call(&fixture.arguments);
        let deadline = Instant::now() + Duration::from_secs(10);
        let pid = loop {
            let children = Command::new("pgrep")
                .args(["-P", &fixture.client.child.id().to_string()])
                .output()
                .unwrap();
            let mut window = None;
            for pid in String::from_utf8(children.stdout)
                .unwrap()
                .split_whitespace()
            {
                let output = Command::new("ps")
                    .args(["-o", "command=", "-p", pid])
                    .output()
                    .unwrap();
                if String::from_utf8(output.stdout)
                    .unwrap()
                    .contains("--confirmation-window")
                {
                    window = Some(pid.parse::<i32>().unwrap());
                    break;
                }
            }
            if let Some(pid) = window {
                break pid;
            }
            assert!(
                Instant::now() < deadline,
                "native window child did not start: {stop}"
            );
            thread::sleep(Duration::from_millis(10));
        };
        // Let the actual helper enter AppKit and start its parent watchdog.
        thread::sleep(Duration::from_millis(200));
        let before = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let before = String::from_utf8(before.stdout).unwrap();
        assert!(
            !before.trim().is_empty() && !before.trim().starts_with('Z'),
            "window exited before {stop}; lifecycle was not exercised"
        );
        match stop {
            "cancel" => {
                fixture
                    .client
                    .send(json!({"method":"notifications/cancelled","params":{"requestId":2}}));
                let result = fixture.client.result();
                assert_eq!(result["status"], "not_pushed", "{result}");
                assert!(result.get("manual_command").is_some());
            }
            "disconnect" => {
                fixture.client.input = None;
                fixture.client.wait();
            }
            "kill" => {
                fixture.client.signal(Signal::SIGKILL);
                fixture.client.child.wait().unwrap();
            }
            _ => unreachable!(),
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let status = Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let status = String::from_utf8(status.stdout).unwrap();
            if status.trim().is_empty() || status.trim().starts_with('Z') {
                break;
            }
            assert!(Instant::now() < deadline, "window survived {stop}: {pid}");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(fixture.remote_refs().is_empty(), "Git ran after {stop}");
    }
}

impl<C> Fixture<C> {
    /// Writes the branch types the way the app does, into the home the CLI runs with.
    fn branch_types(&self, text: &str) {
        let path = self
            .home
            .join("Library/Application Support/AgentWatch/git-branch-types.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

const TYPES: &str = r#"{"version":1,"types":[
    {"name":"Drafts","patterns":["agent/*"],"level":"none"},
    {"name":"Features","patterns":["feature/*"],"level":"click"},
    {"name":"Releases","patterns":["release/*"],"level":"name"},
    {"name":"Locked","patterns":["locked/*"],"level":"forbid"}]}"#;

/// The answers that would carry any operation through, and the number of windows it took.
fn run_level(fixture: &mut Fixture, branch: &str, delete: bool) -> (Value, usize) {
    let reference = format!("refs/heads/{branch}");
    fixture.seed(&reference);
    fixture.arguments = if delete {
        json!({"repository":fixture.repo,"destination":reference,"delete":true})
    } else {
        fixture.git(&["commit", "-q", "--allow-empty", "-m", branch]);
        json!({"repository":fixture.repo,"destination":reference,"force":true})
    };
    let result = fixture.push_accept();
    (result, fixture.prompts.len())
}

#[test]
fn each_level_asks_for_its_own_windows() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(TYPES);
    for delete in [false, true] {
        for (branch, windows) in [("agent/x", 0), ("feature/x", 1), ("release/x", 2)] {
            let (result, prompts) = run_level(&mut fixture, branch, delete);
            assert_eq!(result["status"], "completed", "{branch} {delete}: {result}");
            assert_eq!(prompts, windows, "{branch} delete={delete}");
        }
        let (result, prompts) = run_level(&mut fixture, "locked/x", delete);
        assert_eq!(result["status"], "not_pushed", "{result}");
        assert_eq!(prompts, 0);
        let message = result["message"].as_str().unwrap();
        assert!(message.contains("branch rule 'Locked'"), "{message}");
        assert!(message.contains("no window was shown"), "{message}");
        assert!(result["manual_command"].is_string());
    }
    assert!(!fixture.remote_refs().contains("refs/heads/agent/x"));
    assert!(fixture.remote_refs().contains("refs/heads/locked/x"));
}

#[test]
fn edited_defaults_change_windows_and_protect_only_the_selected_operation() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(include_str!("fixtures/branch-rules-defaults.json"));

    for (branch, windows) in [("main", 0), ("feature/new", 1)] {
        let destination = format!("refs/heads/{branch}");
        fixture.arguments = json!({"repository":fixture.repo,"destination":destination});
        let result = fixture.push_accept();
        assert_eq!(result["status"], "completed", "{result}");
        assert_eq!(fixture.prompts.len(), windows);
        assert!(fixture.remote_refs().contains(&destination));
        if windows == 1 {
            assert_eq!(
                fixture.prompts[0]["params"]["requestedSchema"]["properties"]["decision"]["title"],
                "Отправить изменения?"
            );
        }
    }

    let (result, prompts) = run_level(&mut fixture, "main", false);
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(prompts, 1);
    let (result, prompts) = run_level(&mut fixture, "feature/new", false);
    assert_eq!(result["status"], "not_pushed", "{result}");
    assert_eq!(prompts, 0);
    let (result, prompts) = run_level(&mut fixture, "main", true);
    assert_eq!(result["status"], "not_pushed", "{result}");
    assert_eq!(prompts, 0);
    assert!(fixture.remote_refs().contains("refs/heads/main"));
    let (result, prompts) = run_level(&mut fixture, "feature/new", true);
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(prompts, 2);

    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-defaults.json")).unwrap();
    rules["protectedBranches"]["delete"] = json!("click");
    fixture.branch_types(&rules.to_string());
    let (result, prompts) = run_level(&mut fixture, "main", true);
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(prompts, 1);
    assert!(
        fixture.prompts[0]["params"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Шаг 1 из 1: Удаление защищённой ветки")
    );
}

#[test]
fn a_click_level_force_push_runs_from_its_only_window() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(TYPES);
    let (result, prompts) = run_level(&mut fixture, "feature/one-window", false);
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(prompts, 1);
    let params = &fixture.prompts[0]["params"];
    let message = params["message"].as_str().unwrap();
    assert!(
        message.starts_with("Шаг 1 из 1: Принудительная отправка"),
        "{message}"
    );
    assert!(message.contains("Тип ветки: Features"), "{message}");
    assert!(message.contains("Версия кода: HEAD"), "{message}");
    assert!(message.contains("Кнопка «Перезаписать историю ветки» выполнит операцию"));
    let decision = &params["requestedSchema"]["properties"]["decision"];
    assert_eq!(decision["oneOf"][1]["title"], "Перезаписать историю ветки");
    assert!(params["requestedSchema"]["properties"]["repository_name"].is_null());
}

#[test]
fn the_floor_keeps_the_repository_name_whatever_the_type_says() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(
        r#"{"version":1,"types":[{"name":"Everything","patterns":["*"],"level":"none"}]}"#,
    );
    fixture.git(&["config", "--add", "mothership.protectedBranch", "stable"]);
    let remote = fixture.remote.to_str().unwrap().to_owned();
    fixture.git(&[
        "--git-dir",
        &remote,
        "symbolic-ref",
        "HEAD",
        "refs/heads/trunk",
    ]);
    for (destination, delete, windows) in [
        ("refs/heads/main", true, 2),
        ("refs/heads/master", true, 2),
        ("refs/heads/trunk", true, 2),
        ("refs/heads/trunk", false, 2),
        ("refs/heads/stable", true, 2),
        ("refs/tags/v1", true, 2),
        ("refs/heads/main", false, 3),
        ("refs/heads/stable", false, 2),
        ("refs/tags/v2", false, 2),
    ] {
        fixture.seed(destination);
        fixture.git(&["commit", "-q", "--allow-empty", "-m", destination]);
        fixture.arguments = json!({"repository":fixture.repo,"destination":destination});
        fixture.arguments[if delete { "delete" } else { "force" }] = json!(true);
        let result = fixture.push(|prompt, _| {
            if prompt["params"]["requestedSchema"]["properties"]["decision"].is_object() {
                Fixture::accept(prompt)
            } else {
                json!({"action":"decline"})
            }
        });
        assert_eq!(result["status"], "not_pushed", "{destination}: {result}");
        assert_eq!(
            fixture.prompts.len(),
            windows,
            "{destination} delete={delete}"
        );
        let last = &fixture.prompts[windows - 1]["params"]["requestedSchema"]["properties"];
        assert!(last["repository_name"].is_object(), "{destination}");
        assert!(fixture.remote_refs().contains(destination), "{destination}");
    }
}

/// A disk that ignores letter case keeps `TRUNK` in the file of `trunk`, so the floor holds in
/// any case. Nothing is seeded under the other spelling: on such a disk it would be the same ref.
#[test]
fn the_floor_ignores_letter_case() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(
        r#"{"version":1,"types":[{"name":"Everything","patterns":["*"],"level":"none"}]}"#,
    );
    fixture.git(&["config", "--add", "mothership.protectedBranch", "stable"]);
    let remote = fixture.remote.to_str().unwrap().to_owned();
    fixture.git(&[
        "--git-dir",
        &remote,
        "symbolic-ref",
        "HEAD",
        "refs/heads/trunk",
    ]);
    fixture.seed("refs/heads/trunk");
    for (destination, windows) in [
        ("refs/heads/TRUNK", 2),
        ("refs/heads/Stable", 2),
        ("refs/heads/Main", 3),
    ] {
        fixture.git(&["commit", "-q", "--allow-empty", "-m", destination]);
        fixture.arguments =
            json!({"repository":fixture.repo,"destination":destination,"force":true});
        let result = fixture.push(|prompt, _| {
            if prompt["params"]["requestedSchema"]["properties"]["decision"].is_object() {
                Fixture::accept(prompt)
            } else {
                json!({"action":"decline"})
            }
        });
        assert_eq!(result["status"], "not_pushed", "{destination}: {result}");
        assert_eq!(fixture.prompts.len(), windows, "{destination}");
        let last = &fixture.prompts[windows - 1]["params"]["requestedSchema"]["properties"];
        assert!(last["repository_name"].is_object(), "{destination}");
    }
}

#[test]
fn the_first_matching_type_decides() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(
        r#"{"version":1,"types":[
            {"name":"Drafts","patterns":["agent/*"],"level":"none"},
            {"name":"Everything","patterns":["*"],"level":"forbid"}]}"#,
    );
    let (result, prompts) = run_level(&mut fixture, "agent/first", true);
    assert_eq!((result["status"].as_str(), prompts), (Some("completed"), 0));
    let (result, prompts) = run_level(&mut fixture, "other/second", true);
    assert_eq!(
        (result["status"].as_str(), prompts),
        (Some("not_pushed"), 0)
    );
    assert!(result["message"].as_str().unwrap().contains("'Everything'"));
}

#[test]
fn without_a_readable_table_branches_keep_their_windows() {
    for table in [None, Some("{"), Some(r#"{"version":1,"types":[]}"#)] {
        let mut fixture = Fixture::new(true);
        if let Some(table) = table {
            fixture.branch_types(table);
        }
        let (result, prompts) = run_level(&mut fixture, "agent/x", true);
        assert_eq!((result["status"].as_str(), prompts), (Some("completed"), 1));
        assert!(
            !fixture.prompts[0]["params"]["message"]
                .as_str()
                .unwrap()
                .contains("Тип ветки")
        );
        let (result, prompts) = run_level(&mut fixture, "agent/y", false);
        assert_eq!((result["status"].as_str(), prompts), (Some("completed"), 2));
    }
}

#[test]
fn a_project_rule_only_raises_a_type() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(TYPES);
    for branch in ["agent/kept", "feature/kept", "locked/kept"] {
        fixture.git(&["config", "--add", "mothership.protectedBranch", branch]);
    }
    for (branch, windows) in [("agent/kept", 2), ("feature/kept", 2)] {
        let (result, prompts) = run_level(&mut fixture, branch, true);
        assert_eq!(result["status"], "completed", "{result}");
        assert_eq!(prompts, windows, "{branch}");
    }
    let (result, prompts) = run_level(&mut fixture, "locked/kept", true);
    assert_eq!(
        (result["status"].as_str(), prompts),
        (Some("not_pushed"), 0)
    );
}

#[test]
fn a_level_raised_during_the_window_stops_the_push() {
    let mut fixture = Fixture::new(true);
    fixture.branch_types(TYPES);
    let branch = "refs/heads/feature/raised";
    fixture.seed(branch);
    fixture.arguments = json!({"repository":fixture.repo,"destination":branch,"delete":true});
    let result = fixture.push(|prompt, state| {
        state.branch_types(&TYPES.replace(r#""click""#, r#""forbid""#));
        Fixture::accept(prompt)
    });
    assert_eq!(result["status"], "not_pushed", "{result}");
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("changed during confirmation")
    );
    assert!(fixture.remote_refs().contains(branch));
}

/// The direct executor follows the switch, as the hook does: on, a repository rule forbids the
/// deletion without a window; off, the deletion runs without one (ADR-0044).
#[test]
fn the_direct_executor_follows_the_protection_switch() {
    let fixture = Fixture::new(false);
    let branch = "agent/kept";
    let reference = format!("refs/heads/{branch}");
    fixture.seed(&reference);
    let before = fixture.remote_refs();
    let common = shown(&fixture.repo.join(".git"));
    let mut rules: Value =
        serde_json::from_str(include_str!("fixtures/branch-rules-v2.json")).unwrap();
    let entries = rules["repositories"]["/work/agent-watch/.git"].take();
    rules["repositories"] = json!({common: entries});
    let request = json!({"repository":fixture.repo,"destination":reference,"delete":true});
    let run = |enabled: bool| -> (bool, Value) {
        let mut rules = rules.clone();
        rules["enabled"] = json!(enabled);
        fixture.branch_types(&rules.to_string());
        let output = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
            .args(["push", &request.to_string()])
            .env("HOME", &fixture.home)
            .output()
            .unwrap();
        let result = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        (output.status.success(), result)
    };

    let (succeeded, result) = run(true);
    assert!(!succeeded);
    assert_eq!(result["status"], "not_pushed", "{result}");
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("branch rule 'Keep draft'"),
        "{result}"
    );
    assert_eq!(fixture.remote_refs(), before);

    let (succeeded, result) = run(false);
    assert!(succeeded, "{result}");
    assert_eq!(result["status"], "completed", "{result}");
    assert!(!fixture.remote_refs().contains(&reference));
}
