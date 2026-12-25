//! An agent's hooks (`agent_install`) and changing them (`tooling_changes`), for a shell that asks
//! through the bridge. The shell reads, copies, locks and writes the files; a question about one
//! carries its bytes beside it.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent_install::{
    CLAUDE_PLUGIN_NAME, HookDelivery, HooksFileChange, Unreadable, adding_our_hooks, backup_name,
    change_codex_hooks, claude_hooks_document, claude_plugin_manifest, configuration_file, hooks,
    installation_state, is_our_plugin_manifest, read_codex_hooks_file, read_hooks_file,
    removing_our_hooks, sender_paths,
};
use crate::json::JsonValue;
use crate::memory_files::moment_at;
use crate::tooling_bridge::{state_form, state_of};
use crate::tooling_changes::{Failure, Line, Step, failed_in_the_log, failed_on_the_page, step};
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// `{"pluginName": …}`: the folder of the plugin Claude Code gets.
    Words,
    /// The plugin's two files: `{"manifest": …, "hooks": …}`.
    ClaudePlugin { sender: String },
    /// How far an installation got, from the senders `senders` found in the file and those of
    /// them that are `gone` from the disk. `installedByUs` says the app wrote these records,
    /// `heard` that something has arrived.
    State {
        agent: AgentSource,
        senders: BTreeMap<String, String>,
        gone: BTreeSet<String>,
        delivery: Delivery,
    },
    /// What a press does: `install`, `remove`, `nothing` or the name of a failure.
    #[serde(rename_all = "camelCase")]
    Step {
        state: Value,
        is_listed: bool,
        exists: bool,
        allows_removal: bool,
    },
    /// A reason in words.
    Failure { failure: FailureName, path: String },
    /// `{"page": …, "log": …}` about a change that failed for `reason`.
    Failed { reason: String },
    /// A line of the event log.
    Line { agent: AgentSource, line: LineForm },
    /// The name of a copy of `file` made `at` seconds after 2001 began; `attempt` counts from one.
    BackupName { file: String, at: f64, attempt: u32 },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Delivery {
    Arrived,
    NothingSinceInstall,
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FailureName {
    NotOurs,
    Unreadable,
    MissingFolder,
    ChangedMeanwhile,
    Busy,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum LineForm {
    HooksRemoved { folder: Option<String> },
    AlreadyListed { folder: String },
    Listed { folder: String },
    NoLongerListed { folder: String },
    FolderIsGone { folder: String },
    SharedWith { file: String, other: String },
    LeftUnread { file: String },
    LeftNotOurs { file: String },
    RemainsRemoved { folder: String },
    GitHookRemoved { folder: String },
}

impl LineForm {
    fn line(&self) -> Line<'_> {
        match self {
            Self::HooksRemoved { folder } => Line::HooksRemoved {
                folder: folder.as_deref(),
            },
            Self::AlreadyListed { folder } => Line::AlreadyListed { folder },
            Self::Listed { folder } => Line::Listed { folder },
            Self::NoLongerListed { folder } => Line::NoLongerListed { folder },
            Self::FolderIsGone { folder } => Line::FolderIsGone { folder },
            Self::SharedWith { file, other } => Line::SharedWith { file, other },
            Self::LeftUnread { file } => Line::LeftUnread { file },
            Self::LeftNotOurs { file } => Line::LeftNotOurs { file },
            Self::RemainsRemoved { folder } => Line::RemainsRemoved { folder },
            Self::GitHookRemoved { folder } => Line::GitHookRemoved { folder },
        }
    }
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => json!({ "pluginName": CLAUDE_PLUGIN_NAME }),
        Rule::ClaudePlugin { sender } => json!({
            "manifest": file_text(&claude_plugin_manifest())?,
            "hooks": file_text(&claude_hooks_document(&sender, &hooks(AgentSource::Claude)))?,
        }),
        Rule::State {
            agent,
            senders,
            gone,
            delivery,
        } => {
            let delivery = match delivery {
                Delivery::Arrived => HookDelivery::Arrived,
                Delivery::NothingSinceInstall => HookDelivery::NothingSinceInstall,
                Delivery::Unknown => HookDelivery::Unknown,
            };
            state_form(&installation_state(
                &senders,
                &hooks(agent),
                |sender| !gone.contains(sender),
                delivery,
            ))
        }
        Rule::Step {
            state,
            is_listed,
            exists,
            allows_removal,
        } => json!(
            match step(&state_of(&state)?, is_listed, exists, allows_removal) {
                Step::Install => "install",
                Step::Remove => "remove",
                Step::Nothing => "nothing",
                Step::Refuse(failure) => failure_name(failure),
            }
        ),
        Rule::Failure { failure, path } => json!(
            match failure {
                FailureName::NotOurs => Failure::NotOurs,
                FailureName::Unreadable => Failure::Unreadable,
                FailureName::MissingFolder => Failure::MissingFolder,
                FailureName::ChangedMeanwhile => Failure::ChangedMeanwhile,
                FailureName::Busy => Failure::Busy,
            }
            .text(&path)
        ),
        Rule::Failed { reason } => json!({
            "page": failed_on_the_page(&reason),
            "log": failed_in_the_log(&reason),
        }),
        Rule::Line { agent, line } => json!(line.line().text(agent)),
        Rule::BackupName { file, at, attempt } => {
            json!(backup_name(&file, moment_at(at)?, attempt)?)
        }
    })
}

