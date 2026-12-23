//! What keeps a check that costs money from starting by itself (`docs/paid-checks.md`): the rules
//! that make Claude Code ask the owner, the runner that starts nothing without the owner's yes, and
//! the rule that no other script starts a real agent. Free: a stand-in takes the agents' place.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn json(path: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(repository().join(path)).unwrap()).unwrap()
}

/// The patterns of the project's `ask` rules for `tool`.
fn asked(tool: &str) -> Vec<String> {
    let settings = json(".claude/settings.json");
    settings["permissions"]["ask"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|rule| rule.as_str()?.strip_prefix(tool)?.strip_prefix('('))
        .map(|rule| rule.strip_suffix(')').unwrap().to_owned())
        .collect()
}

/// `*` stands for any text, as in Claude Code's rules.
fn matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or_default()) else {
        return false;
    };
    let parts: Vec<_> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// Whether the owner is asked about `command` in `tool`. PowerShell's rules ignore case.
fn asks(tool: &str, command: &str) -> bool {
    let folded = |text: &str| {
        if tool == "PowerShell" {
            text.to_lowercase()
        } else {
            text.to_owned()
        }
    };
    asked(tool)
        .iter()
        .any(|pattern| matches(&folded(pattern), &folded(command)))
}

#[test]
fn a_command_that_costs_money_asks_the_owner() {
    let runner = "native/windows-shell/paid/paid-check.ps1";
    for command in [
        format!("powershell -File {runner} -Scenario question -OwnerAgreedToPrompts 1"),
        format!("& './{runner}' -OwnerAgreed 1 -Scenario question"),
        "claude -p 'say hi'".to_owned(),
        "claude --model haiku -p hi".to_owned(),
        "& 'C:/Programs/claude.exe' -p hi".to_owned(),
        "& $claude --print hi".to_owned(),
        "claude --bg 'say hi'".to_owned(),
        "claude 'say hi'".to_owned(),
        "claude \"say hi\"".to_owned(),
        "claude --model haiku 'say hi'".to_owned(),
        "codex -m gpt-5 \"say hi\"".to_owned(),
        "claude -p".to_owned(),
        "codex exec 'say hi'".to_owned(),
        "codex review --base main".to_owned(),
        "codex \"say hi\"".to_owned(),
        "& $codex exec --json hi".to_owned(),
        "CODEX_HOME=/tmp/x /usr/local/bin/codex exec hi".to_owned(),
    ] {
        for tool in ["PowerShell", "Bash"] {
            assert!(
                asks(tool, &command),
                "{tool} runs without asking: {command}"
            );
        }
    }
    assert!(asks("PowerShell", "CLAUDE.EXE -P hi"));
}

#[test]
fn a_free_command_does_not_ask() {
    let runner = "native/windows-shell/paid/paid-check.ps1";
    for command in [
        format!("powershell -File {runner}"),
        format!("powershell -File {runner} -Scenario question"),
        "claude --version".to_owned(),
        "claude agents --json --all".to_owned(),
        "codex --version".to_owned(),
        "codex app-server".to_owned(),
        "cargo test --locked --manifest-path native/core/Cargo.toml".to_owned(),
    ] {
        for tool in ["PowerShell", "Bash"] {
            assert!(!asks(tool, &command), "{tool} asks about: {command}");
        }
    }
}

fn scripts(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !["target", "paid", "build", "node_modules", "worktrees"].contains(&name.as_str()) {
                scripts(&path, found);
            }
        } else if [".ps1", ".sh", ".py"].iter().any(|end| name.ends_with(end))
            || folder.ends_with(".githooks")
        {
            found.push(path);
        }
    }
}

/// What only a start of an agent with a prompt says, where a script hands its words over one by one.
const WORDS_OF_A_START: [&str; 6] = [
    "'-p'",
    "\"-p\"",
    "'exec'",
    "\"exec\"",
    "--allowedTools",
    "--permission-mode",
];

/// Whether a line of a script starts a real agent.
fn starts_an_agent(line: &str) -> bool {
    let folded = line.to_lowercase();
    asks("PowerShell", line)
        || ((folded.contains("claude") || folded.contains("codex"))
            && WORDS_OF_A_START.iter().any(|word| line.contains(word)))
}

