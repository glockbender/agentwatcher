//! Git protection's hook written for Windows, and Codex's rule beside it. Rust only: the Swift app
//! writes the macOS form alone (`docs/rust-core-plan.md`).

use agent_watch_core::AgentSource;
use agent_watch_core::git_hook_profile::{
    GitHookAction, GitHookCommand, GitHookEdit, GitHookRefusal, GitHookState, codex_rules_bytes,
    codex_rules_state, codex_windows_executor, edit_git_hook_written_as, owned_group_written_as,
    profile_bytes, take_out_git_hook,
};
use serde_json::{Value, json};

const EXECUTOR: &str = r"C:\Users\me\AppData\Local\AgentWatch\agent-watch-git.exe";
const MOVED: &str = r"D:\Tools\AgentWatch\agent-watch-git.exe";

/// Whether a command is one the app writes on Windows, from wherever it was installed.
fn ours(command: &str) -> bool {
    command.ends_with(r"\agent-watch-git.exe") || codex_windows_executor(command).is_some()
}

fn edit(
    document: Option<&Value>,
    action: GitHookAction,
    source: AgentSource,
    executor: &str,
) -> Result<GitHookEdit, GitHookRefusal> {
    let bytes = document.map(|document| profile_bytes(document).unwrap());
    edit_git_hook_written_as(
        bytes.as_deref(),
        action,
        source,
        GitHookCommand::WindowsExecutor(executor),
        ours,
    )
}

fn install(document: Option<&Value>, source: AgentSource, executor: &str) -> Value {
    match edit(document, GitHookAction::Install, source, executor) {
        Ok(GitHookEdit::Write { document, state }) => {
            assert_eq!(state, GitHookState::Registered);
            document
        }
        other => panic!("expected a write, got {other:?}"),
    }
}

fn status(document: &Value, source: AgentSource, executor: &str) -> GitHookState {
    match edit(Some(document), GitHookAction::Status, source, executor) {
        Ok(GitHookEdit::Leave(state)) => state,
        other => panic!("expected a state, got {other:?}"),
    }
}

/// The entries chosen and measured in step 1.7 of the Windows plan: Claude Code runs the executor
/// with no shell for both its tools, Codex runs a PowerShell call; both block on a failed hook.
#[test]
fn the_windows_groups_are_the_measured_hook_commands() {
    assert_eq!(
        owned_group_written_as(
            AgentSource::Claude,
            GitHookCommand::WindowsExecutor(EXECUTOR)
        ),
        json!({
            "matcher": "Bash|PowerShell",
            "hooks": [{
                "type": "command",
                "command": EXECUTOR,
                "args": ["hook"],
                "onFailure": "block",
                "timeout": 10,
            }],
        })
    );
    assert_eq!(
        owned_group_written_as(
            AgentSource::Codex,
            GitHookCommand::WindowsExecutor(EXECUTOR)
        ),
        json!({
            "matcher": "Bash",
            "hooks": [{
                "type": "command",
                "command": format!("& '{EXECUTOR}' hook --host codex"),
                "onFailure": "block",
                "timeout": 10,
            }],
        })
    );
}

#[test]
fn a_windows_install_is_registered_and_a_second_one_writes_nothing() {
    for source in [AgentSource::Claude, AgentSource::Codex] {
        let document = install(None, source, EXECUTOR);
        assert_eq!(
            status(&document, source, EXECUTOR),
            GitHookState::Registered
        );
        assert_eq!(
            edit(Some(&document), GitHookAction::Install, source, EXECUTOR),
            Ok(GitHookEdit::Leave(GitHookState::Registered))
        );
        match edit(Some(&document), GitHookAction::Remove, source, EXECUTOR) {
            Ok(GitHookEdit::Write { document, state }) => {
                assert_eq!(state, GitHookState::Absent);
                assert_eq!(document, json!({}), "{source:?}");
            }
            other => panic!("expected a removal, got {other:?}"),
        }
    }
}

/// A copy of the app moved to another folder leaves its old path behind: the group is repaired in
/// its place, not added again.
#[test]
fn a_moved_executor_is_repaired_in_place() {
    for source in [AgentSource::Claude, AgentSource::Codex] {
        let before = install(None, source, MOVED);
        assert_eq!(status(&before, source, EXECUTOR), GitHookState::NeedsRepair);
        let after = install(Some(&before), source, EXECUTOR);
        assert_eq!(
            after["hooks"]["PreToolUse"],
            json!([owned_group_written_as(
                source,
                GitHookCommand::WindowsExecutor(EXECUTOR)
            )])
        );
    }
}

/// A Claude group of ours with the matcher `Bash` alone, or without `onFailure`, checks less than
/// the app writes now: it needs repair, and the install rewrites it.
#[test]
fn a_claude_group_that_checks_less_is_repaired() {
    for group in [
        json!({"matcher": "Bash", "hooks": [{
            "type": "command", "command": EXECUTOR, "args": ["hook"], "onFailure": "block",
            "timeout": 10,
        }]}),
        json!({"matcher": "Bash|PowerShell", "hooks": [{
            "type": "command", "command": EXECUTOR, "args": ["hook"], "timeout": 10,
        }]}),
    ] {
        let document = json!({"hooks": {"PreToolUse": [group]}});
        assert_eq!(
            status(&document, AgentSource::Claude, EXECUTOR),
            GitHookState::NeedsRepair
        );
        let repaired = install(Some(&document), AgentSource::Claude, EXECUTOR);
        assert_eq!(
            status(&repaired, AgentSource::Claude, EXECUTOR),
            GitHookState::Registered
        );
    }
}

