use crate::machine::*;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How many seconds to wait for what starts an agent. Before that the app reads the whole program to
/// check its signature, and macOS looks over one that is new to it.
const SLOW: u64 = 180;
const PROMPT: &str = "Run the fixture command once.";
/// Long enough for the app to ask for the plan's limits, which it does while a session works.
const COMMAND: &str = "sleep 110";
/// What the stand-ins for a program from the command line write down when they are started.
const STARTED: &str = "started-from-the-command-line.txt";

struct Suite {
    share: PathBuf,
    out: PathBuf,
    home: PathBuf,
    app: PathBuf,
    ax: PathBuf,
    /// Claude Code's version before the update and after it.
    versions: [String; 2],
}

/// A process of this check that ends with it.
struct Started(Child);
impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Suite {
    // MARK: The app

    fn pid(&self) -> R<String> {
        pid_of(&self.app.join("Contents/MacOS/AgentWatch")).ok_or("Agent Watch does not run".into())
    }
    fn open(&self) -> R {
        checked(Command::new("open").arg(&self.app))
    }
    fn ax(&self, command: &str, args: &[&str]) -> R<String> {
        let pid = self.pid()?;
        output(cmd(&self.ax, &[command, &pid]).args(args))
            .map_err(|e| format!("{command} {}: {e}", args.join(" · ")))
    }
    fn text(&self) -> String {
        self.pid()
            .map(|pid| window_text(&self.ax, &pid).0)
            .unwrap_or_default()
    }
    fn click(&self, label: &str) -> R {
        self.ax("click", &[label]).map(drop)
    }
    fn click_under(&self, label: &str, below: &str) -> R {
        self.ax("click", &[label, below]).map(drop)
    }
    fn says(&self, seconds: u64, pattern: &str) -> R {
        let pattern = regex(pattern)?;
        wait(seconds, || pattern.is_match(&self.text()))
            .map_err(|e| format!("The window never said “{pattern}”: {e}"))
    }
    fn silent(&self, pattern: &str) -> R {
        absent(&self.ax, &self.pid()?, &regex(pattern)?)
    }
    /// Opens a page of the settings as a person does, from another one, so that it is read anew.
    fn page(&self, title: &str) -> R {
        self.ax("page", &["General"])?;
        self.ax("page", &[title])?;
        thread::sleep(Duration::from_millis(700));
        Ok(())
    }
    fn program(&self, agent: &str) -> R<String> {
        self.ax("value", &["", agent])
    }
    fn chosen(&self, agent: &str, expected: &str) -> R {
        let mut last = String::new();
        wait(45, || {
            last = self.program(agent).unwrap_or_default();
            last.trim() == expected
        })
        .map_err(|_| format!("{agent}: “{}” is chosen, not “{expected}”", last.trim()))
    }

    // MARK: What it wrote

    fn json(&self, path: &str) -> R<Value> {
        self.json_at(&self.home.join(path))
    }
    fn json_at(&self, file: &Path) -> R<Value> {
        let data = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", file.display()))
    }
    fn log(&self) -> String {
        fs::read_to_string(
            self.home
                .join("Library/Application Support/AgentWatch/event-debug.log"),
        )
        .unwrap_or_default()
    }
    /// A line of the event log written after the first `from` bytes of it.
    fn logged(&self, from: usize, seconds: u64, pattern: &str) -> R {
        let pattern = regex(pattern)?;
        wait(seconds, || {
            self.log()
                .get(from..)
                .is_some_and(|new| pattern.is_match(new))
        })
        .map_err(|e| format!("The event log has no “{pattern}”: {e}"))
    }
    /// The hooks Codex trusts, by its own names for them.
    fn trusted(&self) -> Vec<String> {
        let config = fs::read_to_string(self.home.join(".codex/config.toml")).unwrap_or_default();
        config
            .lines()
            .filter(|line| line.starts_with("[hooks.state.") && line.contains("hooks.json:"))
            .map(str::to_owned)
            .collect()
    }
    /// The place of Agent Watch's group among the groups of an event.
    fn place(&self, event: &str, marker: &str) -> R<Option<usize>> {
        let hooks = self.json(".codex/hooks.json")?;
        Ok(hooks["hooks"][event]
            .as_array()
            .and_then(|groups| groups.iter().position(|g| g.to_string().contains(marker))))
    }

    // MARK: The agents

    fn claude(&self, version: &str) -> R<PathBuf> {
        let folder = self
            .home
            .join("Library/Application Support/Claude/claude-code")
            .join(version);
        super::claude_program(&folder).ok_or(format!("No program in {}", folder.display()))
    }
    fn codex(&self) -> PathBuf {
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli")
    }
    fn model(&self, client: &str) -> R<(Started, String)> {
        let mut child = io(cmd(self.home.join("model"), &["model", client])
            .args(["--command", COMMAND, "--prompt", PROMPT])
            .stdout(Stdio::piped())
            .spawn())?;
        let stdout = child.stdout.take().ok_or("The stand-in has no output")?;
        let started = Started(child);
        let mut url = String::new();
        io(BufReader::new(stdout).read_line(&mut url))?;
        // Without an address the agent would turn to the real service.
        if url.trim().is_empty() {
            return Err("The stand-in for the model did not start".into());
        }
        Ok((started, url.trim().to_owned()))
    }
    /// A program from the command line that writes down that it was started, and does nothing.
    fn command_line_program(&self, name: &str) -> R {
        use std::os::unix::fs::PermissionsExt;
        let folder = self.home.join(".local/bin");
        mkdir(&folder)?;
        let program = folder.join(name);
        let log = self.home.join(STARTED);
        io(fs::write(
            &program,
            format!("#!/bin/sh\necho {name} >> '{}'\n", log.display()),
        ))?;
        io(fs::set_permissions(
            program,
            fs::Permissions::from_mode(0o755),
        ))
    }
    fn unpack(&self, archive: &str, into: &Path) -> R {
        mkdir(into)?;
        checked(
            Command::new("tar")
                .arg("-xf")
                .arg(self.share.join(archive))
                .arg("-C")
                .arg(into),
        )
    }
    /// Looks out for a program the app itself starts whose path matches, and says which it was. It
    /// may be gone in two seconds, so the watch begins before what makes the app start it.
    fn watch(&self, seconds: u64, pattern: &str) -> R<thread::JoinHandle<R<String>>> {
        let app = self.pid()?;
        let matching = regex(pattern)?;
        let missing = format!("The app started no “{pattern}” in {seconds} seconds");
        Ok(thread::spawn(move || {
            let begun = Instant::now();
            let (mut last, mut blind) = (begun, Duration::ZERO);
            while begun.elapsed() < Duration::from_secs(seconds) {
                if let Some(found) = child_of(&app, &matching)? {
                    return Ok(found);
                }
                blind = blind.max(last.elapsed());
                last = Instant::now();
                thread::sleep(Duration::from_millis(60));
            }
            // A start shorter than the longest time between two looks may have been missed.
            Err(format!(
                "{missing}; looked at least every {:.1} s",
                blind.as_secs_f64()
            ))
        }))
    }

    /// What the window says and what the app is doing, for a case that failed. Words, not a picture:
    /// a picture makes macOS ask about screen recording, and that question keeps the focus.
    fn describe(&self, case: &str) {
        let mut about = self.text();
        about.push_str("\n== started from the command line\n");
        about.push_str(&fs::read_to_string(self.home.join(STARTED)).unwrap_or_default());
        if let Ok(pid) = self.pid() {
            for mut asked in [
                cmd("ps", &["-axwwo", "pid,ppid,etime,command"]),
                cmd("sudo", &["-n", "sample", &pid, "1"]),
            ] {
                about.push_str("\n== ");
                about.push_str(&output(&mut asked).unwrap_or_else(|error| error));
            }
        }
        let _ = fs::write(self.out.join(format!("{case}.txt")), about);
    }

    // MARK: The cases, in the order a person comes to them

    fn prepare(&self) -> R {
        self.unpack("app.tar", Path::new("/Applications"))?;
        self.unpack("codex.tar", self.codex().parent().ok_or("No folder")?)?;
        mkdir(Path::new("/Applications/Claude.app"))?;
        self.unpack(
            &format!("claude-{}.tar", self.versions[0]),
            &self
                .home
                .join("Library/Application Support/Claude/claude-code"),
        )?;
        for name in ["claude", "codex"] {
            self.command_line_program(name)?;
        }
        // macOS looks a program over at its first start here, up to a minute: not what is checked.
        checked(cmd(self.codex().join("bin/codex"), &["--version"]).stdout(Stdio::null()))?;
        // Another program's hook, for ours to stand after: Codex keeps its trust by the place a hook
        // stands in.
        mkdir(&self.home.join(".codex"))?;
        let foreign = json!({"hooks": {"PreToolUse": [
            {"hooks": [{"type": "command", "command": "/usr/bin/true", "timeout": 3}]},
        ]}});
        io(fs::write(
            self.home.join(".codex/hooks.json"),
            foreign.to_string(),
        ))?;
        // What Claude Code asks a person at its first start, answered; the key is no real one.
        let work = self.home.join("work");
        mkdir(&work)?;
        checked(cmd("git", &["init", "-q"]).arg(&work))?;
        let config = json!({
            "hasCompletedOnboarding": true, "theme": "dark", "autoUpdates": false,
            "lastOnboardingVersion": self.versions[1],
            "customApiKeyResponses": {"approved": ["fixture-only"]},
            "projects": {at(&work)?: {"hasTrustDialogAccepted": true}},
        });
        io(fs::write(
            self.home.join(".claude.json"),
            config.to_string(),
        ))
    }

    fn first_start(&self) -> R {
        self.open()?;
        wait(45, || self.pid().is_ok())?;
        self.says(45, "Connect Agent →")?;
        // The widget and the banners of a fresh login come to rest.
        thread::sleep(Duration::from_secs(10));
        self.click("Connect Agent →")?;
        self.says(45, "Connect your agents")?;
        self.ax("fit", &[])?;
        self.click("Set Up Claude Code")?;
        self.says(45, "Install Connection")?;
        self.click("Install Connection")?;
        self.says(45, "Continue →")?;
        let hooks = self
            .json(".claude/skills/agent-watch/hooks/hooks.json")?
            .to_string();
        for part in ["PreToolUse", "Stop", "AgentWatchSend"] {
            if !hooks.contains(part) {
                return Err(format!("Claude Code's hooks have no {part}"));
            }
        }
        self.click("Finish Later")?;
        self.says(45, "Step-by-step setup")
    }

    fn codex_hooks(&self) -> R {
        self.page("Tooling")?;
        self.click_under("Install", "Codex")?;
        wait(45, || {
            self.place("Stop", "AgentWatchSend")
                .is_ok_and(|place| place.is_some())
        })?;
        match self.place("PreToolUse", "AgentWatchSend")? {
            Some(1) => Ok(()),
            other => Err(format!(
                "The hook went to place {other:?}, not after the others"
            )),
        }
    }

    /// The choice made with the mouse is saved, and it is what gets started.
    fn program_choice(&self) -> R {
        let own = at(&self.home.join(".local/bin/codex"))?.to_owned();
        let version = self.json_at(&self.codex().join("codex-package.json"))?["version"]
            .as_str()
            .ok_or("Codex's package names no version")?
            .to_owned();
        self.chosen("Codex", &format!("Desktop app · {version}"))?;
        self.ax("choose", &[&own, "Codex"])?;
        self.chosen("Codex", &own)?;
        let settings = self.json("Library/Application Support/AgentWatch/settings.json")?;
        if !settings.to_string().contains(&own) {
            return Err("The settings file does not hold the choice".into());
        }
        self.click_under("Trust in Codex…", "Codex")?;
        self.says(SLOW, "Codex did not (answer|start)")?;
        let started = fs::read_to_string(self.home.join(STARTED)).unwrap_or_default();
        if !started.contains("codex") {
            return Err("Another program than the chosen one was started".into());
        }
        self.ax("choose", &[&format!("Desktop app · {version}"), "Codex"])?;
        self.chosen("Codex", &format!("Desktop app · {version}"))
    }

    /// One press in Agent Watch, one in its question, and Codex itself keeps the trust.
    fn codex_trust(&self) -> R {
        self.click_under("Trust in Codex…", "Codex")?;
        self.says(SLOW, "Trust Hooks")?;
        if !self.text().contains("PreToolUse") {
            return Err("The question does not name PreToolUse".into());
        }
        if !self.trusted().is_empty() {
            return Err("Codex trusts hooks before the person said yes".into());
        }
        let from = self.log().len();
        self.click("Trust Hooks")?;
        self.logged(from, SLOW, r"Codex trusts \d+ of Agent Watch's hooks")?;
        let trusted = self.trusted();
        if !trusted.iter().any(|key| key.contains(":pre_tool_use:1:0")) {
            return Err(format!("PreToolUse is not among the trusted: {trusted:?}"));
        }
        if trusted.iter().any(|key| key.contains(":pre_tool_use:0:")) {
            return Err("Another program's hook was trusted too".into());
        }
        self.says(45, "Codex trusts these hooks")
    }

    /// Hooks taken out and installed again come to their old place, between two others by now, so
    /// Codex asks nothing anew.
    fn codex_reinstall(&self) -> R {
        self.page("Tooling")?;
        let before = self.trusted();
        self.click_under("Remove", "Codex")?;
        wait(45, || {
            self.place("Stop", "AgentWatchSend")
                .is_ok_and(|place| place.is_none())
        })?;
        if self.place("PreToolUse", "/usr/bin/true")? != Some(0) {
            return Err("The other program's hook moved".into());
        }
        self.click_under("Install", "Codex")?;
        wait(45, || {
            self.place("PreToolUse", "AgentWatchSend")
                .is_ok_and(|place| place == Some(1))
        })
        .map_err(|_| "The hook did not come back to its place".to_owned())?;
        let from = self.log().len();
        self.click_under("Trust in Codex…", "Codex")?;
        self.logged(from, SLOW, "Codex already trusts Agent Watch's hooks")?;
        if self.trusted() != before {
            return Err("What Codex trusts changed".into());
        }
        Ok(())
    }

    fn git_hooks(&self) -> R {
        self.page("Git Protection")?;
        self.says(45, "Not installed")?;
        self.click_under("Install…", "~/.claude")?;
        self.says(45, "Open a new Claude Code chat")?;
        self.click_under("Install…", "~/.codex")?;
        self.says(45, "Trust in Codex…")?;
        self.click("Trust in Codex…")?;
        self.says(SLOW, "Trust Hooks")?;
        let (from, before) = (self.log().len(), self.trusted().len());
        self.click("Trust Hooks")?;
        self.logged(from, SLOW, "Codex trusts 1 of Agent Watch's hooks")?;
        if self.trusted().len() != before + 1 {
            return Err("Codex did not keep the trust in the Git hook".into());
        }
        let claude = self.json(".claude/settings.json")?;
        if !claude["hooks"]["PreToolUse"].is_array() {
            return Err("Claude Code's settings have no Git hook".into());
        }
        Ok(())
    }

    /// The trust is worth something only when Codex runs the hook: a real turn, a scripted model.
    fn codex_turn(&self) -> R {
        let (_model, url) = self.model("codex")?;
        let provider = format!(
            "model_providers.fixture={{name=\"Local fixture\", base_url=\"{url}/v1\", \
             wire_api=\"responses\", requires_openai_auth=false, supports_websockets=false}}"
        );
        let from = self.log().len();
        let log = io(fs::File::create(self.out.join("codex-turn.log")))?;
        let _codex = Started(io(cmd(self.codex().join("bin/codex"), &["exec"])
            .args(["-c", "model_provider=\"fixture\"", "-c", &provider])
            .args(["-m", "gpt-5.4", "-s", "danger-full-access", PROMPT])
            .current_dir(self.home.join("work"))
            .stdin(Stdio::null())
            .stdout(io(log.try_clone())?)
            .stderr(log)
            .spawn())?);
        self.logged(from, SLOW, r"Codex · \S+ · turnStarted")?;
        self.logged(from, SLOW, r"Codex · \S+ · activityStarted")
    }

    /// Starts a chat of Claude Code in the background, as `claude --bg` does for a person.
    fn claude_chat(&self, url: &str, name: &str) -> R {
        let log = io(fs::File::create(self.out.join(format!("{name}.log"))))?;
        let mut chat = cmd(self.claude(&self.versions[0])?, &["--bg"]);
        chat.args(["--setting-sources", "user", "--strict-mcp-config"])
            .args(["--tools", "Bash", "--allowedTools", "Bash"])
            .args(["--permission-mode", "dontAsk", "--", PROMPT])
            .env("ANTHROPIC_BASE_URL", url)
            .env("ANTHROPIC_API_KEY", "fixture-only")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_AUTOUPDATER", "1")
            .current_dir(self.home.join("work"))
            .stdin(Stdio::null())
            .stdout(io(log.try_clone())?)
            .stderr(log);
        checked(&mut chat)
    }

    /// While a chat works, the app asks Claude Code for the plan's limits, so a turn shows which
    /// program it starts. The new version is there by then but for the end of one file: Claude Desktop
    /// is still downloading it.
    fn claude_turn(&self) -> R {
        let [old, new] = &self.versions;
        let folder = self
            .home
            .join("Library/Application Support/Claude/claude-code");
        self.unpack(&format!("claude-{new}.tar"), &folder)?;
        // Written in place, so that no date the app looks at changes when the rest comes.
        let last = self.claude(new)?.with_file_name("../Info.plist");
        let whole = io(fs::read(&last))?;
        io(fs::write(&last, &whole[..whole.len() / 2]))?;
        let started =
            self.asked_in_a_turn("claude-turn", r"claude-code/[^/]+/.*/MacOS/claude", None)?;
        if !started.contains(&format!("claude-code/{old}/")) {
            return Err(format!("Started from an unfinished download: {started}"));
        }
        // The download is complete now, and nobody restarts Agent Watch for it. It asks once in half
        // an hour, and the machine's clock is nobody's.
        io(fs::write(&last, &whole))?;
        // The background service keeps to the first stand-in's address and refuses another one.
        checked(&mut cmd(self.claude(old)?, &["daemon", "stop", "--any"]))?;
        let ahead = cmd(
            "sudo",
            &["-n", "sh", "-c", "date $(date -v+31M +%m%d%H%M%Y)"],
        );
        let pattern = format!("claude-code/{}/", regex::escape(new));
        self.asked_in_a_turn("claude-second-turn", &pattern, Some(ahead))?;
        self.page("Tooling")?;
        self.chosen("Claude Code", &format!("Desktop app · {new}"))
    }

    /// Runs a turn of its own, since the app asks only while one works, and says what was started.
    fn asked_in_a_turn(&self, name: &str, pattern: &str, then: Option<Command>) -> R<String> {
        let (_model, url) = self.model("claude")?;
        let from = self.log().len();
        let asked = self.watch(SLOW, pattern)?;
        self.claude_chat(&url, name)?;
        self.logged(from, SLOW, r"Claude · \S+ · activityStarted shell")?;
        if let Some(mut then) = then {
            checked(&mut then)?;
        }
        seen(asked)
    }

    /// The ChatGPT app is replaced while Agent Watch runs: gone for a while, then a newer one.
    fn codex_update(&self) -> R {
        let package = self.codex();
        let aside = self.home.join("codex-aside");
        let about = package.join("codex-package.json");
        let mut description = self.json_at(&about)?;
        checked(Command::new("mv").arg(&package).arg(&aside))?;
        self.page("Tooling")?;
        self.chosen("Codex", "Desktop app — not available")?;
        self.says(45, "The chosen program is not available now")?;
        description["version"] = json!("99.0.0");
        io(fs::write(
            aside.join("codex-package.json"),
            description.to_string(),
        ))?;
        checked(Command::new("mv").arg(&aside).arg(&package))?;
        self.page("Tooling")?;
        self.chosen("Codex", "Desktop app · 99.0.0")?;
        self.silent("is not available now")?;
        // And it is the one that starts.
        self.page("Git Protection")?;
        self.click_under("Remove…", "~/.codex")?;
        self.says(45, "Remove Git hook?")?;
        self.click("Remove Hook")?;
        self.says(45, "Not installed")?;
        self.click_under("Install…", "~/.codex")?;
        self.says(45, "Trust in Codex…")?;
        let from = self.log().len();
        let asked = self.watch(SLOW, "codex-cli/")?;
        self.click("Trust in Codex…")?;
        seen(asked)?;
        self.logged(from, SLOW, "Codex already trusts Agent Watch's hooks")
    }

    fn tabs(&self) -> R {
        let chosen = |tab: &str, yes: bool| {
            self.ax("value", &[tab])
                .is_ok_and(|v| (v.trim() == "1") == yes)
        };
        self.click("Projects & Recent")?;
        wait(45, || {
            chosen("Projects & Recent", true) && chosen("Settings", false)
        })
        .map_err(|_| "The chats' tab is not the chosen one".to_owned())?;
        self.silent("Git Protection")?;
        self.click("Settings")?;
        wait(45, || {
            chosen("Settings", true) && chosen("Projects & Recent", false)
        })
        .map_err(|_| "The settings' tab is not the chosen one".to_owned())?;
        self.says(45, "Git Protection")
    }

    /// Quit in the Dock closes the window and leaves the watching; the app's own menu ends it.
    fn quit(&self) -> R {
        let before = self.pid()?;
        // An app that did not answer has not said that its window is closed.
        let shows = |open: bool| {
            self.ax("windows", &[]).is_ok_and(|titles| {
                titles.lines().any(|title| title.starts_with("Agent Watch")) == open
            })
        };
        output(&mut cmd(&self.ax, &["menu", "AgentWatch", "Quit"]))?;
        wait(45, || shows(false)).map_err(|_| "The window stays after Quit".to_owned())?;
        thread::sleep(Duration::from_secs(2));
        if self.pid()? != before {
            return Err("Quit in the Dock ended the process".into());
        }
        self.open()?;
        wait(45, || shows(true)).map_err(|_| "The window does not come back".to_owned())?;
        self.ax("press", &["Quit Agent Watch Completely"])?;
        wait(45, || self.pid().is_err()).map_err(|_| "The app is still running".to_owned())
    }

    fn switched(&self, label: &str) -> R<String> {
        self.ax("switched", &[label]).map(|v| v.trim().to_owned())
    }

    /// The first answer: the page may be on screen before its switches are.
    fn switched_at_last(&self, label: &str) -> R<String> {
        let mut last = Err("The switch was not read".to_owned());
        wait(45, || {
            last = self.switched(label);
            last.is_ok()
        })
        .or_else(|_| last.clone().map(|_| ()))?;
        last
    }

    /// A process that has just started opens its window on the chats.
    fn general_from_the_first_tab(&self) -> R {
        self.open()?;
        wait(45, || self.click("Settings").is_ok())
            .map_err(|_| "The window did not open".to_owned())?;
        // Right after a start of the machine the page takes long to be drawn for the first time.
        let mut last = Ok(());
        wait(120, || {
            last = self.page("General");
            last.is_ok()
        })
        .map_err(|_| last.err().unwrap_or_default())
    }

    /// The switch in the window, and the build replaced as an update replaces it, by one signed
    /// otherwise: so comes the first release with a certificate, and one with a new certificate.
    fn start_at_login(&self) -> R {
        self.open()?;
        wait(45, || self.pid().is_ok())?;
        self.general_from_the_first_tab()?;
        if self.switched_at_last("Start at Login")? != "0" {
            return Err("It is on before anybody turned it on".into());
        }
        self.ax("switch", &["Start at Login"])?;
        wait(45, || {
            self.switched("Start at Login").is_ok_and(|v| v == "1")
        })
        .map_err(|_| "The switch did not turn on".to_owned())?;
        self.ax("press", &["Quit Agent Watch Completely"])?;
        wait(45, || self.pid().is_err())?;
        // It shows as on at once, whatever macOS says. A new process knows only what macOS tells it.
        self.open()?;
        wait(45, || self.pid().is_ok())?;
        self.general_from_the_first_tab()?;
        wait(45, || {
            self.switched("Start at Login").is_ok_and(|v| v == "1")
        })
        .map_err(|_| "macOS did not keep the switch that was turned on".to_owned())?;
        self.ax("press", &["Quit Agent Watch Completely"])?;
        wait(45, || self.pid().is_err())?;
        let signature = |app: &Path| {
            let mut asked = cmd("codesign", &["-dvvv"]);
            asked.arg(app).stderr(Stdio::piped());
            io(asked.output()).map(|o| {
                String::from_utf8_lossy(&o.stderr)
                    .lines()
                    .find(|line| line.starts_with("CDHash="))
                    .map(str::to_owned)
            })
        };
        // Another bundle at the same place, as an update leaves it.
        let next = self.home.join("next.app");
        checked(cmd("ditto", &[]).arg(&self.app).arg(&next))?;
        checked(
            cmd(
                "plutil",
                &[
                    "-replace",
                    "CFBundleShortVersionString",
                    "-string",
                    "99.0.0",
                ],
            )
            .arg(next.join("Contents/Info.plist")),
        )?;
        checked(cmd("codesign", &["--force", "--sign", "-"]).arg(&next))?;
        let before = signature(&self.app)?;
        if before.is_none() || signature(&next)? == before {
            return Err("The new build has the same signature".into());
        }
        io(fs::rename(&self.app, self.home.join("replaced.app")))?;
        io(fs::rename(&next, &self.app))?;
        Ok(())
    }
}

