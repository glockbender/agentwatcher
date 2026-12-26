//! Where Git protection's hook goes in an agent's profile. The cases of `GitHookInstallerTests`
//! that are about the profile carry their Swift names; the parts of them about the disk, the
//! lock and the bundle stay with the shell.

mod support;

use std::collections::BTreeSet;

use agent_watch_core::agent_install::{
    HookCommandForm, adding_our_hooks, adding_our_hooks_written_as, configuration_file,
    removing_our_hooks,
};
use agent_watch_core::git_hook_macos::{hook_command, is_our_command};
use agent_watch_core::git_hook_profile::{
    GIT_HOOK_TIMEOUT_SECONDS, GitHookAction, GitHookCommand, GitHookEdit, GitHookRefusal,
    GitHookState, edit_git_hook, edit_git_hook_written_as, owned_group, owned_group_written_as,
    profile_bytes, profile_file_name,
};
use agent_watch_core::{AgentSource, JsonValue};
use serde_json::{Value, json};

const SOURCES: [AgentSource; 2] = [AgentSource::Claude, AgentSource::Codex];
const HOOK: &str = "'/Applications/Agent Watch.app/hook' --guard";
const EXECUTOR: &str = r"C:\Program Files\Agent Watch\agent-watch-git.exe";
const MOVED: &str = "'/Users/me/Moved Agent Watch.app/hook' --guard";

fn ours(command: &str) -> bool {
    command == HOOK || command == MOVED
}

fn bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).unwrap()
}

fn edit(
    document: Option<&Value>,
    action: GitHookAction,
    source: AgentSource,
) -> Result<GitHookEdit, GitHookRefusal> {
    let bytes = document.map(bytes);
    edit_git_hook(bytes.as_deref(), action, source, HOOK, ours)
}

fn written(edit: Result<GitHookEdit, GitHookRefusal>) -> (Value, GitHookState) {
    match edit {
        Ok(GitHookEdit::Write { document, state }) => (document, state),
        other => panic!("expected a write, got {other:?}"),
    }
}

fn status(document: &Value, source: AgentSource) -> GitHookState {
    match edit(Some(document), GitHookAction::Status, source) {
        Ok(GitHookEdit::Leave(state)) => state,
        other => panic!("status writes nothing: {other:?}"),
    }
}

