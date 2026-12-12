//! The Tooling page's rules, for a shell that asks through the bridge (`tooling_page`,
//! `tooling_text`): the agents' sections, the note about the sender, the empty widget's complaint
//! and the words the page and its guide say about hooks.
//!
//! The shell reads the disk and sends what it read with the question: every rule here answers from
//! what it is given and asks nothing back, so nothing replays (ADR-0050 is for the rules that do).
//! The IDE section stays the shell's until step 5.6.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent_install::InstallationState;
use crate::tooling_page::{
    Action, FolderReading, Press, Row, RowStatus, Section, agent_sections, sender_note,
};
use crate::tooling_text::{
    agent_installation_text, complaint, hook_action_title, hook_next_step, hook_state_text,
    hooks_installed_message, setup_connection_text, setup_widget_toggle_text,
};
use crate::wire::AgentSource;

/// One question, named by its rule.
#[derive(Deserialize)]
#[serde(tag = "rule")]
pub(crate) enum Rule {
    /// Each agent's default folder — its state and the file this app writes there — and every
    /// folder of the agent, by agent name. `home` is the account's home folder, which a listed
    /// folder's title is written from.
    #[serde(rename = "agentSections")]
    AgentSections {
        #[serde(rename = "defaultFolders")]
        default_folders: BTreeMap<String, DefaultFolder>,
        folders: BTreeMap<String, Vec<FolderReadingForm>>,
        home: Option<String>,
    },
    #[serde(rename = "senderNote")]
    SenderNote {
        #[serde(rename = "senderPath")]
        sender_path: String,
        #[serde(rename = "isTiedToThisBuild")]
        is_tied_to_this_build: bool,
    },
    /// Every folder's state of every agent.
    #[serde(rename = "complaint")]
    Complaint { states: Vec<Value> },
    #[serde(rename = "hookStateText")]
    HookStateText { state: Value },
    #[serde(rename = "hookActionTitle")]
    HookActionTitle { state: Value },
    /// `folder` is a listed folder, `null` for the agent's default one.
    #[serde(rename = "hookNextStep")]
    HookNextStep {
        state: Value,
        agent: String,
        path: String,
        folder: Option<String>,
    },
    #[serde(rename = "hooksInstalledMessage")]
    HooksInstalledMessage {
        agent: String,
        folder: Option<String>,
    },
    /// Where the agent's program was found, `null` when it was not.
    #[serde(rename = "agentInstallationText")]
    AgentInstallationText { path: Option<String> },
    #[serde(rename = "setupWidgetToggleText")]
    SetupWidgetToggleText { shortcut: Option<String> },
    #[serde(rename = "setupConnectionText")]
    SetupConnectionText { state: Value },
}

#[derive(Deserialize)]
pub(crate) struct DefaultFolder {
    state: Value,
    #[serde(rename = "hooksPath")]
    hooks_path: String,
}

#[derive(Deserialize)]
pub(crate) struct FolderReadingForm {
    folder: String,
    #[serde(rename = "isDefault")]
    is_default: bool,
    exists: bool,
    state: Value,
    #[serde(rename = "hooksPath")]
    hooks_path: String,
}

