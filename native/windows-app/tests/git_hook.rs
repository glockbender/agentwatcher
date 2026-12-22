//! Git protection's hook in a profile on disk: the disk half of the cases of
//! `GitHookInstallerTests` under their names. Their profile half is in the core's tests; the
//! case about the lock is in `src/git_hook.rs`, which can hold the lock itself; the cases about
//! the bundle and the macOS launcher have no Windows counterpart.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use agent_watch_core::AgentSource;
use agent_watch_core::git_hook_profile::{
    GitHookAction, GitHookCommand, GitHookRefusal, GitHookState, codex_windows_executor,
};
use agent_watch_windows::agent_install::Installer;
use agent_watch_windows::git_hook::{
    GitHookError, apply_git_hook, apply_git_hook_written_as, take_out_git_hook,
};
use serde_json::Value;

const COMMAND: &str = r"& 'C:\Program Files\Agent Watch\agent-watch-git.exe' hook";

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn make_root() -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "AgentWatchGitHookTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Scratch(root)
}

fn apply(
    action: GitHookAction,
    source: AgentSource,
    profile: &Path,
) -> Result<GitHookState, GitHookError> {
    apply_git_hook(action, source, profile, COMMAND, |command| {
        command == COMMAND
    })
}

fn file(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => "settings.json",
        AgentSource::Codex => "hooks.json",
    }
}

fn groups(path: &Path) -> Vec<Value> {
    let root: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    root["hooks"]["PreToolUse"].as_array().unwrap().clone()
}

#[test]
fn two_profiles_survive_bundle_update_and_repeated_install_without_rewriting() {
    let root = make_root();
    for source in [AgentSource::Claude, AgentSource::Codex] {
        let profile = root.join(format!(".{source:?}"));
        std::fs::create_dir_all(&profile).unwrap();
        let config = profile.join(file(source));
        let original = r#"{"limit":9007199254740993,"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo user-command"}]}]}}"#;
        std::fs::write(&config, original).unwrap();
        let toml = profile.join("config.toml");
        std::fs::write(&toml, "# user-owned trust decisions\n").unwrap();

        assert_eq!(
            apply(GitHookAction::Install, source, &profile),
            Ok(GitHookState::Registered)
        );
        let installed = std::fs::read(&config).unwrap();
        assert!(String::from_utf8_lossy(&installed).contains("9007199254740993"));
        assert_eq!(
            apply(GitHookAction::Status, source, &profile),
            Ok(GitHookState::Registered)
        );
        assert_eq!(
            apply(GitHookAction::Install, source, &profile),
            Ok(GitHookState::Registered)
        );
        assert_eq!(std::fs::read(&config).unwrap(), installed);
        assert_eq!(
            apply(GitHookAction::Remove, source, &profile),
            Ok(GitHookState::Absent)
        );
        let after: Value = serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
        assert_eq!(after, serde_json::from_str::<Value>(original).unwrap());
        assert_eq!(
            std::fs::read_to_string(&toml).unwrap(),
            "# user-owned trust decisions\n"
        );
    }
}

/// The hooks' writer and Git protection merge into one `hooks.json` of Codex, and neither moves
/// the other's group: Codex trusts a hook by its group's place.
#[test]
fn monitoring_can_be_removed_and_reinstalled_without_moving_git_trust() {
    let root = make_root();
    let profile = root.join(".codex");
    std::fs::create_dir_all(&profile).unwrap();
    let monitoring = Installer::new(root.clone());
    let install_monitoring = || {
        monitoring
            .install_hooks(
                AgentSource::Codex,
                Some(&profile),
                r"C:\x\agent-watch-send.exe",
                &["PreToolUse"],
            )
            .unwrap();
    };
    let config = profile.join("hooks.json");
    install_monitoring();
    apply(GitHookAction::Install, AgentSource::Codex, &profile).unwrap();
    let original = groups(&config).last().unwrap().clone();

    monitoring
        .remove_hooks(AgentSource::Codex, Some(&profile))
        .unwrap();
    assert_eq!(groups(&config)[1], original);
    install_monitoring();
    assert_eq!(groups(&config)[1], original);
    let later = groups(&config)[2].clone();
    apply(GitHookAction::Remove, AgentSource::Codex, &profile).unwrap();
    assert_eq!(groups(&config)[2], later);
}

