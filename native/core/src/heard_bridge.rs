//! `agents-heard.json` for a shell that asks through the bridge (`agents_heard`): what the file
//! says, each change to it and whether that change is worth a write, and the two questions the
//! shell asks of it.
//!
//! The shell holds the file's form between questions — the one this module last gave — and sends
//! it with each: the moment held in memory, not the one written, is what a new event is compared
//! with. The bytes to write come from here too, so the file has one writer's form.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent_install::HookDelivery;
use crate::agents_heard::{AgentsHeard, HeardFolder};
use crate::engine_bridge::moment;
use crate::wire::AgentSource;

/// One change to, or question about, the file as the shell holds it.
#[derive(Deserialize)]
#[serde(tag = "kind")]
pub(crate) enum Change {
    #[serde(rename = "recordInstall")]
    RecordInstall {
        agent: String,
        label: Option<String>,
    },
    #[serde(rename = "forgetInstall")]
    ForgetInstall {
        agent: String,
        label: Option<String>,
    },
    /// `at`: seconds since 2001, as every moment the bridge carries.
    #[serde(rename = "record")]
    Record {
        agent: String,
        label: Option<String>,
        at: f64,
    },
    #[serde(rename = "delivery")]
    Delivery {
        agent: String,
        label: Option<String>,
    },
    #[serde(rename = "hasHeard")]
    HasHeard { agent: String },
}

/// What the file's bytes say, in the form the shell holds: `{"heard": {key: seconds since 1970},
/// "installed": [key, …]}`, empty when the bytes are not the file.
pub(crate) fn read(bytes: &[u8]) -> Option<Value> {
    document(&AgentsHeard::read(bytes))
}

/// A change answers `{"document": …, "write": bool, "file": text}` — the form to hold next and,
/// when `write`, the bytes to write; a question answers its value. `None` when the form is not
/// one this module gave, or the change names an agent or folder it does not know.
pub(crate) fn answer(held: &Value, change: Change) -> Option<Value> {
    if !held.get("heard")?.is_object() || !held.get("installed")?.is_array() {
        return None;
    }
    let mut heard = AgentsHeard::read(&serde_json::to_vec(held).ok()?);
    let write = match change {
        Change::RecordInstall { agent, label } => {
            heard.record_install(source_of(&agent)?, &folder_of(label)?)
        }
        Change::ForgetInstall { agent, label } => {
            heard.forget_install(source_of(&agent)?, &folder_of(label)?)
        }
        Change::Record { agent, label, at } => {
            heard.record(source_of(&agent)?, &folder_of(label)?, moment(at)?)
        }
        Change::Delivery { agent, label } => {
            let delivery = match heard.delivery(source_of(&agent)?, &folder_of(label)?) {
                HookDelivery::Arrived => "arrived",
                HookDelivery::NothingSinceInstall => "nothingSinceInstall",
                HookDelivery::Unknown => "unknown",
            };
            return Some(json!(delivery));
        }
        Change::HasHeard { agent } => return Some(json!(heard.has_heard(source_of(&agent)?))),
    };
    let file = heard.file()?;
    Some(json!({
        "document": serde_json::from_slice::<Value>(&file).ok()?,
        "write": write,
        "file": String::from_utf8(file).ok()?,
    }))
}

fn document(heard: &AgentsHeard) -> Option<Value> {
    serde_json::from_slice(&heard.file()?).ok()
}

fn source_of(name: &str) -> Option<AgentSource> {
    AgentSource::named(name)
}

/// The default folder for no label. A label the file would not keep as it is — one this app
/// could not have written — is refused rather than kept under another key.
fn folder_of(label: Option<String>) -> Option<HeardFolder> {
    let Some(label) = label else {
        return Some(HeardFolder::Default);
    };
    match HeardFolder::parse(&format!("claude@{label}"))? {
        (_, HeardFolder::Listed { label: kept }) if kept == label => {
            Some(HeardFolder::Listed { label })
        }
        _ => None,
    }
}
