//! Git protection's hook in an agent's profile (`git_hook_profile`), for a shell that asks
//! through the bridge with the profile's bytes beside the question.
//!
//! Which command is the app's names where it is installed, which only the shell knows, and a
//! closure does not cross the bridge. So the shell asks twice over the same bytes: first for
//! the commands the profile holds, then for the edit, with those it took for its own.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::foreign_json;
use crate::git_hook_profile::{
    GitHookAction, GitHookEdit, GitHookRefusal, GitHookState, edit_git_hook,
    holds_a_number_that_would_change, profile_bytes,
};
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// Every command under `PreToolUse` that an entry of type `command` names, in order. Bytes
    /// in another shape give what can be found; the edit says whether they can be edited.
    Commands,
    /// What to do with the profile. `exists: false` is no file, which is not an empty one.
    /// `{"notRead": true}` for a file this core does not read or write as Foundation does
    /// (`read_as_foundation`); the shell edits those itself.
    Edit {
        exists: bool,
        action: Action,
        source: AgentSource,
        command: String,
        ours: Vec<String>,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Status,
    Install,
    Remove,
}

pub(crate) fn read(reading: Reading, bytes: &[u8]) -> Option<Value> {
    match reading {
        Reading::Commands => Some(json!(commands(bytes))),
        Reading::Edit {
            exists,
            action,
            source,
            command,
            ours,
        } => {
            let ours: BTreeSet<String> = ours.into_iter().collect();
            let action = match action {
                Action::Status => GitHookAction::Status,
                Action::Install => GitHookAction::Install,
                Action::Remove => GitHookAction::Remove,
            };
            if exists && !read_as_foundation(bytes) {
                return Some(json!({ "notRead": true }));
            }
            let bytes = exists.then_some(bytes);
            Some(
                match edit_git_hook(bytes, action, source, &command, |found| {
                    ours.contains(found)
                }) {
                    Ok(GitHookEdit::Leave(state)) => json!({ "leave": state_name(state) }),
                    Ok(GitHookEdit::Write { document, state }) => json!({
                        "write": String::from_utf8(profile_bytes(&document)?).ok()?,
                        "state": state_name(state),
                    }),
                    Err(GitHookRefusal::Customized) => json!({ "refusal": "customized" }),
                    Err(GitHookRefusal::Invalid) => json!({ "refusal": "invalid" }),
                },
            )
        }
    }
}

/// Whether Foundation reads these bytes as this core does and writes them back as the core
/// would. Not so (measured on macOS 27.2) for:
/// - bytes the parser does not read: not JSON, empty, UTF-16, or nested past 127 levels where
///   Foundation reads 512;
/// - a lone value, which Foundation refuses with its own error and the core as a profile it
///   cannot edit;
/// - a whole number past every integer, which Foundation keeps digit for digit;
/// - a fraction of more than 17 significant digits, which Foundation keeps as written;
/// - a minus zero: Foundation writes `-0` as `0` and `-0.0` as `-0`, and the parsed value does
///   not tell them apart;
/// - a key with anything but printable ASCII: `.sortedKeys` orders keys by Unicode's root
///   collation, which the core follows only for the space and printable ASCII it was measured
///   on.
fn read_as_foundation(bytes: &[u8]) -> bool {
    foreign_json::value(bytes).is_some_and(|value| {
        (value.is_object() || value.is_array())
            && !holds_a_number_that_would_change(&value)
            && written_alike(&value)
            && !holds_a_long_fraction(bytes)
    })
}

/// No key with anything but printable ASCII and no minus zero anywhere in `value`.
fn written_alike(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().all(|(key, value)| {
            key.bytes().all(|byte| matches!(byte, b' '..=b'~')) && written_alike(value)
        }),
        Value::Array(items) => items.iter().all(written_alike),
        Value::Number(number) => !number
            .as_f64()
            .is_some_and(|number| number == 0.0 && number.is_sign_negative()),
        _ => true,
    }
}

/// Whether a number in the text has a fraction or an exponent and more than 17 significant
/// digits, leading and trailing zeros aside. Read from the text, because the parsed value has
/// already rounded them away.
fn holds_a_long_fraction(bytes: &[u8]) -> bool {
    /// A double's longest shortest form; Foundation keeps a longer one as a decimal.
    const DOUBLE_DIGITS: usize = 17;
    let mut in_string = false;
    let mut escaped = false;
    let mut token: Vec<u8> = Vec::new();
    for &byte in bytes.iter().chain(std::iter::once(&b' ')) {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        if matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
            token.push(byte);
            continue;
        }
        let mantissa: Vec<u8> = token
            .iter()
            .copied()
            .take_while(|byte| !matches!(byte, b'e' | b'E'))
            .collect();
        if mantissa.len() < token.len() || mantissa.contains(&b'.') {
            let digits: Vec<u8> = mantissa
                .iter()
                .copied()
                .filter(u8::is_ascii_digit)
                .skip_while(|digit| *digit == b'0')
                .collect();
            let significant = digits.len()
                - digits
                    .iter()
                    .rev()
                    .take_while(|digit| **digit == b'0')
                    .count();
            if significant > DOUBLE_DIGITS {
                return true;
            }
        }
        token.clear();
        in_string = byte == b'"';
    }
    false
}