const fn failure_name(failure: Failure) -> &'static str {
    match failure {
        Failure::NotOurs => "notOurs",
        Failure::Unreadable => "unreadable",
        Failure::MissingFolder => "missingFolder",
        Failure::ChangedMeanwhile => "changedMeanwhile",
        Failure::Busy => "busy",
    }
}

/// A question about the bytes of one of the agent's files. `exists: false` is no file, which is
/// not an empty one.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// The sender each event is registered against: `{"senders": {…}}`, or `{"unreadable": true}`.
    Senders { agent: AgentSource, exists: bool },
    /// What Codex's `hooks.json` becomes with our hooks in it, or without them when no `sender` is
    /// given: `{"unchanged": true}`, `{"write": …, "backUp": …}` or `{"unreadable": true}`.
    CodexChange {
        exists: bool,
        sender: Option<String>,
    },
    /// Whether a manifest is the one the installer writes.
    IsOurManifest,
}

pub(crate) fn read(reading: Reading, bytes: &[u8]) -> Option<Value> {
    let unreadable = json!({ "unreadable": true });
    Some(match reading {
        Reading::Senders { agent, exists } => {
            let bytes = exists.then_some(bytes);
            let document = match agent {
                AgentSource::Claude => read_hooks_file(bytes),
                AgentSource::Codex => read_codex_hooks_file(bytes),
            };
            match document {
                Ok(document) => json!({ "senders": document
                    .map(|document| sender_paths(&document, agent))
                    .unwrap_or_default() }),
                Err(Unreadable) => unreadable,
            }
        }
        Reading::CodexChange { exists, sender } => {
            let codex = AgentSource::Codex;
            let change = change_codex_hooks(exists.then_some(bytes), |document| match &sender {
                Some(sender) => adding_our_hooks(document, codex, sender, &hooks(codex)),
                None => removing_our_hooks(document, codex),
            });
            match change {
                Ok(HooksFileChange::Unchanged) => json!({ "unchanged": true }),
                Ok(HooksFileChange::Write { document, back_up }) => {
                    json!({ "write": file_text(&document)?, "backUp": back_up })
                }
                Err(Unreadable) => unreadable,
            }
        }
        Reading::IsOurManifest => json!(is_our_plugin_manifest(bytes)),
    })
}