/// The rule's answer, or `None` for a question the core cannot read: an agent it does not know, a
/// state with no such kind, an agent the sections are not told about.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::AgentSections {
            default_folders,
            folders,
            home,
        } => {
            if default_folders
                .keys()
                .any(|name| AgentSource::named(name).is_none())
            {
                return None;
            }
            let mut defaults = BTreeMap::new();
            for source in AgentSource::ALL {
                let folder = default_folders.get(source.name())?;
                defaults.insert(
                    source,
                    (state_of(&folder.state)?, folder.hooks_path.clone()),
                );
            }
            let mut listed = BTreeMap::new();
            for (name, readings) in &folders {
                let source = AgentSource::named(name)?;
                listed.insert(
                    source,
                    readings
                        .iter()
                        .map(reading_of)
                        .collect::<Option<Vec<_>>>()?,
                );
            }
            let sections = agent_sections(
                |source| {
                    defaults
                        .get(&source)
                        .map_or(InstallationState::Unreadable, |folder| folder.0.clone())
                },
                |source| {
                    defaults
                        .get(&source)
                        .map(|folder| folder.1.clone())
                        .unwrap_or_default()
                },
                |source| listed.get(&source).cloned().unwrap_or_default(),
                home.as_deref(),
            );
            Value::Array(sections.iter().map(section_form).collect())
        }
        Rule::SenderNote {
            sender_path,
            is_tied_to_this_build,
        } => sender_note(&sender_path, is_tied_to_this_build)
            .map_or(Value::Null, |row| row_form(&row)),
        Rule::Complaint { states } => {
            let states = states.iter().map(state_of).collect::<Option<Vec<_>>>()?;
            json!(complaint(&states))
        }
        Rule::HookStateText { state } => json!(hook_state_text(&state_of(&state)?)),
        Rule::HookActionTitle { state } => json!(hook_action_title(&state_of(&state)?)),
        Rule::HookNextStep {
            state,
            agent,
            path,
            folder,
        } => json!(hook_next_step(
            &state_of(&state)?,
            AgentSource::named(&agent)?,
            &path,
            folder.as_deref()
        )),
        Rule::HooksInstalledMessage { agent, folder } => {
            json!(hooks_installed_message(
                AgentSource::named(&agent)?,
                folder.as_deref()
            ))
        }
        Rule::AgentInstallationText { path } => json!(agent_installation_text(path.as_deref())),
        Rule::SetupWidgetToggleText { shortcut } => {
            json!(setup_widget_toggle_text(shortcut.as_deref()))
        }
        Rule::SetupConnectionText { state } => json!(setup_connection_text(&state_of(&state)?)),
    })
}

/// `{"kind": …}`, with `missing` for `incomplete` and `senderPaths` for `stale`.
fn state_of(form: &Value) -> Option<InstallationState> {
    let strings = |key: &str| -> Option<Vec<String>> {
        form.get(key)?
            .as_array()?
            .iter()
            .map(|value| value.as_str().map(str::to_owned))
            .collect()
    };
    Some(match form.get("kind")?.as_str()? {
        "absent" => InstallationState::Absent,
        "installed" => InstallationState::Installed,
        "unheard" => InstallationState::Unheard,
        "incomplete" => InstallationState::Incomplete {
            missing: strings("missing")?,
        },
        "stale" => InstallationState::Stale {
            sender_paths: strings("senderPaths")?,
        },
        "unreadable" => InstallationState::Unreadable,
        _ => return None,
    })
}

fn reading_of(form: &FolderReadingForm) -> Option<FolderReading> {
    Some(FolderReading {
        folder: form.folder.clone(),
        is_default: form.is_default,
        exists: form.exists,
        state: state_of(&form.state)?,
        hooks_path: form.hooks_path.clone(),
    })
}

fn section_form(section: &Section) -> Value {
    json!({ "title": section.title, "rows": section.rows.iter().map(row_form).collect::<Vec<_>>() })
}

fn row_form(row: &Row) -> Value {
    json!({
        "title": row.title,
        "status": row.status.map(|status| match status {
            RowStatus::Running => "running",
            RowStatus::NotRunning => "notRunning",
        }),
        "state": row.state,
        "details": row.details,
        "nextStep": row.next_step,
        "actions": row.actions.iter().map(action_form).collect::<Vec<_>>(),
    })
}

fn action_form(action: &Action) -> Value {
    json!({
        "title": action.title,
        "press": press_form(&action.press),
        "isEnabled": action.is_enabled,
        "hint": action.hint,
    })
}

fn press_form(press: &Press) -> Value {
    match press {
        Press::DefaultHooks(source) => json!({ "kind": "defaultHooks", "agent": source.name() }),
        Press::InstallHooks(source) => json!({ "kind": "installHooks", "agent": source.name() }),
        Press::IdePluginsPage {
            data_directory_name,
        } => json!({ "kind": "idePluginsPage", "dataDirectoryName": data_directory_name }),
        Press::IdePluginCheck {
            data_directory_name,
        } => json!({ "kind": "idePluginCheck", "dataDirectoryName": data_directory_name }),
        Press::FolderHooks { source, folder } => {
            json!({ "kind": "folderHooks", "agent": source.name(), "folder": folder })
        }
        Press::AddFolder(source) => json!({ "kind": "addFolder", "agent": source.name() }),
        Press::ForgetFolder { source, folder } => {
            json!({ "kind": "forgetFolder", "agent": source.name(), "folder": folder })
        }
    }
}
