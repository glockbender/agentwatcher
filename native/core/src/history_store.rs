//! When the session memory, `sessions-remembered.json`, is written again.
//!
//! A session appearing or leaving, entering or leaving a wait, a dialog or a Codex question
//! opening or closing, and a process pairing appearing or going are written at once: they are
//! what the next launch reads, and quitting a second later must not lose them. Everything else —
//! an age, a model, a context count — waits out a minute, since being behind on those costs a
//! restored row a minute of apparent silence and nothing more.
//!
//! The bytes are `memory_files::session_memory_file`; writing them, and failing open when that
//! does not work, is the caller's.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::history::{RememberedWait, records};
use crate::process::RememberedAgentProcess;
use crate::session::SessionSnapshot;
use crate::time::Moment;

/// How long a written age stands before a newer one replaces it on disk.
pub const WRITE_RESOLUTION: Duration = Duration::from_secs(60);

/// What the file was last written with, which decides whether the next list is worth writing.
/// A launch starts with nothing written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryWrites {
    last_write_at: Option<Moment>,
    written_identities: BTreeSet<String>,
}

impl HistoryWrites {
    /// What a caller that keeps this between calls hands back: when the file was last written
    /// and the identities it was written with.
    pub const fn resumed(
        last_write_at: Option<Moment>,
        written_identities: BTreeSet<String>,
    ) -> Self {
        Self {
            last_write_at,
            written_identities,
        }
    }

    pub const fn last_write_at(&self) -> Option<Moment> {
        self.last_write_at
    }

    pub const fn written_identities(&self) -> &BTreeSet<String> {
        &self.written_identities
    }

    /// Whether this session list goes to disk now, remembering that it did. The first list of
    /// a launch is always written, and so is one from a clock set back.
    ///
    /// `awaiting` is the waits the engine is still checking, as `history::records` takes them,
    /// and `agent_processes` which session each live agent process is.
    pub fn should_write(
        &mut self,
        sessions: &[SessionSnapshot],
        awaiting: &BTreeMap<String, RememberedWait>,
        agent_processes: &[RememberedAgentProcess],
        moment: Moment,
    ) -> bool {
        let identities = identities(&records(sessions, awaiting), agent_processes);
        let within_window = self.last_write_at.is_some_and(|last| {
            moment
                .elapsed_since(last)
                .is_some_and(|elapsed| elapsed < WRITE_RESOLUTION)
        });
        if identities == self.written_identities && within_window {
            return false;
        }
        self.written_identities = identities;
        self.last_write_at = Some(moment);
        true
    }
}

/// What has to be on disk the moment it changes: which sessions there are, which of them is
/// waiting for what, and which process is which session.
fn identities(
    records: &[SessionSnapshot],
    agent_processes: &[RememberedAgentProcess],
) -> BTreeSet<String> {
    records
        .iter()
        .map(identity)
        .chain(agent_processes.iter().map(|pairing| {
            format!(
                "process\u{1}{}\u{1}{}",
                pairing.process_label(),
                pairing.session_label
            )
        }))
        .collect()
}

/// Every dialog counts, each by its owner as well as its call: two subagents can be asked at
/// once, and both questions can name a call this app never heard of.
fn identity(record: &SessionSnapshot) -> String {
    let dialogs = record.unanswered_dialogs();
    let mut parts = vec![
        record.id().to_owned(),
        format!("{:?}", record.phase),
        dialogs.len().to_string(),
    ];
    for dialog in dialogs {
        parts.push(dialog.agent_id.clone().unwrap_or_default());
        parts.push(dialog.activity_id.clone().unwrap_or_default());
    }
    parts.extend(
        record
            .pending_codex_questions()
            .into_iter()
            .flat_map(BTreeMap::keys)
            .cloned(),
    );
    parts.join("\u{1}")
}
