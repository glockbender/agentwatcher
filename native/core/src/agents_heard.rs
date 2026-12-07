//! `agents-heard.json`: when Agent Watch last had anything from each of an agent's folders, and
//! which folders it put its hooks into itself.
//!
//! One question this answers and nothing else can: whether an installation has ever worked.
//! Hook records on disk say what a configuration asks for, not what an agent does with it —
//! Codex skips a hook it has not been told to trust, so the records sit there complete and
//! silent. Kept per folder, because Codex asks for that trust in every folder separately.
//!
//! The file is the Swift app's, written by its standard encoder with no options, so its form is
//! the format: `{"heard":{key: seconds since 1970},"installed":[key, …]}`. Unlike the files in
//! `memory_files`, a moment here counts from 1970. A key is the agent's name for its default
//! folder and `agent@label` for a folder a person listed.
//!
//! Read the way the Swift app reads it: both keys and their types or nothing at all, then every
//! key this app could not have written is dropped on its own. The bytes come from the caller and
//! go back to it, and so does the decision to write them: each change says whether it is worth a
//! write.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::agent_install::HookDelivery;
use crate::json::FirstValueWins;
use crate::text::sanitized_folder_label;
use crate::time::Moment;
use crate::wire::AgentSource;

/// Which of an agent's folders a fact about its hooks is about.
///
/// The default folder is a case of its own rather than a label like the others: it is what
/// every fact meant before folders were told apart, and a file written then still reads the
/// same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HeardFolder {
    Default,
    /// A folder a person listed, by `agent_folders::folder_label`.
    Listed {
        label: String,
    },
}

impl HeardFolder {
    /// The key one agent's folder is kept under in the file.
    pub fn key(&self, source: AgentSource) -> String {
        match self {
            Self::Default => source.name().to_owned(),
            Self::Listed { label } => format!("{}@{label}", source.name()),
        }
    }

    /// The agent and folder a key in the file names, or `None` for a key this app never wrote.
    pub fn parse(key: &str) -> Option<(AgentSource, Self)> {
        let (name, label) = match key.split_once('@') {
            Some((name, label)) => (name, Some(label)),
            None => (key, None),
        };
        let source = AgentSource::named(name)?;
        let Some(label) = label else {
            return Some((source, Self::Default));
        };
        let label = sanitized_folder_label(Some(label))?;
        Some((
            source,
            Self::Listed {
                label: label.to_owned(),
            },
        ))
    }
}

/// How long a moment held in memory stands before a newer one is worth a write.
///
/// The Swift app compares with the moment it last *held*, not the one it last wrote: events
/// closer together than this never rewrite the file, however long they go on.
const RESOLUTION_SECONDS: f64 = 60.0;

/// What the file says, and what has changed since it was read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentsHeard {
    /// Seconds since 1970, as the file holds them. A number no `Moment` can hold is still a
    /// moment something was heard: whether a key is here is the fact, not what it holds.
    heard: BTreeMap<String, f64>,
    installed: BTreeSet<String>,
}

impl AgentsHeard {
    /// What a file's bytes say: nothing, when they are not the file.
    pub fn read(bytes: &[u8]) -> Self {
        let Some(document) = read_document(bytes) else {
            return Self::default();
        };
        let known = |key: &String| HeardFolder::parse(key).is_some();
        Self {
            heard: document
                .heard
                .into_iter()
                .filter(|(key, _)| known(key))
                .collect(),
            installed: document.installed.into_iter().filter(known).collect(),
        }
    }

    /// What is known about the records in one of this agent's folders ever having run.
    pub fn delivery(&self, source: AgentSource, folder: &HeardFolder) -> HookDelivery {
        let key = folder.key(source);
        if self.heard.contains_key(&key) {
            return HookDelivery::Arrived;
        }
        // The narrow claim: silence is only evidence about records this app put there. Anything
        // else may have been working for months before it started keeping track.
        if self.installed.contains(&key) {
            HookDelivery::NothingSinceInstall
        } else {
            HookDelivery::Unknown
        }
    }

    /// Whether anything at all has arrived from this agent, from any of its folders.
    pub fn has_heard(&self, source: AgentSource) -> bool {
        self.heard
            .keys()
            .any(|key| HeardFolder::parse(key).is_some_and(|(heard, _)| heard == source))
    }

    /// Records that Agent Watch installed hooks into this folder itself, which is what makes a
    /// later silence worth reporting. Says whether the file is worth writing.
    pub fn record_install(&mut self, source: AgentSource, folder: &HeardFolder) -> bool {
        self.installed.insert(folder.key(source))
    }

    /// Gives the claim up again, because records a person restores by hand are not ours to
    /// report on. Says whether the file is worth writing.
    pub fn forget_install(&mut self, source: AgentSource, folder: &HeardFolder) -> bool {
        self.installed.remove(&folder.key(source))
    }

    /// Records that something arrived from this agent's folder, including an event the app
    /// could not understand: it still crossed the socket. Says whether the file is worth
    /// writing: the first time, when the clock went backwards — the stored moment would stay
    /// ahead of every later one — and when a minute has passed since the moment held before.
    pub fn record(&mut self, source: AgentSource, folder: &HeardFolder, at: Moment) -> bool {
        let moment = unix_seconds(at);
        let Some(previous) = self.heard.insert(folder.key(source), moment) else {
            return true;
        };
        moment < previous || moment - previous >= RESOLUTION_SECONDS
    }

    /// The file's bytes, or `None` when they cannot be written — the Swift app then writes
    /// nothing, and loses one sentence on a page rather than an event.
    ///
    /// Every number here is finite: it was read from JSON, which refuses one too large for a
    /// double, or made from a moment.
    pub fn file(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(&Document {
            heard: self.heard.clone(),
            installed: self.installed.iter().cloned().collect(),
        })
        .ok()
    }
}

/// The file's shape, field by field: a value missing or of another type makes the whole file
/// unreadable, as the Swift decoder reads it.
#[derive(Serialize, Deserialize)]
struct Document {
    #[serde(rename = "heard")]
    heard: BTreeMap<String, f64>,
    #[serde(rename = "installed")]
    installed: Vec<String>,
}

fn read_document(bytes: &[u8]) -> Option<Document> {
    let FirstValueWins(value) = serde_json::from_slice(bytes).ok()?;
    serde_json::from_value(value).ok()
}

/// A moment as the file writes it: seconds since 1970, as a double.
fn unix_seconds(moment: Moment) -> f64 {
    const NANOSECONDS: i64 = 1_000_000_000;
    let nanoseconds = moment.unix_nanoseconds();
    let (whole, part) = (
        nanoseconds.div_euclid(NANOSECONDS),
        nanoseconds.rem_euclid(NANOSECONDS),
    );
    #[expect(
        clippy::cast_precision_loss,
        reason = "a moment holds at most about ten billion seconds, well below 2^53, and the \
                  part of a second is below a billion"
    )]
    let seconds = whole as f64 + part as f64 / 1e9;
    seconds
}