/// Whether macOS starts Agent Watch at login. A restart of the guest is the login.
fn started_by_itself(suite: &Suite) -> R {
    wait(SLOW, || suite.pid().is_ok())
        .map_err(|_| "macOS did not start the app at login".to_owned())?;
    let pid = suite.pid()?;
    let parent = output(&mut cmd("ps", &["-o", "ppid=", "-p", &pid]))?;
    if parent.trim() != "1" {
        return Err(format!(
            "Process {} started the app, not macOS",
            parent.trim()
        ));
    }
    // It came up quietly: nobody asked for its window.
    let titles = || suite.ax("windows", &[]);
    wait(45, || titles().is_ok()).map_err(|_| "The app did not answer".to_owned())?;
    thread::sleep(Duration::from_secs(5));
    if titles()?
        .lines()
        .any(|title| title.starts_with("Agent Watch"))
    {
        return Err("The window opened at login".into());
    }
    suite.general_from_the_first_tab()?;
    // The app shows it as off until macOS has answered.
    let shows = |state: &str| suite.switched("Start at Login").is_ok_and(|v| v == state);
    wait(45, || shows("1")).map_err(|_| "The switch is off after a start at login".to_owned())?;
    // Off again, in the menu this time, and the switch follows.
    suite.ax("press", &["Start at Login"])?;
    wait(45, || suite.page("General").is_ok() && shows("0"))
        .map_err(|_| "The switch did not follow the menu".to_owned())?;
    // The same as after switching on: a new process is asked.
    suite.ax("press", &["Quit Agent Watch Completely"])?;
    wait(45, || suite.pid().is_err())?;
    suite.open()?;
    wait(45, || suite.pid().is_ok())?;
    suite.general_from_the_first_tab()?;
    // Off is also what it shows before macOS has answered, so the answer gets its time.
    thread::sleep(Duration::from_secs(15));
    if suite.switched_at_last("Start at Login")? != "0" {
        return Err("macOS still starts the app at login".into());
    }
    Ok(())
}