/// A key the app never writes, or another matcher, is somebody's change: the install refuses it
/// as on macOS.
#[test]
fn a_windows_group_somebody_changed_is_not_rewritten() {
    for group in [
        json!({"matcher": "Bash|PowerShell", "hooks": [{
            "type": "command", "command": EXECUTOR, "args": ["hook"], "onFailure": "block",
            "timeout": 10, "statusMessage": "Checking Git",
        }]}),
        json!({"matcher": "PowerShell", "hooks": [{
            "type": "command", "command": EXECUTOR, "args": ["hook"], "onFailure": "block",
            "timeout": 10,
        }]}),
    ] {
        let document = json!({"hooks": {"PreToolUse": [group]}});
        assert_eq!(
            edit(
                Some(&document),
                GitHookAction::Install,
                AgentSource::Claude,
                EXECUTOR
            ),
            Err(GitHookRefusal::Customized)
        );
    }
}

/// The uninstaller takes our entry out of a group somebody changed too: left behind, it would
/// name a program that is gone and refuse the agent every command. What stood beside it stays.
#[test]
fn taking_out_leaves_only_what_somebody_added() {
    let ours_changed = json!({
        "type": "command", "command": EXECUTOR, "args": ["hook"], "onFailure": "block",
        "timeout": 10, "statusMessage": "Checking Git",
    });
    let theirs = json!({"type": "command", "command": "their-check"});
    let take_out = |groups: Value, source| {
        let document = json!({"model": "opus", "hooks": {"PreToolUse": groups}});
        match take_out_git_hook(Some(&profile_bytes(&document).unwrap()), source, ours) {
            Ok(GitHookEdit::Write { document, state }) => {
                assert_eq!(state, GitHookState::Absent);
                document
            }
            other => panic!("expected a write, got {other:?}"),
        }
    };
    assert_eq!(
        take_out(
            json!([
                {"matcher": "Bash", "hooks": [ours_changed, theirs]},
                {"matcher": "PowerShell", "hooks": [ours_changed]},
            ]),
            AgentSource::Claude
        ),
        json!({"model": "opus", "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [theirs]}]}})
    );
    assert_eq!(
        take_out(
            json!([{"matcher": "Bash", "hooks": [ours_changed]}]),
            AgentSource::Claude
        ),
        json!({"model": "opus"})
    );
    // Codex trusts a group by its place: the first stays, empty, and the last two go.
    assert_eq!(
        take_out(
            json!([
                {"matcher": "Bash", "hooks": [ours_changed]},
                {"matcher": "Bash", "hooks": [theirs]},
                {"matcher": "Bash", "hooks": [ours_changed]},
                {"matcher": "Bash", "hooks": [ours_changed]},
            ]),
            AgentSource::Codex
        ),
        json!({"model": "opus", "hooks": {"PreToolUse": [
            {"matcher": "Bash", "hooks": []},
            {"matcher": "Bash", "hooks": [theirs]},
        ]}})
    );
    let foreign = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [theirs]}]}});
    for bytes in [None, Some(profile_bytes(&foreign).unwrap())] {
        assert_eq!(
            take_out_git_hook(bytes.as_deref(), AgentSource::Claude, ours),
            Ok(GitHookEdit::Leave(GitHookState::Absent))
        );
    }
    assert_eq!(
        take_out_git_hook(Some(b"{\"hooks\": []}"), AgentSource::Claude, ours),
        Err(GitHookRefusal::Invalid)
    );
}

#[test]
fn the_executor_is_read_back_from_a_codex_command() {
    for path in [EXECUTOR, r"C:\Users\O'Neil\agent-watch-git.exe"] {
        let group =
            owned_group_written_as(AgentSource::Codex, GitHookCommand::WindowsExecutor(path));
        let command = group["hooks"][0]["command"].as_str().unwrap();
        assert_eq!(codex_windows_executor(command).as_deref(), Some(path));
    }
    for command in [
        EXECUTOR,
        "& 'C:\\x\\agent-watch-git.exe' hook",
        "'C:\\x\\agent-watch-git.exe' hook --host codex",
        "& C:\\x\\agent-watch-git.exe hook --host codex",
    ] {
        assert_eq!(codex_windows_executor(command), None, "{command}");
    }
}

/// ADR-0038: the rule names the path as the hook prints it, with every `\` escaped for Codex's
/// rule language, and the file is compared whole.
#[test]
fn codex_rules_hold_the_path_letter_for_letter() {
    let bytes = codex_rules_bytes(EXECUTOR).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.ends_with(
            "prefix_rule(pattern = [\"C:\\\\Users\\\\me\\\\AppData\\\\Local\\\\AgentWatch\\\\agent-watch-git.exe\", \"push\"], decision = \"allow\")\n"
        ),
        "{text}"
    );
    assert_eq!(
        text.lines().filter(|line| !line.starts_with('#')).count(),
        1
    );
    assert_eq!(codex_rules_state(None, EXECUTOR), GitHookState::Absent);
    assert_eq!(
        codex_rules_state(Some(&bytes), EXECUTOR),
        GitHookState::Registered
    );
    assert_eq!(
        codex_rules_state(Some(&bytes), &EXECUTOR.to_lowercase()),
        GitHookState::NeedsRepair
    );
    assert_eq!(
        codex_rules_state(Some(&bytes), MOVED),
        GitHookState::NeedsRepair
    );
    let quoted = String::from_utf8(codex_rules_bytes(r#"C:\a"b\x.exe"#).unwrap()).unwrap();
    assert!(
        quoted.contains(r#"["C:\\a\"b\\x.exe", "push"]"#),
        "{quoted}"
    );
    assert_eq!(codex_rules_bytes("C:\\a\nb\\x.exe"), None);
}
