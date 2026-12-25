//! Git protection's hook in an agent's profile (`git_hook_profile`, `git_hook_macos`), for the
//! macOS app, which asks through the bridge with the profile's bytes beside the question.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::git_hook_macos::{HOOK_SCRIPT, hook_command, is_our_command, may_hold_the_hook};
use crate::git_hook_profile::{
    GitHookAction, GitHookEdit, GitHookState, edit_git_hook, profile_bytes, profile_file_name,
};
use crate::wire::AgentSource;

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Where the hook's script is in the bundle and the profile file of each agent:
    /// `{"script": …, "files": {…}}`.
    Words,
}

pub(crate) fn answer(rule: Rule) -> Value {
    match rule {
        Rule::Words => json!({
            "script": HOOK_SCRIPT,
            "files": {
                "claude": profile_file_name(AgentSource::Claude),
                "codex": profile_file_name(AgentSource::Codex),
            },
        }),
    }
}

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// What to do with the profile `file` for the hook at `script`: `{"leave": state}`,
    /// `{"write": …, "state": …}` or `{"refusal": …}` in words. `exists: false` is no file,
    /// which is not an empty one.
    Edit {
        exists: bool,
        action: Action,
        source: AgentSource,
        script: String,
        file: String,
    },
    /// Whether a profile that cannot be edited may still hold the hook.
    MayHoldTheHook,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Status,
    Install,
    Remove,
}

pub(crate) fn read(reading: Reading, bytes: &[u8]) -> Option<Value> {
    Some(match reading {
        Reading::MayHoldTheHook => json!(may_hold_the_hook(bytes)),
        Reading::Edit {
            exists,
            action,
            source,
            script,
            file,
        } => {
            let action = match action {
                Action::Status => GitHookAction::Status,
                Action::Install => GitHookAction::Install,
                Action::Remove => GitHookAction::Remove,
            };
            let edit = edit_git_hook(
                exists.then_some(bytes),
                action,
                source,
                &hook_command(&script, source),
                |found| is_our_command(found, &script, source),
            );
            match edit {
                Ok(GitHookEdit::Leave(state)) => json!({ "leave": state_name(state) }),
                Ok(GitHookEdit::Write { document, state }) => json!({
                    "write": String::from_utf8(profile_bytes(&document)?).ok()?,
                    "state": state_name(state),
                }),
                Err(refusal) => json!({ "refusal": refusal.text(&file) }),
            }
        }
    })
}

const fn state_name(state: GitHookState) -> &'static str {
    match state {
        GitHookState::Absent => "absent",
        GitHookState::Registered => "registered",
        GitHookState::NeedsRepair => "needsRepair",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    const SCRIPT: &str = "/A/Agent Watch.app/Contents/Resources/GitProtection/hooks/git-guard.sh";

    fn read(question: &Value, bytes: &[u8]) -> Value {
        let question = json!({ "op": "gitHookProfile", "reading": question });
        let answer =
            crate::engine_bridge::query_about(question.to_string().as_bytes(), bytes).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    fn edit(exists: bool, action: &str, bytes: &[u8]) -> Value {
        read(
            &json!({ "rule": "edit", "exists": exists, "action": action, "source": "claude",
                "script": SCRIPT, "file": "/p/settings.json" }),
            bytes,
        )
    }

    #[test]
    fn a_profile_is_edited_for_the_script_the_app_names() {
        assert_eq!(edit(false, "status", b""), json!({ "leave": "absent" }));
        let installed = edit(false, "install", b"");
        assert_eq!(installed["state"], json!("registered"));
        let written = installed["write"].as_str().unwrap().as_bytes();
        assert_eq!(
            edit(true, "status", written),
            json!({ "leave": "registered" })
        );
        assert_eq!(edit(true, "remove", written)["state"], json!("absent"));
        assert_eq!(
            read(&json!({ "rule": "mayHoldTheHook" }), written),
            json!(true)
        );
        // An empty file is not a missing one.
        for unread in [&b""[..], b"{", b"[]", b"null", b"\xFF\xFE{\0}\0"] {
            assert_eq!(
                edit(true, "install", unread),
                json!({ "refusal": "Cannot safely edit the hooks in /p/settings.json." })
            );
        }
    }

    #[test]
    fn the_app_learns_where_the_script_and_the_profiles_are() {
        let answer = crate::engine_bridge::query(
            json!({ "op": "gitHookRule", "rule": { "rule": "words" } })
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let words = &serde_json::from_slice::<Value>(&answer).unwrap()["result"];
        assert!(SCRIPT.ends_with(words["script"].as_str().unwrap()));
        assert_eq!(words["files"]["claude"], json!("settings.json"));
    }
}
