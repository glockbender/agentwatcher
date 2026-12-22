//! What of a hook's payload may cross the socket: ADR-0001.
//!
//! The payload is redacted twice by the same rule — in the hook process before it is sent,
//! and in the app when it arrives, because anything running as this user can connect to that
//! socket and the sender is not trusted to have done its job. Both sides therefore have to
//! reach the same answer for the same payload, in whatever language each is written; the
//! vectors in `Fixtures/Wire` are what hold them together.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::hook_event::HookEventName;
use crate::json::JsonValue;

/// The most a hook payload may be. Enforced by the two places that actually read bytes — the
/// sender, off standard input, and the listener, off the socket — rather than here, which
/// never sees any.
pub const MAXIMUM_INPUT_BYTE_COUNT: usize = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookCaptureError {
    ExpectedJsonObject,
    UnsupportedDeclaredEvent,
}

/// A payload after the redaction, with the event it was declared as.
#[derive(Debug, Clone, PartialEq)]
pub struct Redacted {
    pub declared_event: String,
    pub payload: JsonValue,
}

const REDACTED: &str = "<redacted>";
/// What stands where a key that names one kind of value held another kind.
pub(crate) const INVALID_TYPE: &str = "<redacted:invalid-type>";

/// The redaction, for a payload that has already been parsed.
///
/// # Errors
///
/// When the event is not one of `HookEventName`, or the payload is not an object.
pub fn redact(declared_event: &str, payload: &JsonValue) -> Result<Redacted, HookCaptureError> {
    if HookEventName::named(declared_event).is_none() {
        return Err(HookCaptureError::UnsupportedDeclaredEvent);
    }
    if payload.as_object().is_none() {
        return Err(HookCaptureError::ExpectedJsonObject);
    }
    Ok(Redacted {
        declared_event: declared_event.to_owned(),
        payload: redact_value(payload, None),
    })
}

/// The label the app ends up knowing a raw identifier by.
///
/// Hashed twice, and that is not an accident to be tidied away: the hook process redacts an
/// identifier before it crosses the socket, and the app redacts whatever arrives all over
/// again. So `toolu_01…` reaches a snapshot as `hash(hash(toolu_01…))`. Anything that reads a
/// raw identifier from somewhere other than the socket — a session's transcript — has to
/// arrive at exactly that string, or it correlates nothing and says so by finding nothing.
pub fn label_for_raw_identifier(value: &str) -> String {
    let across_the_socket = format!("id_{}", stable_label(value));
    format!("id_{}", stable_label(&across_the_socket))
}

fn stable_label(value: &str) -> String {
    let digest = Sha256::digest(format!("agent-watch-hook-capture-v1:{value}").as_bytes());
    let mut label = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        // Writing to a `String` cannot fail.
        let _ = write!(label, "{byte:02x}");
    }
    label
}

fn redact_value(value: &JsonValue, key: Option<&str>) -> JsonValue {
    if let Some(key) = key {
        let key = canonical_key(key);
        if is_sensitive_key(&key) {
            return JsonValue::string(REDACTED);
        }
        let wrong_type = (requires_string_value(&key) && !value.is_string())
            || (NUMBER_VALUE_KEYS.contains(&key.as_str()) && !value.is_number())
            || (BOOLEAN_VALUE_KEYS.contains(&key.as_str()) && !value.is_bool());
        if wrong_type {
            return JsonValue::string(INVALID_TYPE);
        }
    }

    match value {
        JsonValue::Object(fields) => {
            let mut redacted = BTreeMap::new();
            let mut redacted_sensitive_field_count = 0_u32;
            let mut unknown_field_count = 0_u32;
            for (child_key, child_value) in fields {
                let child_key = canonical_key(child_key);
                if !is_known_payload_key(&child_key) {
                    if is_sensitive_key(&child_key) {
                        redacted_sensitive_field_count += 1;
                    } else {
                        unknown_field_count += 1;
                    }
                    continue;
                }
                let redacted_child = redact_value(child_value, Some(&child_key));
                redacted.insert(child_key, redacted_child);
            }
            if redacted_sensitive_field_count > 0 {
                let count = JsonValue::Number(f64::from(redacted_sensitive_field_count));
                redacted.insert("redacted_sensitive_field_count".to_owned(), count);
            }
            if unknown_field_count > 0 {
                redacted.insert(
                    "unknown_field_count".to_owned(),
                    JsonValue::Number(f64::from(unknown_field_count)),
                );
            }
            JsonValue::Object(redacted)
        }
        JsonValue::Array(items) => {
            JsonValue::Array(items.iter().map(|item| redact_value(item, key)).collect())
        }
        JsonValue::String(text) => redact_text(text, key),
        JsonValue::Number(_) | JsonValue::Bool(_) | JsonValue::Null => value.clone(),
    }
}

fn redact_text(value: &str, key: Option<&str>) -> JsonValue {
    // What one redaction wrote in place of a value of the wrong type, the next one leaves as
    // it is. The app redacts what a sender already redacted, and under the key of an
    // identifier the marker would be hashed into a label nothing tells from a session's own.
    if value == INVALID_TYPE {
        return JsonValue::string(INVALID_TYPE);
    }
    let key = canonical_key(key.unwrap_or(""));
    if IDENTIFIER_KEYS.contains(&key.as_str()) {
        return JsonValue::String(format!("id_{}", stable_label(value)));
    }
    if supports_value(&key, value) {
        return JsonValue::string(value);
    }
    JsonValue::string(REDACTED)
}

