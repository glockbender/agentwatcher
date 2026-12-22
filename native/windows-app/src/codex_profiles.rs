//! The Codex quota of one agent folder, from the transcripts of the chats observed in it: the
//! twin of Swift's `CodexTranscriptIndex` and of `CodexProfileUsage.latest(in:)`. What a
//! transcript's tail says is the core's (`codex_quota`), and which file is a chat's is too
//! (`transcript_locator::unique_matches`); this walks the folder and reads the tails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use agent_watch_core::agent_folders::transcript_root_name;
use agent_watch_core::codex_quota::{CodexProfileUsage, latest_in_tail};
use agent_watch_core::transcript_locator::unique_matches;
use agent_watch_core::wire::AgentSource;

use crate::transcript_files::{Named, Walk, components, tail};

/// Where the observed chats' transcripts are in one profile folder. Each chat is looked for once,
/// so a new chat costs one walk of the folder's transcripts and a closed one costs none. A chat
/// whose transcript appears after it was looked for stays unfound until the index is replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexTranscriptIndex {
    searched: BTreeSet<String>,
    files: BTreeMap<String, PathBuf>,
}

impl CodexTranscriptIndex {
    /// Looks in `folder`, a Codex home, for the chats of `labels` not looked for yet. A walk
    /// that was cancelled leaves the index as it was.
    pub fn locate(&mut self, labels: &BTreeSet<String>, folder: &Path, cancelled: &AtomicBool) {
        let missing: BTreeSet<String> = labels.difference(&self.searched).cloned().collect();
        if missing.is_empty() {
            return;
        }
        let root = folder.join(transcript_root_name(AgentSource::Codex));
        let files = Walk::new(&root, cancelled).map(|file| Named((components(&file), file)));
        let found = unique_matches(&missing, AgentSource::Codex, [(components(&root), files)]);
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        self.searched.extend(missing);
        self.files
            .extend(found.into_iter().map(|(label, named)| (label, named.0.1)));
    }

    /// The newest reading among the chats of `labels` whose transcripts were found.
    pub fn latest_usage(
        &self,
        labels: &BTreeSet<String>,
        cancelled: &AtomicBool,
    ) -> Option<CodexProfileUsage> {
        let mut newest: Option<CodexProfileUsage> = None;
        for label in labels {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let reading = self
                .files
                .get(label)
                .filter(|file| is_regular(file))
                .and_then(|file| tail(file))
                .and_then(|bytes| latest_in_tail(&bytes, label));
            let Some(reading) = reading else {
                continue;
            };
            if newest
                .as_ref()
                .is_none_or(|held| held.limits.observed_at < reading.limits.observed_at)
            {
                newest = Some(reading);
            }
        }
        newest
    }
}

/// A file of its own, not a link to one elsewhere, as Swift's `isRegularTranscript`.
fn is_regular(file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file())
}