/// The command of a child, or of a child's child, of `parent` that matches.
fn child_of(parent: &str, pattern: &Regex) -> R<Option<String>> {
    let table = output(&mut cmd("ps", &["-axwwo", "pid=,ppid=,command="]))?;
    let rows: Vec<(&str, &str, &str)> = table
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
            let (ppid, command) = rest.trim().split_once(char::is_whitespace)?;
            Some((pid, ppid, command.trim()))
        })
        .collect();
    let children: Vec<&str> = rows
        .iter()
        .filter(|row| row.1 == parent)
        .map(|row| row.0)
        .collect();
    Ok(rows
        .iter()
        .find(|row| (row.1 == parent || children.contains(&row.1)) && pattern.is_match(row.2))
        .map(|row| row.2.to_owned()))
}

fn seen(watch: thread::JoinHandle<R<String>>) -> R<String> {
    watch.join().map_err(|_| "The watch failed".to_owned())?
}

pub(super) fn run(args: &[String]) -> R {
    only_in_a_machine("desktop-guest")?;
    let (old, new, restarted) = match args {
        [again] if again == "after-restart" => ("", "", true),
        [old, new] => (old.as_str(), new.as_str(), false),
        _ => {
            return Err(
                "Usage: desktop-guest OLDER_CLAUDE NEWER_CLAUDE | desktop-guest after-restart"
                    .into(),
            );
        }
    };
    let share = PathBuf::from(MOUNTED);
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is missing")?);
    for tool in ["ax", "model"] {
        io(fs::copy(share.join(tool), home.join(tool)))?;
    }
    let out = share.join("out");
    let suite = Suite {
        ax: home.join("ax"),
        app: PathBuf::from("/Applications/AgentWatch.app"),
        versions: [old.to_owned(), new.to_owned()],
        out: out.clone(),
        share,
        home,
    };
    type Case = (&'static str, fn(&Suite) -> R);
    let before: [Case; 12] = [
        ("first-start", Suite::first_start),
        ("codex-hooks", Suite::codex_hooks),
        ("program-choice", Suite::program_choice),
        ("codex-trust", Suite::codex_trust),
        ("git-hooks", Suite::git_hooks),
        ("codex-reinstall", Suite::codex_reinstall),
        ("codex-turn", Suite::codex_turn),
        ("claude-turn-and-update", Suite::claude_turn),
        ("codex-update", Suite::codex_update),
        ("tabs", Suite::tabs),
        ("quit", Suite::quit),
        ("start-at-login", Suite::start_at_login),
    ];
    let after: [Case; 1] = [("started-at-login", started_by_itself)];
    let mut report = if restarted {
        Report::again(&out)?
    } else {
        suite.prepare()?;
        Report::new(&out)?
    };
    let cases: &[Case] = if restarted { &after } else { &before };
    for (name, case) in cases {
        let result = case(&suite);
        let failed = result.is_err();
        if failed {
            suite.describe(name);
        }
        report.record(name, result)?;
        // Every case goes on from what the one before it left.
        if failed {
            break;
        }
    }
    let log = if restarted {
        "event-debug-after-restart.log"
    } else {
        "event-debug.log"
    };
    let _ = fs::write(out.join(log), suite.log());
    if report.failed {
        let _ = cmd("screencapture", &["-x"])
            .arg(out.join("screen.png"))
            .status();
        Err("One or more cases failed".into())
    } else {
        Ok(())
    }
}