/// A key as the lists below spell it: `toolUseID`, `tool-use-id` and `tool_use_id` are one key.
///
/// Three steps, in this order: an underscore between a lowercase letter or digit and the
/// capital after it, every run of anything else than a letter or digit as one underscore, and
/// the underscores at both ends dropped. Letters are the ASCII ones only, so a key in another
/// script comes out empty and is counted as unknown.
fn canonical_key(key: &str) -> String {
    let mut separated = String::with_capacity(key.len() + 4);
    let mut previous: Option<char> = None;
    for character in key.chars() {
        let after_lowercase =
            previous.is_some_and(|before| before.is_ascii_lowercase() || before.is_ascii_digit());
        if after_lowercase && character.is_ascii_uppercase() {
            separated.push('_');
        }
        separated.push(character);
        previous = Some(character);
    }

    let mut collapsed = String::with_capacity(separated.len());
    let mut in_separator = false;
    for character in separated.chars() {
        if character.is_ascii_alphanumeric() {
            collapsed.push(character.to_ascii_lowercase());
            in_separator = false;
        } else if !in_separator {
            collapsed.push('_');
            in_separator = true;
        }
    }
    collapsed.trim_matches('_').to_owned()
}

fn is_sensitive_key(key: &str) -> bool {
    SENSITIVE_KEYS.contains(&key)
        || key
            .split('_')
            .any(|component| !component.is_empty() && SENSITIVE_KEY_COMPONENTS.contains(&component))
}

fn is_known_payload_key(key: &str) -> bool {
    IDENTIFIER_KEYS.contains(&key)
        || SENSITIVE_KEYS.contains(&key)
        || SAFE_VALUE_KEYS.contains(&key)
        || NUMBER_VALUE_KEYS.contains(&key)
        || BOOLEAN_VALUE_KEYS.contains(&key)
}

fn requires_string_value(key: &str) -> bool {
    IDENTIFIER_KEYS.contains(&key) || SAFE_VALUE_KEYS.contains(&key)
}

const IDENTIFIER_KEYS: [&str; 11] = [
    "session_id",
    // The session a fork was copied from, added by the sender from the process's own
    // arguments. A session identifier like the one above, and labelled the same way, so the
    // engine can match it against the row that identifier already has.
    "forked_from_session_id",
    "turn_id",
    "thread_id",
    "conversation_id",
    "prompt_id",
    "tool_use_id",
    "parent_tool_use_id",
    "subagent_id",
    "agent_id",
    "call_id",
];

const SENSITIVE_KEYS: [&str; 33] = [
    "api_key",
    "arguments",
    "authorization",
    "command",
    "command_line",
    "content",
    "cwd",
    "description",
    "env",
    "environment",
    "file_path",
    "input",
    "instructions",
    "message",
    "path",
    "prompt",
    "query",
    "secret",
    "stderr",
    "stdin",
    "stdout",
    "text",
    "token",
    "tool_input",
    "tool_result",
    "tool_output",
    "tool_response",
    "transcript_path",
    "url",
    "user_prompt",
    "last_assistant_message",
    "background_tasks",
    "session_crons",
];

const SENSITIVE_KEY_COMPONENTS: [&str; 5] = ["credential", "password", "secret", "token", "tokens"];

const SAFE_VALUE_KEYS: [&str; 6] = [
    "hook_event_name",
    "error",
    "permission_mode",
    "source",
    "tool_name",
    "tool_use_type",
];

const NUMBER_VALUE_KEYS: [&str; 1] = ["duration_ms"];
const BOOLEAN_VALUE_KEYS: [&str; 2] = ["stop_hook_active", "success"];

/// Whether this word may stay as it is under this key. Everything a list does not name is
/// redacted: a word from an agent must not reach the app unread.
fn supports_value(key: &str, value: &str) -> bool {
    match key {
        "error" => value == "rate_limit",
        "hook_event_name" => HookEventName::named(value).is_some(),
        "permission_mode" => [
            "default",
            "dontAsk",
            "acceptEdits",
            "plan",
            "bypassPermissions",
            "read-only",
            "workspace-write",
            "danger-full-access",
        ]
        .contains(&value),
        // `fork` is the documented start of a session copied with `--fork-session`, which is
        // how `/bg` and `/fork` continue a conversation in a new process.
        "source" => ["startup", "resume", "clear", "compact", "fork"].contains(&value),
        "tool_name" => [
            "AskUserQuestion",
            "Bash",
            "Edit",
            "ExitPlanMode",
            "Glob",
            "Grep",
            "NotebookEdit",
            "PowerShell",
            "Read",
            "Skill",
            "Task",
            "TaskOutput",
            "TodoWrite",
            "WebFetch",
            "WebSearch",
            "Write",
        ]
        .contains(&value),
        "tool_use_type" => ["function", "shell"].contains(&value),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::canonical_key;

    #[test]
    fn a_key_is_one_key_however_it_is_spelled() {
        for spelling in [
            "tool_use_id",
            "toolUseId",
            "tool-use-id",
            "Tool Use Id",
            "__tool__use__id__",
            "tool.use.id",
        ] {
            assert_eq!(canonical_key(spelling), "tool_use_id", "{spelling}");
        }
        // No underscore inside a run of capitals: only a lowercase letter or a digit before a
        // capital starts a new word.
        assert_eq!(canonical_key("toolUseID"), "tool_use_id");
        assert_eq!(canonical_key("HTTPRequest"), "httprequest");
        assert_eq!(canonical_key("sha256Sum"), "sha256_sum");
        assert_eq!(canonical_key("apiKey"), "api_key");
    }

    #[test]
    fn a_key_in_another_script_has_no_letters_left() {
        assert_eq!(canonical_key("ключ"), "");
        assert_eq!(canonical_key("naïve_key"), "na_ve_key");
        assert_eq!(canonical_key(""), "");
    }
}