/// A rule sees the command, not what a script does, so a script that starts an agent past the
/// runner would cost money without a word.
#[test]
fn no_other_script_starts_a_real_agent() {
    let mut found = Vec::new();
    for folder in ["native", "scripts", ".githooks", ".claude"] {
        scripts(&repository().join(folder), &mut found);
    }
    assert!(found.len() > 10, "the scripts were not found");
    // Lines of the scripts the paid scenarios were once started by.
    assert!(starts_an_agent(
        "Start-Process $claude -ArgumentList '-p', '\"hi\"'"
    ));
    assert!(starts_an_agent(
        "Start-Process conhost -ArgumentList \"`\"$claude`\" --permission-mode default hi\""
    ));
    assert!(starts_an_agent("subprocess.run(['codex', 'exec', prompt])"));
    for path in found {
        let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
        for line in text
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
        {
            assert!(
                !starts_an_agent(line),
                "{} starts a real agent: move it to native/windows-shell/paid\n{line}",
                path.display()
            );
        }
    }
}

#[test]
fn the_catalogue_says_what_each_scenario_sends() {
    let catalogue = json("native/windows-shell/paid/scenarios.json");
    let mut names = Vec::new();
    for one in catalogue.as_array().unwrap() {
        let name = one["name"].as_str().unwrap();
        assert!(!names.contains(&name), "{name} is there twice");
        names.push(name);
        assert!(one["prompts"].as_u64().unwrap() > 0, "{name}");
        assert!(["claude", "codex"].contains(&one["agent"].as_str().unwrap()));
        assert!(["check", "recording"].contains(&one["kind"].as_str().unwrap()));
        // The committed recording and the scenario that takes it again tell the same story.
        let recorded = repository().join(format!("Fixtures/Recorded/{name}.jsonl"));
        if one["kind"] == "recording" && recorded.exists() {
            let text = fs::read_to_string(recorded).unwrap();
            let about: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
            assert_eq!(about["what"], one["what"], "{name}");
        }
    }
}

#[cfg(windows)]
mod runner {
    use super::{Path, PathBuf, Value, fs, repository};
    use std::process::{Command, Output};

    /// A folder with a stand-in named as both agents and signed in to nothing.
    struct Trial(PathBuf);

    impl Drop for Trial {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    impl Trial {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("AgentWatchPaidTests.{}.{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for folder in ["claude", "codex", "work"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            Self(root)
        }

        fn build_the_stand_in(&self) {
            let source =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/StandInAgent.cs");
            let program = self.0.join("claude.exe");
            let built = powershell()
                .arg("-Command")
                .arg(format!(
                    "Add-Type -OutputType ConsoleApplication -OutputAssembly '{}' -TypeDefinition ([IO.File]::ReadAllText('{}'))",
                    program.display(),
                    source.display()
                ))
                .output()
                .unwrap();
            assert!(program.exists(), "{}", said(&built));
            fs::copy(&program, self.0.join("codex.exe")).unwrap();
        }

        /// The runner, which can find no agent but this folder's.
        fn run(&self, words: &[&str]) -> Output {
            let mut command = powershell();
            command
                .arg("-File")
                .arg(repository().join("native/windows-shell/paid/paid-check.ps1"))
                .args(words)
                .arg("-Root")
                .arg(&self.0);
            for agent in ["Claude", "Codex"] {
                command
                    .arg(format!("-{agent}"))
                    .arg(self.0.join(format!("{agent}.exe")));
            }
            command.output().unwrap()
        }

        fn recording(&self, name: &str) -> (Vec<Value>, Value) {
            let run = fs::read_dir(self.0.join("runs")).unwrap().next().unwrap();
            let run = run.unwrap().path();
            let text = fs::read_to_string(run.join(format!("{name}.jsonl"))).unwrap();
            let about = fs::read_to_string(run.join(format!("{name}.jsonl.about"))).unwrap();
            (
                text.lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect(),
                serde_json::from_str(&about).unwrap(),
            )
        }
    }

    fn powershell() -> Command {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-ExecutionPolicy", "Bypass"]);
        command
    }

    fn said(output: &Output) -> String {
        String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr)
    }