fn pre_tool_use(document: &Value) -> Vec<Value> {
    document["hooks"]["PreToolUse"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn foreign(command: &str) -> Value {
    json!({"matcher": "Bash", "hooks": [{"type": "command", "command": command}]})
}

// MARK: - GitHookInstallerTests

#[test]
fn two_profiles_survive_bundle_update_and_repeated_install_without_rewriting() {
    for source in SOURCES {
        let original: Value = serde_json::from_str(
            r#"{"limit":9007199254740993,"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo user-command"}]}]}}"#,
        )
        .unwrap();
        let (installed, state) = written(edit(Some(&original), GitHookAction::Install, source));
        assert_eq!(state, GitHookState::Registered);
        assert!(
            String::from_utf8(bytes(&installed))
                .unwrap()
                .contains("9007199254740993")
        );
        assert_eq!(status(&installed, source), GitHookState::Registered);
        assert_eq!(
            edit(Some(&installed), GitHookAction::Install, source),
            Ok(GitHookEdit::Leave(GitHookState::Registered)),
            "{source:?}: a second install writes nothing"
        );
        let (removed, state) = written(edit(Some(&installed), GitHookAction::Remove, source));
        assert_eq!(state, GitHookState::Absent);
        assert_eq!(removed, original, "{source:?}");
    }
}

#[test]
fn repair_after_moving_a_renamed_bundle_replaces_the_old_hook() {
    let (installed, _) = written(edit(None, GitHookAction::Install, AgentSource::Codex));
    let from_moved_copy = |action| {
        edit_git_hook(
            Some(&bytes(&installed)),
            action,
            AgentSource::Codex,
            MOVED,
            ours,
        )
    };
    assert_eq!(
        from_moved_copy(GitHookAction::Status),
        Ok(GitHookEdit::Leave(GitHookState::NeedsRepair))
    );
    let (repaired, state) = written(from_moved_copy(GitHookAction::Install));
    assert_eq!(state, GitHookState::Registered);
    assert_eq!(pre_tool_use(&repaired), vec![owned_group(MOVED)]);
}

#[test]
fn monitoring_can_be_removed_and_reinstalled_without_moving_git_trust() {
    let to_value = |document: &JsonValue| serde_json::to_value(document).unwrap();
    let to_json = |document: &Value| serde_json::from_value::<JsonValue>(document.clone()).unwrap();
    let install_monitoring = |document: &Value| {
        to_value(&adding_our_hooks(
            &to_json(document),
            AgentSource::Codex,
            "/tmp/AgentWatchSend",
            &["PreToolUse"],
        ))
    };
    let monitored = install_monitoring(&json!({}));
    let (profile, _) = written(edit(
        Some(&monitored),
        GitHookAction::Install,
        AgentSource::Codex,
    ));
    let original = pre_tool_use(&profile).last().cloned().unwrap();

    let profile = to_value(&removing_our_hooks(&to_json(&profile), AgentSource::Codex));
    assert_eq!(pre_tool_use(&profile)[1], original);
    let profile = install_monitoring(&profile);
    assert_eq!(pre_tool_use(&profile)[1], original);
    assert_eq!(pre_tool_use(&profile)[0], pre_tool_use(&monitored)[0]);
    assert_eq!(pre_tool_use(&profile).len(), 2);
}

/// The other way round: Git protection removed and installed again before a later hook.
#[test]
fn git_protection_installed_again_returns_to_the_place_it_left() {
    let theirs = json!({"hooks": [{"type": "command", "command": "theirs"}]});
    let (mut profile, _) = written(edit(None, GitHookAction::Install, AgentSource::Codex));
    profile["hooks"]["PreToolUse"]
        .as_array_mut()
        .unwrap()
        .push(theirs.clone());
    let (removed, _) = written(edit(
        Some(&profile),
        GitHookAction::Remove,
        AgentSource::Codex,
    ));
    assert_eq!(pre_tool_use(&removed)[1], theirs);
    let (again, state) = written(edit(
        Some(&removed),
        GitHookAction::Install,
        AgentSource::Codex,
    ));
    assert_eq!(state, GitHookState::Registered);
    assert_eq!(again, profile);
}

/// Claude trusts its settings whole: an empty group there is somebody else's and stays.
#[test]
fn git_protection_fills_no_empty_group_of_claude() {
    let profile = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": []}]}});
    let (installed, _) = written(edit(
        Some(&profile),
        GitHookAction::Install,
        AgentSource::Claude,
    ));
    assert_eq!(pre_tool_use(&installed).len(), 2);
    assert_eq!(pre_tool_use(&installed)[0], pre_tool_use(&profile)[0]);
}

/// Both of our hooks before somebody else's, in both orders and in every form a system writes:
/// each removed and installed again comes back to its own place, not to the other's.
#[test]
fn both_hooks_of_codex_return_each_to_its_own_place() {
    let to_value = |document: &JsonValue| serde_json::to_value(document).unwrap();
    let to_json = |document: &Value| serde_json::from_value::<JsonValue>(document.clone()).unwrap();
    let systems = [
        (GitHookCommand::Shell(HOOK), HookCommandForm::PosixShell),
        (
            GitHookCommand::WindowsExecutor(EXECUTOR),
            HookCommandForm::PowerShellCall,
        ),
        (
            GitHookCommand::WindowsExecutor(EXECUTOR),
            HookCommandForm::ProgramAndArguments,
        ),
    ];
    for (command, form) in systems {
        let owned = owned_group_written_as(AgentSource::Codex, command);
        let is_ours = |text: &str| {
            [
                &owned["hooks"][0]["command"],
                &owned["hooks"][0]["commandWindows"],
            ]
            .iter()
            .any(|own| own.as_str() == Some(text))
        };
        let git = |document: &Value, action| {
            let bytes = bytes(document);
            let edit = edit_git_hook_written_as(
                Some(&bytes),
                action,
                AgentSource::Codex,
                command,
                is_ours,
            );
            written(edit).0
        };
        let sessions = |document: &Value| {
            to_value(&adding_our_hooks_written_as(
                &to_json(document),
                AgentSource::Codex,
                "/A/agent-watch-send",
                &["PreToolUse"],
                form,
            ))
        };
        let without_sessions = |document: &Value| {
            to_value(&removing_our_hooks(&to_json(document), AgentSource::Codex))
        };
        for git_is_first in [true, false] {
            let mut installed = if git_is_first {
                sessions(&git(&json!({}), GitHookAction::Install))
            } else {
                git(&sessions(&json!({})), GitHookAction::Install)
            };
            installed["hooks"]["PreToolUse"]
                .as_array_mut()
                .unwrap()
                .push(foreign("theirs"));
            assert_eq!(sessions(&without_sessions(&installed)), installed);
            let without_git = git(&installed, GitHookAction::Remove);
            assert_eq!(git(&without_git, GitHookAction::Install), installed);
            let without_both = git(&without_sessions(&installed), GitHookAction::Remove);
            assert_eq!(pre_tool_use(&without_both).len(), 3);
            assert_eq!(
                git(&sessions(&without_both), GitHookAction::Install),
                installed
            );
            assert_eq!(
                sessions(&git(&without_both, GitHookAction::Install)),
                installed
            );
        }
    }
}

#[test]
fn invalid_existing_hook_list_is_left_intact() {
    let document = json!({"hooks": {"PreToolUse": {"unknown": 12}}});
    assert_eq!(
        edit(Some(&document), GitHookAction::Install, AgentSource::Claude),
        Err(GitHookRefusal::Invalid)
    );
}

#[test]
fn custom_group_is_not_overwritten_or_duplicated() {
    let (mut profile, _) = written(edit(None, GitHookAction::Install, AgentSource::Claude));
    profile["hooks"]["PreToolUse"][0]["if"] = json!("custom condition");
    assert_eq!(
        status(&profile, AgentSource::Claude),
        GitHookState::NeedsRepair
    );
    for action in [GitHookAction::Install, GitHookAction::Remove] {
        assert_eq!(
            edit(Some(&profile), action, AgentSource::Claude),
            Err(GitHookRefusal::Customized)
        );
    }
}

// MARK: - Cases this side has

#[test]
fn each_agent_keeps_the_hook_in_its_own_file() {
    assert_eq!(profile_file_name(AgentSource::Claude), "settings.json");
    assert_eq!(profile_file_name(AgentSource::Codex), "hooks.json");
}

#[test]
fn the_group_is_the_bash_matcher_and_one_command() {
    assert_eq!(
        owned_group(HOOK),
        json!({"matcher": "Bash", "hooks": [{"type": "command", "command": HOOK, "timeout": 10}]})
    );
    assert_eq!(GIT_HOOK_TIMEOUT_SECONDS, 10);
}

#[test]
fn a_profile_that_is_not_there_gets_one_group_and_removal_asks_nothing() {
    let (document, state) = written(edit(None, GitHookAction::Install, AgentSource::Claude));
    assert_eq!(state, GitHookState::Registered);
    assert_eq!(
        document,
        json!({"hooks": {"PreToolUse": [owned_group(HOOK)]}})
    );
    for action in [GitHookAction::Status, GitHookAction::Remove] {
        assert_eq!(
            edit(None, action, AgentSource::Codex),
            Ok(GitHookEdit::Leave(GitHookState::Absent))
        );
    }
}

#[test]
fn removing_the_last_group_takes_away_only_what_is_left_empty() {
    let (installed, _) = written(edit(
        Some(&json!({"model": "x", "hooks": {"Stop": []}})),
        GitHookAction::Install,
        AgentSource::Claude,
    ));
    let (removed, _) = written(edit(
        Some(&installed),
        GitHookAction::Remove,
        AgentSource::Claude,
    ));
    assert_eq!(removed, json!({"model": "x", "hooks": {"Stop": []}}));
    let (installed, _) = written(edit(
        Some(&json!({"model": "x"})),
        GitHookAction::Install,
        AgentSource::Codex,
    ));
    let (removed, _) = written(edit(
        Some(&installed),
        GitHookAction::Remove,
        AgentSource::Codex,
    ));
    assert_eq!(removed, json!({"model": "x"}));
}

/// The Swift app reads both through its parser and compares the values, so a number written
/// with a fraction is the same number.
#[test]
fn a_timeout_written_as_a_float_is_still_ours_as_written() {
    let mut profile = json!({"hooks": {"PreToolUse": [owned_group(HOOK)]}});
    profile["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"] =
        serde_json::from_str("10.0").unwrap();
    assert_eq!(
        status(&profile, AgentSource::Claude),
        GitHookState::Registered
    );
    profile["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"] = json!("10");
    assert_eq!(
        status(&profile, AgentSource::Claude),
        GitHookState::NeedsRepair
    );
    profile["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"] = json!(5);
    assert_eq!(
        status(&profile, AgentSource::Claude),
        GitHookState::NeedsRepair
    );
    let mut no_timeout = owned_group(HOOK);
    no_timeout["hooks"][0]
        .as_object_mut()
        .unwrap()
        .remove("timeout");
    assert_eq!(
        status(
            &json!({"hooks": {"PreToolUse": [no_timeout]}}),
            AgentSource::Claude
        ),
        GitHookState::NeedsRepair
    );
}

#[test]
fn a_command_is_ours_only_as_a_command_entry() {
    let profile = json!({"hooks": {"PreToolUse": [
        {"matcher": "Bash", "hooks": [{"type": "prompt", "command": HOOK}]},
        {"matcher": "Bash", "hooks": [{"command": HOOK}]},
        {"matcher": "Bash", "hooks": [{"type": "command", "command": 7}]}
    ]}});
    assert_eq!(status(&profile, AgentSource::Claude), GitHookState::Absent);
    let (installed, _) = written(edit(
        Some(&profile),
        GitHookAction::Install,
        AgentSource::Claude,
    ));
    assert_eq!(pre_tool_use(&installed).len(), 4);
}

#[test]
fn a_group_is_ours_to_edit_only_as_the_app_writes_one() {
    let entry = json!({"type": "command", "command": HOOK, "timeout": 10});
    for group in [
        json!({"matcher": "Edit", "hooks": [entry.clone()]}),
        json!({"hooks": [entry.clone()], "other": 1}),
        json!({"matcher": "Bash", "hooks": [entry.clone(), {"type": "command", "command": "echo"}]}),
        json!({"matcher": "Bash", "hooks": [{"type": "command", "command": HOOK, "env": {}}]}),
    ] {
        let profile = json!({"hooks": {"PreToolUse": [group]}});
        assert_eq!(
            status(&profile, AgentSource::Codex),
            GitHookState::NeedsRepair,
            "{profile}"
        );
        assert_eq!(
            edit(Some(&profile), GitHookAction::Remove, AgentSource::Codex),
            Err(GitHookRefusal::Customized),
            "{profile}"
        );
    }
    let without_timeout = json!({"hooks": {"PreToolUse": [
        {"matcher": "Bash", "hooks": [{"type": "command", "command": HOOK}]}
    ]}});
    let (repaired, _) = written(edit(
        Some(&without_timeout),
        GitHookAction::Install,
        AgentSource::Codex,
    ));
    assert_eq!(pre_tool_use(&repaired), vec![owned_group(HOOK)]);
}

/// Every group is read before anything is answered, status included: a profile the app
/// cannot read is not one it can describe either.
#[test]
fn a_profile_in_a_shape_the_app_does_not_edit_is_refused_even_for_status() {
    for text in [
        "[]",
        "not json",
        r#"{"hooks":[]}"#,
        r#"{"hooks":null}"#,
        r#"{"hooks":{"PreToolUse":null}}"#,
        r#"{"hooks":{"PreToolUse":[1]}}"#,
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash"}]}}"#,
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{},"x"]}]}}"#,
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":{}}]}}"#,
    ] {
        for action in [
            GitHookAction::Status,
            GitHookAction::Install,
            GitHookAction::Remove,
        ] {
            assert_eq!(
                edit_git_hook(
                    Some(text.as_bytes()),
                    action,
                    AgentSource::Claude,
                    HOOK,
                    ours
                ),
                Err(GitHookRefusal::Invalid),
                "{text} {action:?}"
            );
        }
    }
}

