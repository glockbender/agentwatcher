//! An agent process found running, and what Claude Code's own record says one is doing.
//!
//! Nothing here looks for a process or opens a record: the caller found the process, or read the
//! record's bytes, and hands them over.

use crate::foreign_json;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::wire::{AgentSource, SessionClientKind};

/// A live agent process no session has spoken for yet.
///
/// The app learns of a session only from a hook, so an agent that was already running when the
/// app started is invisible until it does something. A scan of the process table is how such
/// an agent becomes a row before that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredAgentProcess {
    pub source: AgentSource,
    pub process_id: i32,
    pub started_at: Moment,
    /// The working directory's own name — never the path that leads to it. ADR-0001.
    pub project_name: Option<String>,
    /// The session this process is known to run, where a hook once paired the two.
    pub known_session_label: Option<String>,
    pub client_kind: Option<SessionClientKind>,
}

impl DiscoveredAgentProcess {
    /// The same process, now known to run the session `session_label`.
    #[must_use]
    pub fn knowing(&self, session_label: &str) -> Self {
        Self {
            known_session_label: Some(session_label.to_owned()),
            ..self.clone()
        }
    }

    /// A name for this run of the process.
    ///
    /// The start time is part of it because a system hands process numbers out again. Keyed on
    /// the number alone, a row would survive its own process: the number comes back attached
    /// to something else, the reconcile sees it still running, and a dead session stays on the
    /// widget wearing a stranger's age.
    pub fn process_label(&self) -> String {
        Self::process_label_for(self.process_id, self.started_at)
    }

    /// The same name, for a caller holding the two numbers and no process to go with them.
    pub fn process_label_for(process_id: i32, started_at: Moment) -> String {
        let seconds = started_at.unix_nanoseconds() / 1_000_000_000;
        format!("process-{process_id}-{seconds}")
    }

    /// The session label a row built from this process carries: the session's own, when one is
    /// known, and otherwise the process's — which is all this row is.
    pub fn session_label(&self) -> String {
        self.known_session_label
            .clone()
            .unwrap_or_else(|| self.process_label())
    }

    /// How this process is identified among sessions, once it becomes a row.
    pub fn snapshot_id(&self) -> String {
        SessionSnapshot::id_for(self.source, &self.session_label())
    }

    /// The row this process is worth on its own.
    ///
    /// `Disconnected` — "no signal" — rather than any phase that claims work, and that is not
    /// a formality. A phase claiming work with an empty activity list and an age of hours is
    /// exactly the shape `silence::is_unexplained` reports as a fault, so every discovered row
    /// would arrive wearing a warning. `Disconnected` says precisely what is known: something
    /// is running here and nothing has been heard from it.
    pub fn row(&self, arrival_index: i64) -> SessionSnapshot {
        let mut row = SessionSnapshot::new(
            &self.snapshot_id(),
            self.source,
            arrival_index,
            self.started_at,
        );
        row.project_name.clone_from(&self.project_name);
        row.phase = SessionPhase::Disconnected;
        row.agent_process_id = Some(self.process_id);
        row.client_kind = Some(self.client_kind.unwrap_or(SessionClientKind::Cli));
        row.discovered_process = Some(self.clone());
        row
    }
}

/// Which session a live agent process is, as one of that session's hooks once said.
///
/// The pairing is a fact, not a match: the agent stated its own identifier in the same
/// message that carried its process number. Only Claude Code's own record of the process ties
/// the two together as well.
///
/// Worth keeping because the two halves outlive each other. A session's record leaves the
/// app's memory long before its agent stops running: the row is dismissed by hand, or swept
/// after a silence. What is left is a process, and without this pairing — or that record,
/// which not every session gets — all it can become is a row with no name, for a session
/// whose name is sitting in its transcript the whole time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RememberedAgentProcess {
    pub source: AgentSource,
    pub process_id: i32,
    /// The other half of the process's identity, kept because a system hands process numbers
    /// out again: a pairing matched on the number alone would hand one session's name to
    /// another session's row.
    pub started_at: Moment,
    /// The session's own label: its identifier put through the redaction, which is also what
    /// the name of its transcript hashes to. ADR-0001.
    pub session_label: String,
}

impl RememberedAgentProcess {
    /// The run of the process this pairing is about, named the way a scan names it.
    pub fn process_label(&self) -> String {
        DiscoveredAgentProcess::process_label_for(self.process_id, self.started_at)
    }
}

/// What one reconcile did to the rows built from processes.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredProcessChange {
    pub added: Vec<SessionSnapshot>,
    pub removed_ids: Vec<String>,
}

impl DiscoveredProcessChange {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed_ids.is_empty()
    }
}

/// The four words Claude Code writes about one of its processes, spelled as it spells them.
///
/// Only `Waiting` carries meaning here — the rest are "no dialog is up" and are kept apart
/// because they are what the record says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaudeSessionState {
    Busy,
    Idle,
    Waiting,
    Shell,
}

/// What Claude Code's own record of one of its processes says that session is doing.
///
/// It earns its place by reporting the one moment nothing else does: a person answering a
/// dialog. No hook fires for it and the transcript writes nothing between a call's record and
/// its result, so a row waiting on an approved call kept claiming "approval needed" for as
/// long as that call then ran.
///
/// Opening the record's file is the caller's: `from_session_record` reads the bytes it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaudeSessionStatus {
    pub state: ClaudeSessionState,
    /// When the state last changed. Claude Code moves it only when the word itself changes,
    /// which is what makes it usable as the moment of the answer rather than a heartbeat.
    pub updated_at: Moment,
}

impl ClaudeSessionStatus {
    /// One such record, or nothing at all.
    ///
    /// `None` for anything that cannot be read with certainty — a half-written file, a word
    /// not in the four, a missing timestamp. The file belongs to another product and nothing
    /// promises its shape, so an unreadable record has to mean "nothing was learned" rather
    /// than a guess: the only thing this value can do is *end* a wait, and ending one on a
    /// misread would hide the very signal the row exists to deliver.
    ///
    /// The record also carries what the session is waiting for. It is deliberately not read:
    /// nothing here would do anything with it.
    pub fn from_session_record(record: &[u8]) -> Option<Self> {
        let document = foreign_json::object(record)?;
        let state = match foreign_json::as_str(document.get("status"))? {
            "busy" => ClaudeSessionState::Busy,
            "idle" => ClaudeSessionState::Idle,
            "waiting" => ClaudeSessionState::Waiting,
            "shell" => ClaudeSessionState::Shell,
            _ => return None,
        };
        // Milliseconds since the epoch, as Claude Code writes every time in this file.
        let updated_at_milliseconds = foreign_json::as_number(document.get("statusUpdatedAt"))?;
        Some(Self {
            state,
            updated_at: Moment::from_unix_milliseconds(updated_at_milliseconds)?,
        })
    }
}