    /// What happened in a recording, in order: hooks, lines of the transcript, the person's doing.
    fn story(entries: &[Value]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| {
                [
                    &entry["hook"]["hook_event_name"],
                    &entry["line"]["type"],
                    &entry["person"],
                ]
                .iter()
                .find_map(|word| word.as_str())
                .unwrap_or_default()
                .to_owned()
            })
            .collect()
    }

    #[test]
    fn nothing_starts_without_a_yes_to_this_number_of_prompts() {
        let trial = Trial::new("consent");
        let two = "question,codex-subagent";
        for words in [
            &["-Scenario", two][..],
            &["-Scenario", two, "-OwnerAgreedToPrompts", "1"],
            &["-Scenario", two, "-OwnerAgreedToPrompts", "3"],
        ] {
            let output = trial.run(words);
            assert_eq!(output.status.code(), Some(3), "{}", said(&output));
            assert!(said(&output).contains("PAID"), "{}", said(&output));
            assert!(said(&output).contains("missing: "), "{}", said(&output));
            assert!(!trial.0.join("runs").exists());
        }
        // The right number, and no agent in the folder: it looks for no other.
        let output = trial.run(&["-Scenario", two, "-OwnerAgreedToPrompts", "2"]);
        assert_eq!(output.status.code(), Some(2), "{}", said(&output));
        assert!(!trial.0.join("runs").exists());
        assert_eq!(trial.run(&[]).status.code(), Some(0));
    }

    /// Codex reads its hooks from its folder, so the person's file has to come back.
    #[test]
    fn headless_runs_are_recorded_and_the_hooks_file_of_codex_comes_back() {
        let trial = Trial::new("headless");
        trial.build_the_stand_in();
        let hooks = trial.0.join("codex/hooks.json");
        fs::write(&hooks, "{\"of\":\"the person\"}").unwrap();
        let output = trial.run(&[
            "-Scenario",
            "failed-command,codex-failed-command",
            "-OwnerAgreedToPrompts",
            "2",
        ]);
        assert_eq!(output.status.code(), Some(0), "{}", said(&output));
        assert_eq!(
            fs::read_to_string(&hooks).unwrap(),
            "{\"of\":\"the person\"}"
        );
        for name in ["failed-command", "codex-failed-command"] {
            let (entries, about) = trial.recording(name);
            assert!(story(&entries).contains(&"Stop".to_owned()), "{name}");
            assert_eq!(about["version"], "9.9.9", "{name}");
            assert_eq!(about["headless"], true, "{name}");
        }
    }

    #[test]
    #[ignore = "opens a console for some seconds: run by hand after a change to the paid folder"]
    fn a_claude_session_is_recorded_up_to_escape() {
        let trial = Trial::new("claude");
        trial.build_the_stand_in();
        let output = trial.run(&[
            "-Scenario",
            "turn-interrupted",
            "-OwnerAgreedToPrompts",
            "1",
        ]);
        assert_eq!(output.status.code(), Some(0), "{}", said(&output));
        let (entries, about) = trial.recording("turn-interrupted");
        let story = story(&entries);
        assert_eq!(story.first().unwrap(), "SessionStart", "{story:?}");
        let escaped = story.iter().position(|word| word == "escape").unwrap();
        assert_eq!(story[escaped + 1], "interrupted", "{story:?}");
        assert_eq!(about["headless"], false);
    }

    #[test]
    #[ignore = "opens a console for half a minute: run by hand after a change to the paid folder"]
    fn a_codex_session_is_asked_to_leave() {
        let trial = Trial::new("codex");
        trial.build_the_stand_in();
        let output = trial.run(&[
            "-Scenario",
            "codex-turn-interrupted",
            "-OwnerAgreedToPrompts",
            "1",
        ]);
        assert_eq!(output.status.code(), Some(0), "{}", said(&output));
        let (entries, about) = trial.recording("codex-turn-interrupted");
        let story = story(&entries);
        assert!(story.contains(&"interrupted".to_owned()), "{story:?}");
        assert_eq!(story.last().unwrap(), "closed", "{story:?}");
        assert_eq!(about["version"], "9.9.9");
        let transcript = fs::read_dir(trial.0.join("codex"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|end| end == "jsonl"))
            .unwrap();
        assert!(fs::read_to_string(transcript).unwrap().contains("left"));
    }
}
