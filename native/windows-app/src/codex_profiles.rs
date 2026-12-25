//! The Codex quota of one agent folder, from the transcripts of the chats observed in it: the
//! twin of Swift's `CodexTranscriptIndex`. What a transcript's tail says and which reading is the
//! newest are the core's (`codex_quota`), and which file is a chat's is too
//! (`transcript_locator::unique_matches`); this walks the folder and reads the tails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use agent_watch_core::agent_folders::transcript_root_name;
use agent_watch_core::codex_quota::{CodexProfileUsage, latest_in_tail, newest_reading};
use agent_watch_core::wire::AgentSource;

use crate::transcript_files::{find_each, is_regular, tail};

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
        let found = find_each(&missing, AgentSource::Codex, &[root], cancelled);
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        self.searched.extend(missing);
        self.files.extend(found);
    }

    /// The newest reading among the chats of `labels` whose transcripts were found.
    pub fn latest_usage(
        &self,
        labels: &BTreeSet<String>,
        cancelled: &AtomicBool,
    ) -> Option<CodexProfileUsage> {
        let readings: Vec<CodexProfileUsage> = labels
            .iter()
            .take_while(|_| !cancelled.load(Ordering::Relaxed))
            .filter_map(|label| {
                let file = self.files.get(label).filter(|file| is_regular(file))?;
                latest_in_tail(&tail(file)?, label)
            })
            .collect();
        let newest = newest_reading(readings.iter().map(|usage| usage.limits.observed_at))?;
        readings.into_iter().nth(newest)
    }
}
