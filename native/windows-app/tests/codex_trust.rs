//! Codex asked to trust the app's hooks, against a stand-in for its `app-server`: Windows
//! PowerShell that lists the hooks of a file, keeps the trust it is told to write and notes every
//! method it was asked. No Codex is started; how the real one answers is in the core's module.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use agent_watch_core::codex_trust::{TrustProblem, reporting_hooks, waiting_for_trust};
use agent_watch_windows::agent_install::command_form;
use agent_watch_windows::agent_programs::{Places, find};
use agent_watch_windows::codex_trust::Question;

use agent_watch_core::AgentSource;

const SENDER: &str = r"C:\AgentWatch\agent-watch-send.exe";

/// The stand-in, which the settings window's check starts too.
const SERVER: &str = include_str!("programs/codex-app-server.ps1");

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of Codex's with our hooks for two events and one of somebody else's.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

impl Home {
    fn new(mode: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "AgentWatchCodexTrustTests.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        // The stand-in's Windows PowerShell does not read a `\\?\` path.
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
        std::fs::write(root.join("server.ps1"), SERVER).unwrap();
        std::fs::write(root.join("mode"), mode).unwrap();
        let home = Self(root);
        home.write_hooks(SENDER);
        home
    }

    fn write_hooks(&self, sender: &str) {
        let call = |event: &str| format!("& '{sender}' --source codex --event {event}");
        let entry = |command: String| serde_json::json!({ "hooks": [{ "type": "command", "command": command }] });
        let document = serde_json::json!({ "hooks": {
            "PreToolUse": [entry("echo someone else".to_owned()), entry(call("PreToolUse"))],
            "Stop": [entry(call("Stop"))],
        } });
        std::fs::write(self.0.join("hooks.json"), document.to_string()).unwrap();
    }

    fn question(&self) -> Question {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        let mut question = Question::new(
            Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            self.0.clone(),
            self.0.clone(),
            reporting_hooks(SENDER, command_form(AgentSource::Codex)),
        );
        question.arguments = [
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]
        .map(str::to_owned)
        .to_vec();
        question
            .arguments
            .push(self.0.join("server.ps1").to_str().unwrap().to_owned());
        // A PowerShell on a busy machine starts slowly.
        question.timeout = Duration::from_secs(40);
        question
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap_or_default()
    }
}

#[test]
fn a_look_lists_our_hooks_and_asks_codex_to_write_nothing() {
    let home = Home::new("");
    let hooks = home.question().look().unwrap();
    let events: Vec<&str> = hooks.iter().map(|hook| hook.event).collect();
    assert_eq!(events, ["PreToolUse", "Stop"]);
    assert_eq!(waiting_for_trust(&hooks).len(), 2);
    assert_eq!(
        home.read("asked").lines().collect::<Vec<_>>(),
        ["initialize", "initialized", "hooks/list"]
    );
}

#[test]
fn a_yes_makes_codex_trust_ours_and_not_the_neighbour() {
    let home = Home::new("");
    let question = home.question();
    let shown = question.look().unwrap();
    assert_eq!(question.trust(&shown), Ok(()));
    let trusted = home.read("trusted");
    assert_eq!(trusted.lines().count(), 2, "{trusted}");
    assert!(
        !trusted.contains("PreToolUse:0:0"),
        "somebody else's: {trusted}"
    );
    assert!(waiting_for_trust(&question.look().unwrap()).is_empty());
}

#[test]
fn hooks_that_changed_after_they_were_shown_are_not_trusted() {
    let home = Home::new("");
    let question = home.question();
    let mut shown = question.look().unwrap();
    shown[0].hash = "what the person saw".to_owned();
    assert_eq!(question.trust(&shown), Err(TrustProblem::Changed));
    assert_eq!(home.read("trusted"), "");
}

#[test]
fn a_program_of_another_name_or_folder_is_not_ours() {
    let home = Home::new("");
    home.write_hooks(r"C:\Elsewhere\agent-watch-send.exe");
    assert_eq!(home.question().look(), Err(TrustProblem::NoneListed));
}

#[test]
fn a_refusal_and_a_write_that_did_not_take_are_told() {
    let home = Home::new("refusing");
    let question = home.question();
    let shown = question.look().unwrap();
    assert_eq!(
        question.trust(&shown),
        Err(TrustProblem::Refused("read-only configuration".to_owned()))
    );

    let home = Home::new("forgetful");
    let question = home.question();
    let shown = question.look().unwrap();
    assert_eq!(
        question.trust(&shown),
        Err(TrustProblem::StillNotTrusted(vec![
            "PreToolUse".to_owned(),
            "Stop".to_owned()
        ]))
    );
}

#[test]
fn a_codex_that_says_nothing_is_stopped_and_a_missing_one_is_told() {
    let home = Home::new("silent");
    let mut question = home.question();
    question.timeout = Duration::from_secs(1);
    let started = Instant::now();
    assert_eq!(question.look(), Err(TrustProblem::NoAnswer));
    assert!(started.elapsed() < Duration::from_secs(10));

    question.program = home.0.join("gone.exe");
    assert!(matches!(question.look(), Err(TrustProblem::DidNotStart(_))));
}

/// The Codex of this machine over a folder of the test's own: run it by hand after an update of
/// Codex. It asks nobody but the local program, and needs no account.
#[test]
#[ignore = "needs Codex on this machine"]
fn the_real_codex_trusts_our_hooks_in_a_scratch_folder() {
    let home = Home::new("");
    let mut question = home.question();
    question.program = find(
        AgentSource::Codex,
        &Places::of_this_account(agent_watch_windows::home_folder(false)),
        None,
    )
    .expect("a Codex on this machine");
    question.arguments = vec!["app-server".to_owned()];
    std::fs::write(
        home.0.join("config.toml"),
        "# the person's own\nmodel = \"x\"\n",
    )
    .unwrap();
    let shown = question.look().unwrap();
    assert_eq!(waiting_for_trust(&shown).len(), 2, "{shown:?}");
    assert_eq!(question.trust(&shown), Ok(()));
    let configuration = home.read("config.toml");
    assert!(configuration.starts_with("# the person's own\nmodel = \"x\"\n"));
    assert_eq!(
        configuration.matches("trusted_hash").count(),
        2,
        "{configuration}"
    );
    assert!(waiting_for_trust(&question.look().unwrap()).is_empty());
}