fn commands(bytes: &[u8]) -> Vec<String> {
    let Some(root) = foreign_json::object(bytes) else {
        return Vec::new();
    };
    let groups = foreign_json::as_object(root.get("hooks"))
        .and_then(|events| foreign_json::as_array(events.get("PreToolUse")))
        .unwrap_or_default();
    groups
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|group| foreign_json::as_array(group.get("hooks")))
        .flatten()
        .filter_map(Value::as_object)
        .filter(|entry| foreign_json::as_str(entry.get("type")) == Some("command"))
        .filter_map(|entry| foreign_json::as_str(entry.get("command")).map(str::to_owned))
        .collect()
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

    const HOOK: &str = "'/A/Agent Watch.app/hook'";

    fn read(question: &Value, bytes: &[u8]) -> Value {
        let question = json!({ "op": "gitHookProfile", "reading": question });
        let answer =
            crate::engine_bridge::query_about(question.to_string().as_bytes(), bytes).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    fn edit(exists: bool, action: &str, bytes: &[u8], ours: &[&str]) -> Value {
        read(
            &json!({ "rule": "edit", "exists": exists, "action": action, "source": "claude",
                "command": HOOK, "ours": ours }),
            bytes,
        )
    }

    #[test]
    fn the_shell_learns_the_commands_then_edits_with_its_own() {
        let profile = json!({ "hooks": { "PreToolUse": [
            { "matcher": "Write", "hooks": [{ "type": "command", "command": "theirs" }] },
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": "old",
                "timeout": 10 }] },
            { "matcher": "Bash", "hooks": [{ "type": "prompt", "command": "not a command" }] },
        ] } });
        let bytes = profile.to_string().into_bytes();
        assert_eq!(
            read(&json!({ "rule": "commands" }), &bytes),
            json!(["theirs", "old"])
        );
        assert_eq!(
            edit(true, "status", &bytes, &["old"]),
            json!({ "leave": "needsRepair" })
        );
        let installed = edit(true, "install", &bytes, &["old"]);
        assert_eq!(installed["state"], json!("registered"));
        assert!(installed["write"].as_str().unwrap().contains("theirs"));
        assert_eq!(
            edit(false, "status", b"", &[]),
            json!({ "leave": "absent" })
        );
        assert_eq!(
            edit(false, "install", b"", &[])["state"],
            json!("registered")
        );
        // An empty file is not a missing one; the core leaves it to the shell, as it leaves
        // a file nested deeper than it reads and a number it would write otherwise.
        let deep = format!("{{\"a\": {}{}}}", "[".repeat(200), "]".repeat(200));
        let huge = br#"{"n": 123456789012345678901}"#;
        let unread: [&[u8]; 12] = [
            br#"{"a\u0001": 1}"#,
            "{\"a\u{7f}\": 1}".as_bytes(),
            b"",
            b"{",
            deep.as_bytes(),
            huge,
            b"null",
            b"7",
            br#"{"z": -0}"#,
            br#"{"f": 0.123456789012345678}"#,
            br#"{"f": 1.23456789012345678e5}"#,
            "{\"путь\": 1}".as_bytes(),
        ];
        for unread in unread {
            assert_eq!(
                edit(true, "install", unread, &[]),
                json!({ "notRead": true })
            );
        }
        assert_eq!(
            edit(true, "install", b"[]", &[]),
            json!({ "refusal": "invalid" })
        );
        // Seventeen digits, trailing zeros and digits inside a string are read alike.
        for read in [
            &br#"{"f": 0.12345678901234567}"#[..],
            br#"{"f": 0.500000000000000000000}"#,
            br#"{"s": "0.123456789012345678", "e": "\\\"1.23456789012345678"}"#,
        ] {
            assert_eq!(
                edit(true, "install", read, &[])["state"],
                json!("registered")
            );
        }
        let customized = json!({ "hooks": { "PreToolUse": [
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": "old" },
                { "type": "command", "command": "mine" }] },
        ] } })
        .to_string()
        .into_bytes();
        assert_eq!(
            edit(true, "remove", &customized, &["old"]),
            json!({ "refusal": "customized" })
        );
        assert_eq!(read(&json!({ "rule": "commands" }), b"[1"), json!([]));
    }
}