/// The Swift loop answers status at the first customized group it meets, before it reads
/// the groups after it.
#[test]
fn status_stops_at_the_first_customized_group() {
    let profile = format!(
        r#"{{"hooks":{{"PreToolUse":[{{"matcher":"Bash","if":"x","hooks":[{{"type":"command","command":"{HOOK}"}}]}},{{"hooks":7}}]}}}}"#
    );
    assert_eq!(
        edit_git_hook(
            Some(profile.as_bytes()),
            GitHookAction::Status,
            AgentSource::Claude,
            HOOK,
            ours
        ),
        Ok(GitHookEdit::Leave(GitHookState::NeedsRepair))
    );
    // The list itself is read whole first: an item that is no group at all is refused before
    // the customized group in front of it can answer.
    let not_a_group = profile.replace(r#"{"hooks":7}"#, "1");
    for action in [
        GitHookAction::Status,
        GitHookAction::Install,
        GitHookAction::Remove,
    ] {
        assert_eq!(
            edit_git_hook(
                Some(not_a_group.as_bytes()),
                action,
                AgentSource::Claude,
                HOOK,
                ours
            ),
            Err(GitHookRefusal::Invalid),
            "{action:?}"
        );
    }
    assert_eq!(
        edit_git_hook(
            Some(profile.as_bytes()),
            GitHookAction::Install,
            AgentSource::Claude,
            HOOK,
            ours
        ),
        Err(GitHookRefusal::Customized)
    );
}

#[test]
fn two_copies_become_one_and_codex_keeps_every_later_place() {
    let profile = json!({"hooks": {"PreToolUse": [
        owned_group(MOVED), foreign("first"), owned_group(HOOK), foreign("last")
    ]}});
    assert_eq!(
        status(&profile, AgentSource::Codex),
        GitHookState::NeedsRepair
    );
    let (codex, _) = written(edit(
        Some(&profile),
        GitHookAction::Install,
        AgentSource::Codex,
    ));
    assert_eq!(
        pre_tool_use(&codex),
        vec![
            owned_group(HOOK),
            foreign("first"),
            json!({"matcher": "Bash", "hooks": []}),
            foreign("last")
        ]
    );
    let (claude, _) = written(edit(
        Some(&profile),
        GitHookAction::Install,
        AgentSource::Claude,
    ));
    assert_eq!(
        pre_tool_use(&claude),
        vec![owned_group(HOOK), foreign("first"), foreign("last")]
    );
}

/// Codex's place is counted against the list as it is being cut from the end: two groups of
/// ours at the end both go, and one before somebody else's stays as an empty group.
#[test]
fn codex_removal_counts_places_from_the_end_as_it_cuts() {
    let profile = json!({"hooks": {"PreToolUse": [
        owned_group(HOOK), foreign("theirs"), owned_group(MOVED), owned_group(HOOK)
    ]}});
    let (removed, state) = written(edit(
        Some(&profile),
        GitHookAction::Remove,
        AgentSource::Codex,
    ));
    assert_eq!(state, GitHookState::Absent);
    assert_eq!(
        pre_tool_use(&removed),
        vec![json!({"matcher": "Bash", "hooks": []}), foreign("theirs")]
    );
}

#[test]
fn every_digit_of_somebody_elses_number_survives() {
    let text = r#"{"big":18446744073709551615,"limit":9007199254740993,"negative":-9007199254740993,"half":1.5}"#;
    let (installed, _) = written(edit_git_hook(
        Some(text.as_bytes()),
        GitHookAction::Install,
        AgentSource::Claude,
        HOOK,
        ours,
    ));
    let (removed, _) = written(edit_git_hook(
        Some(&bytes(&installed)),
        GitHookAction::Remove,
        AgentSource::Claude,
        HOOK,
        ours,
    ));
    let written = String::from_utf8(bytes(&removed)).unwrap();
    for number in [
        "18446744073709551615",
        "9007199254740993",
        "-9007199254740993",
        "1.5",
    ] {
        assert!(written.contains(number), "{number} in {written}");
    }
}

/// Only in Rust: a whole number past every integer is read as a double and would come back in
/// another form, where the Swift app keeps its digits. Such a profile is read, and not written.
#[test]
fn a_profile_whose_number_would_come_back_changed_is_not_written() {
    for number in [
        "123456789012345678901",
        "18446744073709551616",
        "-12345678901234567890",
        "-9223372036854775809",
        "1e20",
    ] {
        let text = format!(r#"{{"number":{number}}}"#);
        assert_eq!(
            edit_git_hook(
                Some(text.as_bytes()),
                GitHookAction::Install,
                AgentSource::Claude,
                HOOK,
                ours
            ),
            Err(GitHookRefusal::Invalid),
            "{number}"
        );
        assert_eq!(
            edit_git_hook(
                Some(text.as_bytes()),
                GitHookAction::Status,
                AgentSource::Claude,
                HOOK,
                ours
            ),
            Ok(GitHookEdit::Leave(GitHookState::Absent))
        );
    }
    // Inside a group of somebody else's, removing ours would write it too.
    let installed = written(edit_git_hook(
        None,
        GitHookAction::Install,
        AgentSource::Codex,
        HOOK,
        ours,
    ))
    .0;
    let mut text = String::from_utf8(bytes(&installed)).unwrap();
    text.insert_str(1, r#""theirs" : [1.0, 18446744073709551616],"#);
    assert_eq!(
        edit_git_hook(
            Some(text.as_bytes()),
            GitHookAction::Remove,
            AgentSource::Codex,
            HOOK,
            ours
        ),
        Err(GitHookRefusal::Invalid)
    );
    // The largest integer, a fraction and a whole number written as one are written as read.
    let text = r#"{"big":18446744073709551615,"low":-9223372036854775808,"whole":3.0}"#;
    assert!(
        edit_git_hook(
            Some(text.as_bytes()),
            GitHookAction::Install,
            AgentSource::Claude,
            HOOK,
            ours
        )
        .is_ok()
    );
}

#[test]
fn a_refusal_names_the_file_as_the_swift_app_does() {
    assert_eq!(
        GitHookRefusal::Invalid.text("/p/settings.json"),
        "Cannot safely edit the hooks in /p/settings.json."
    );
    assert_eq!(
        GitHookRefusal::Customized.text("/p/hooks.json"),
        "A Git hook was customized in /p/hooks.json. Put it in its own Bash group before editing it here."
    );
}

// MARK: - GitHookProfileFixtureTests

/// The command the app writes now and the ones it wrote before, as `Fixtures/GitHook` holds them.
fn recorded_ours(command: &str) -> bool {
    command.contains("/Contents/Resources/GitProtection/hooks/git-guard.sh")
}

fn fixture(source: AgentSource, name: &str) -> Option<Vec<u8>> {
    let folder = match source {
        AgentSource::Claude => "claude",
        AgentSource::Codex => "codex",
    };
    recorded(folder, name)
}

fn recorded(folder: &str, name: &str) -> Option<Vec<u8>> {
    let path = support::fixture("GitHook").join(folder).join(name);
    std::fs::read(path).ok()
}

/// A probe of `Fixtures/GitHook/writer`: what goes in, parsed, and what the Swift writer made of it.
fn writer_probe<T: serde::de::DeserializeOwned>(probe: &str) -> (T, String) {
    let before = recorded("writer", &format!("{probe}.before.json")).unwrap();
    let after = recorded("writer", &format!("{probe}.after.json")).unwrap();
    (
        serde_json::from_slice(&before).unwrap(),
        String::from_utf8(after).unwrap(),
    )
}

/// The command a first install writes, taken from the recording of that install.
fn recorded_command(source: AgentSource) -> String {
    let installed: Value =
        serde_json::from_slice(&fixture(source, "install-no-file.after.json").unwrap()).unwrap();
    let groups = pre_tool_use(&installed);
    let [group] = groups.as_slice() else {
        panic!("one group after a first install: {groups:?}");
    };
    group["hooks"][0]["command"].as_str().unwrap().to_owned()
}

#[test]
fn test_the_installer_writes_the_recorded_bytes() {
    for source in SOURCES {
        let command = recorded_command(source);
        for (name, action) in [
            ("install-no-file", GitHookAction::Install),
            ("install-over-foreign", GitHookAction::Install),
            ("repair-changed-command", GitHookAction::Install),
            ("remove", GitHookAction::Remove),
        ] {
            let before = fixture(source, &format!("{name}.before.json"));
            let after = fixture(source, &format!("{name}.after.json")).unwrap();
            let (document, _) = written(edit_git_hook(
                before.as_deref(),
                action,
                source,
                &command,
                recorded_ours,
            ));
            let bytes = profile_bytes(&document).unwrap();
            assert_eq!(
                String::from_utf8(bytes).unwrap(),
                String::from_utf8(after).unwrap(),
                "{source:?} {name}"
            );
        }
    }
}

#[test]
fn test_the_writer_form_of_keys_numbers_and_strings() {
    let (document, after): (Value, _) = writer_probe("probe");
    assert_eq!(
        String::from_utf8(profile_bytes(&document).unwrap()).unwrap(),
        after
    );
}

/// The one difference the probe found: Swift keeps every digit of an integer past a double,
/// while this crate reads it as a double and writes it as one. The case pins the difference
/// until step 2.4 of the Windows plan decides between keeping the digits and refusing the file.
#[test]
fn test_the_writer_form_of_an_integer_past_a_double() {
    let (document, after): (Value, _) = writer_probe("big-integer");
    assert_eq!(after, "{\n  \"number\" : 123456789012345678901\n}");
    assert_eq!(
        String::from_utf8(profile_bytes(&document).unwrap()).unwrap(),
        "{\n  \"number\" : 1.2345678901234568e+20\n}"
    );
}

/// The files the app owns go through `JSONEncoder`, whose `.sortedKeys` is the order of bytes.
#[test]
fn test_the_encoder_order_of_the_same_keys() {
    let (document, after): (JsonValue, _) = writer_probe("encoder-keys");
    assert_eq!(
        String::from_utf8(configuration_file(&document).unwrap()).unwrap(),
        after
    );
}

// MARK: - What the Swift app made of every shape of a profile

/// The names of the recorded profiles this crate refuses, where Foundation read them: a nesting
/// past 127 levels, UTF-16, and a whole number past every integer, which it would write back with
/// other digits. A person is told the file cannot be edited, and it stays as it is.
const REFUSED_HERE: [&str; 5] = [
    "UTF-16",
    "a line nested deeper than the core reads",
    "a whole number past every integer",
    "a whole number past every integer with an exponent",
    "integers at the edges",
];

/// Written with the same values and in other bytes: Foundation orders keys outside ASCII by the
/// whole collation, writes `-0` as `0` and keeps a fraction longer than a double digit for digit.
const OTHER_BYTES: [&str; 8] = [
    "Czech and Polish keys",
    "German keys",
    "Russian keys with ё",
    "Greek, CJK and emoji keys",
    "é composed and decomposed",
    "minus zero as a whole number",
    "a fraction longer than a double",
    "fractions of 18 digits",
];

/// `Fixtures/GitHook/shapes.json` holds what the Swift app's own editor, through Foundation, made
/// of 58 profiles for both agents and every action (measured on macOS 27.2), before that editor
/// was deleted. This crate gives the same state, bytes and refusal but where the lists above say.
#[test]
fn every_shape_of_a_profile_is_edited_as_the_swift_app_edited_it() {
    const SCRIPT: &str =
        "/ROOT/Agent Watch's Test.app/Contents/Resources/GitProtection/hooks/git-guard.sh";
    let escaped = |text: &str| {
        let quoted = serde_json::to_string(text).unwrap();
        quoted[1..quoted.len() - 1].to_owned()
    };
    let command = hook_command("|", AgentSource::Claude);
    let (launcher, fallback) = command.split_once("'|'").unwrap();
    let whole = |text: &str| {
        text.replace("<LAUNCHER>", &escaped(launcher))
            .replace("<FALLBACK>", &escaped(fallback))
    };
    let recorded: Value = serde_json::from_slice(&recorded("", "shapes.json").unwrap()).unwrap();
    let (mut refused, mut other) = (BTreeSet::new(), BTreeSet::new());
    for source in SOURCES {
        let file = format!("/PROFILE/{}", profile_file_name(source));
        for case in recorded[source.name()].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let before = case["before"].as_str().map(|text| {
                if case["utf16"] == json!(true) {
                    let units = std::iter::once(0xFEFF)
                        .chain(whole(text).encode_utf16().collect::<Vec<_>>());
                    units.flat_map(u16::to_le_bytes).collect()
                } else {
                    whole(text).into_bytes()
                }
            });
            for (action, key) in [
                (GitHookAction::Status, "status"),
                (GitHookAction::Install, "install"),
                (GitHookAction::Remove, "remove"),
            ] {
                let label = format!("{source:?} {key} {name}");
                let said = &case[key];
                let edit = edit_git_hook(
                    before.as_deref(),
                    action,
                    source,
                    &hook_command(SCRIPT, source),
                    |command| is_our_command(command, SCRIPT, source),
                );
                let state = |state| match state {
                    GitHookState::Absent => "absent",
                    GitHookState::Registered => "registered",
                    GitHookState::NeedsRepair => "needsRepair",
                };
                match edit {
                    Ok(GitHookEdit::Leave(left)) => {
                        assert_eq!(said, &json!({ "state": state(left) }), "{label}");
                    }
                    Ok(GitHookEdit::Write {
                        document,
                        state: left,
                    }) => {
                        assert_eq!(said["state"], json!(state(left)), "{label}");
                        let after = whole(said["after"].as_str().expect(&label));
                        let bytes = String::from_utf8(profile_bytes(&document).unwrap()).unwrap();
                        if bytes != after {
                            other.insert(name.to_owned());
                            // Two spellings of one letter are one key to Foundation, which lost
                            // the second; here both come back.
                            let mut after: Value = serde_json::from_str(&after).unwrap();
                            if name == "é composed and decomposed" {
                                assert_eq!(after.get("\u{E9}"), None, "{label}");
                                after["\u{E9}"] = json!(1);
                            }
                            if name == "minus zero as a whole number" {
                                after["z"] = json!(-0.0);
                            }
                            let ours: Value = serde_json::from_str(&bytes).unwrap();
                            assert_eq!(ours, after, "{label}");
                        }
                    }
                    Err(refusal) => {
                        let foundation =
                            "The data couldn’t be read because it isn’t in the correct format.";
                        if said["failed"] == json!(foundation) {
                            // Foundation's own sentence did not name the file; this one does.
                            assert_eq!(refusal, GitHookRefusal::Invalid, "{label}");
                        } else if said["failed"].is_null() {
                            assert_eq!(refusal, GitHookRefusal::Invalid, "{label}");
                            refused.insert(name.to_owned());
                        } else {
                            assert_eq!(said["failed"], json!(refusal.text(&file)), "{label}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(refused, REFUSED_HERE.map(str::to_owned).into());
    assert_eq!(other, OTHER_BYTES.map(str::to_owned).into());
}