fn file_text(document: &JsonValue) -> Option<String> {
    String::from_utf8(configuration_file(document)?).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "agentInstallRule", "rule": rule });
        let answer = crate::engine_bridge::query(question.to_string().as_bytes()).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    fn read(reading: &Value, bytes: &[u8]) -> Value {
        let question = json!({ "op": "agentInstallFile", "reading": reading });
        let answer =
            crate::engine_bridge::query_about(question.to_string().as_bytes(), bytes).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn the_plugins_file_reads_back_as_a_whole_installation() {
        let plugin = ask(&json!({ "rule": "claudePlugin", "sender": "/A/Agent Watch/send" }));
        assert_eq!(
            read(
                &json!({ "rule": "isOurManifest" }),
                plugin["manifest"].as_str().unwrap().as_bytes()
            ),
            json!(true)
        );
        let found = read(
            &json!({ "rule": "senders", "agent": "claude", "exists": true }),
            plugin["hooks"].as_str().unwrap().as_bytes(),
        );
        let state = |gone: &[&str], delivery: &str| {
            ask(
                &json!({ "rule": "state", "agent": "claude", "senders": found["senders"],
                "gone": gone, "delivery": delivery }),
            )
        };
        assert_eq!(state(&[], "arrived"), json!({ "kind": "installed" }));
        assert_eq!(
            state(&[], "nothingSinceInstall"),
            json!({ "kind": "unheard" })
        );
        assert_eq!(
            state(&["/A/Agent Watch/send"], "arrived"),
            json!({ "kind": "stale", "senderPaths": ["/A/Agent Watch/send"] })
        );
    }

    #[test]
    fn no_file_and_an_unreadable_one_are_told_apart() {
        let senders = |exists: bool, bytes: &[u8]| {
            read(
                &json!({ "rule": "senders", "agent": "codex", "exists": exists }),
                bytes,
            )
        };
        assert_eq!(senders(false, b""), json!({ "senders": {} }));
        assert_eq!(senders(true, b""), json!({ "unreadable": true }));
        assert_eq!(senders(true, b"[]"), json!({ "unreadable": true }));
    }

    #[test]
    fn codexs_file_is_written_once_and_copied_when_it_was_there() {
        let change = |exists: bool, sender: Option<&str>, bytes: &[u8]| {
            read(
                &json!({ "rule": "codexChange", "exists": exists, "sender": sender }),
                bytes,
            )
        };
        let first = change(false, Some("/send"), b"");
        assert_eq!(first["backUp"], json!(false));
        let written = first["write"].as_str().unwrap().as_bytes();
        assert_eq!(
            change(true, Some("/send"), written),
            json!({ "unchanged": true })
        );
        let removed = change(true, None, written);
        assert_eq!(removed["backUp"], json!(true));
        assert_eq!(change(true, None, b"{}"), json!({ "unchanged": true }));
        assert_eq!(change(true, None, b"{"), json!({ "unreadable": true }));
    }

    #[test]
    fn a_press_a_reason_and_a_line_are_named_as_the_shell_reads_them() {
        let step = |state: Value, exists: bool| {
            ask(
                &json!({ "rule": "step", "state": state, "isListed": true, "exists": exists,
                "allowsRemoval": true }),
            )
        };
        assert_eq!(step(json!({ "kind": "absent" }), true), json!("install"));
        assert_eq!(
            step(json!({ "kind": "absent" }), false),
            json!("missingFolder")
        );
        assert_eq!(step(json!({ "kind": "installed" }), true), json!("remove"));
        assert_eq!(
            ask(&json!({ "rule": "failure", "failure": "changedMeanwhile", "path": "/f" })),
            json!("/f changed while it was being edited; try again")
        );
        assert_eq!(
            ask(&json!({ "rule": "line", "agent": "codex",
                "line": { "kind": "sharedWith", "file": "/a", "other": "/b" } })),
            json!("/a is also used by /b — left as it is")
        );
        assert_eq!(
            ask(&json!({ "rule": "line", "agent": "codex", "line": { "kind": "hooksRemoved" } })),
            json!("Codex hooks removed")
        );
        assert_eq!(
            ask(&json!({ "rule": "backupName", "file": "hooks.json", "at": 0.0, "attempt": 2 })),
            json!("hooks.json.agentwatch-backup-2001-01-01T00-00-00Z-2")
        );
    }
}