#[test]
fn invalid_existing_hook_list_is_left_intact() {
    let root = make_root();
    let path = root.join("settings.json");
    let content = r#"{"hooks":{"PreToolUse":{"unknown":12}}}"#;
    std::fs::write(&path, content).unwrap();
    let refused = apply(GitHookAction::Install, AgentSource::Claude, &root).unwrap_err();
    assert!(matches!(
        refused,
        GitHookError::Refused(GitHookRefusal::Invalid, _)
    ));
    // Named as the Swift app names it, without the `\\?\` of a canonical Windows path.
    let text = refused.text();
    assert!(
        text.starts_with("Cannot safely edit the hooks in ")
            && text.ends_with(r"\settings.json.")
            && !text.contains(r"\\?\"),
        "{text}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
}

#[test]
fn custom_group_is_not_overwritten_or_duplicated() {
    let root = make_root();
    assert_eq!(
        apply(GitHookAction::Install, AgentSource::Claude, &root),
        Ok(GitHookState::Registered)
    );
    let path = root.join("settings.json");
    let text = std::fs::read_to_string(&path).unwrap().replace(
        r#""matcher" : "Bash""#,
        r#""matcher" : "Bash", "if": "custom condition""#,
    );
    std::fs::write(&path, &text).unwrap();
    assert_eq!(
        apply(GitHookAction::Status, AgentSource::Claude, &root),
        Ok(GitHookState::NeedsRepair)
    );
    assert!(apply(GitHookAction::Install, AgentSource::Claude, &root).is_err());
    assert!(apply(GitHookAction::Remove, AgentSource::Claude, &root).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

// MARK: - Windows only

/// A profile folder that is not there is made only to install into.
#[test]
fn a_missing_profile_is_absent_and_made_only_for_an_install() {
    let root = make_root();
    let profile = root.join(".codex");
    for action in [GitHookAction::Status, GitHookAction::Remove] {
        assert_eq!(
            apply(action, AgentSource::Codex, &profile),
            Ok(GitHookState::Absent)
        );
        assert!(!profile.exists());
    }
    assert_eq!(
        apply(GitHookAction::Install, AgentSource::Codex, &profile),
        Ok(GitHookState::Registered)
    );
    assert!(profile.join("hooks.json").is_file());
}

/// A profile whose number would not come back as written is read, and not written.
#[test]
fn a_profile_whose_number_would_come_back_changed_is_left_as_it_is() {
    let root = make_root();
    let path = root.join("settings.json");
    let content = r#"{"number":123456789012345678901}"#;
    std::fs::write(&path, content).unwrap();
    assert_eq!(
        apply(GitHookAction::Status, AgentSource::Claude, &root),
        Ok(GitHookState::Absent)
    );
    assert!(matches!(
        apply(GitHookAction::Install, AgentSource::Claude, &root),
        Err(GitHookError::Refused(GitHookRefusal::Invalid, _))
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
}

/// Rust only (ADR-0038): Codex with the Windows command gets the app's rule beside the hook. An
/// install writes it, the hook without it needs repair and the install puts it back, and a
/// removal takes both away. Claude Code gets no rule.
#[test]
fn the_codex_rule_comes_and_goes_with_the_windows_hook() {
    const EXECUTOR: &str = r"C:\Tools\AgentWatch\agent-watch-git.exe";
    let root = make_root();
    let apply = |action, source| {
        apply_git_hook_written_as(
            action,
            source,
            &root,
            GitHookCommand::WindowsExecutor(EXECUTOR),
            |command| command == EXECUTOR || codex_windows_executor(command).is_some(),
        )
    };
    let rule = root.join("rules").join("agent-watch-git.rules");

    assert_eq!(
        apply(GitHookAction::Install, AgentSource::Claude),
        Ok(GitHookState::Registered)
    );
    assert!(!rule.exists());

    assert_eq!(
        apply(GitHookAction::Install, AgentSource::Codex),
        Ok(GitHookState::Registered)
    );
    let written = std::fs::read_to_string(&rule).unwrap();
    assert!(
        written.contains(r#"prefix_rule(pattern = ["C:\\Tools\\AgentWatch\\agent-watch-git.exe", "push"], decision = "allow")"#),
        "{written}"
    );
    assert_eq!(
        apply(GitHookAction::Status, AgentSource::Codex),
        Ok(GitHookState::Registered)
    );

    std::fs::remove_file(&rule).unwrap();
    assert_eq!(
        apply(GitHookAction::Status, AgentSource::Codex),
        Ok(GitHookState::NeedsRepair)
    );
    assert_eq!(
        apply(GitHookAction::Install, AgentSource::Codex),
        Ok(GitHookState::Registered)
    );
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), written);

    assert_eq!(
        apply(GitHookAction::Remove, AgentSource::Codex),
        Ok(GitHookState::Absent)
    );
    assert!(!rule.exists());
    assert_eq!(
        apply(GitHookAction::Status, AgentSource::Claude),
        Ok(GitHookState::Registered)
    );
}

/// The uninstaller's removal goes where `Remove` refuses: a group somebody added to. Codex's rule
/// goes with it, and what was added stays.
#[test]
fn the_uninstaller_takes_the_hook_out_of_a_customized_group() {
    const EXECUTOR: &str = r"C:\Tools\AgentWatch\agent-watch-git.exe";
    let is_ours = |command: &str| command == EXECUTOR || codex_windows_executor(command).is_some();
    let root = make_root();
    let apply = |action| {
        apply_git_hook_written_as(
            action,
            AgentSource::Codex,
            &root,
            GitHookCommand::WindowsExecutor(EXECUTOR),
            is_ours,
        )
    };
    apply(GitHookAction::Install).unwrap();
    let path = root.join("hooks.json");
    let mut document: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let theirs = serde_json::json!({"type": "command", "command": "their-check"});
    document["hooks"]["PreToolUse"][0]["hooks"]
        .as_array_mut()
        .unwrap()
        .push(theirs.clone());
    std::fs::write(&path, document.to_string()).unwrap();

    assert!(matches!(
        apply(GitHookAction::Remove),
        Err(GitHookError::Refused(GitHookRefusal::Customized, _))
    ));
    assert_eq!(
        take_out_git_hook(AgentSource::Codex, &root, EXECUTOR, is_ours),
        Ok(GitHookState::Absent)
    );
    assert_eq!(groups(&path)[0]["hooks"], serde_json::json!([theirs]));
    assert!(!root.join("rules").join("agent-watch-git.rules").exists());
}
