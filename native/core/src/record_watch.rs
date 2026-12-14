//! When Claude Code's own record of a process is read: the one place that says a dialog the
//! session was waiting on is gone.
//!
//! Only while a person is being asked something, which keeps it within the rule against polling:
//! a row nobody is being asked about is not read at all, so the resting state is stopped. Claude
//! only — Codex keeps no such record.
//!
//! Finding the record and reading its bytes is the caller's, and so is the timer:
//! `RecordWatch` says when to start and stop it, which rows to read, and which readings are news.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::process::ClaudeSessionStatus;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::wire::AgentSource;

/// How often a watched record is read: short, because a person is on the other side of it.
pub const READ_INTERVAL: Duration = Duration::from_millis(500);

/// The rows worth reading a record for: a Claude session being asked something, whose process
/// this app knows. Every other row changes by a hook.
pub fn watchable_sessions<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
) -> Vec<&'a SessionSnapshot> {
    sessions
        .into_iter()
        .filter(|session| {
            session.source() == AgentSource::Claude
                && session.phase == SessionPhase::WaitingForUser
                && session.agent_process_id.is_some()
        })
        .collect()
}

/// What a new session list asks of the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordWatchChange {
    /// Nothing is left to read: the timer stops, or stays stopped.
    Stop,
    /// The timer runs on; a row that joined is read at its next tick.
    Keep,
    /// The timer starts, and every watched record is read straight away: the dialog may already
    /// have been answered before this app was looking.
    StartAndReadNow,
}

/// The watched rows, each with its process and the last reading announced for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordWatch {
    watched: BTreeMap<String, Watched>,
    running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Watched {
    process_id: i32,
    announced: Option<ClaudeSessionStatus>,
}

impl RecordWatch {
    /// What a caller that keeps the watch between calls hands back: each watched row with its
    /// process and the reading last announced for it, and whether the timer runs.
    pub fn resumed(
        entries: impl IntoIterator<Item = (String, i32, Option<ClaudeSessionStatus>)>,
        running: bool,
    ) -> Self {
        Self {
            watched: entries
                .into_iter()
                .map(|(id, process_id, announced)| {
                    (
                        id,
                        Watched {
                            process_id,
                            announced,
                        },
                    )
                })
                .collect(),
            running,
        }
    }

    /// Each watched row with its process and the reading last announced for it.
    pub fn entries(&self) -> Vec<(&str, i32, Option<ClaudeSessionStatus>)> {
        self.watched
            .iter()
            .map(|(id, entry)| (id.as_str(), entry.process_id, entry.announced))
            .collect()
    }

    /// Takes the current session list. A row keeps its last announced reading only while it
    /// runs on the same process; of two rows with one identifier, the first counts.
    pub fn update(&mut self, sessions: &[SessionSnapshot]) -> RecordWatchChange {
        let mut wanted: BTreeMap<&str, i32> = BTreeMap::new();
        for session in watchable_sessions(sessions) {
            if let Some(process_id) = session.agent_process_id {
                wanted.entry(session.id()).or_insert(process_id);
            }
        }
        self.watched
            .retain(|id, entry| wanted.get(id.as_str()).copied() == Some(entry.process_id));
        for (id, process_id) in wanted {
            self.watched.entry(id.to_owned()).or_insert(Watched {
                process_id,
                announced: None,
            });
        }
        if self.watched.is_empty() {
            self.running = false;
            return RecordWatchChange::Stop;
        }
        if self.running {
            return RecordWatchChange::Keep;
        }
        self.running = true;
        RecordWatchChange::StartAndReadNow
    }

    /// The timer was stopped from outside.
    pub const fn stop(&mut self) {
        self.running = false;
    }

    /// Whether any record is being read at all.
    pub const fn is_watching(&self) -> bool {
        self.running
    }

    /// Which records one read covers: each watched row and its process.
    pub fn watched(&self) -> Vec<(&str, i32)> {
        self.watched
            .iter()
            .map(|(id, entry)| (id.as_str(), entry.process_id))
            .collect()
    }

    /// Whether a reading of a watched row is news, remembering it if so. A reading equal to the
    /// one already announced is dropped here, so the log is not a heartbeat.
    pub fn reading(&mut self, session_id: &str, status: ClaudeSessionStatus) -> bool {
        let Some(entry) = self.watched.get_mut(session_id) else {
            return false;
        };
        if entry.announced == Some(status) {
            return false;
        }
        entry.announced = Some(status);
        true
    }
}
