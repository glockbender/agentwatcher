//! An agent process found running, what Claude Code's own record says one is doing, and which of
//! a hook's ancestors is its agent's (`agent_rules`).
//!
//! Nothing here looks for a process or opens a record: the caller found the process, or read the
//! record's bytes, and hands them over.

use crate::calendar;
use crate::foreign_json;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::wire::{AgentSource, SessionClientKind};

mod agent_rules;
pub(crate) use agent_rules::CODEX_APPLICATIONS;
mod command_line;

pub use command_line::command_line_arguments;

pub use agent_rules::{
    AgentProcessRules, ArgumentsOf, ClaudeProcessRules, CodexProcessRules, LiveProcesses,
    LiveRecordOf, MAXIMUM_ANCESTOR_DEPTH, PathSpelling, ProcessSnapshot, SharedHostKind,
    ancestor_snapshots, process_rules,
};

/// The name of the folder at `path`, and never the path that leads to it (ADR-0001). The root of
/// a disk has none.
pub fn folder_name(path: &str, spelling: PathSpelling) -> Option<String> {
    let name = spelling.last_component(path);
    let is_drive = spelling.backslash_separates && name.ends_with(':');
    (!name.is_empty() && name != "/" && !is_drive).then(|| name.to_owned())
}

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

/// Which process one of Claude Code's own records is about, and what kind of session it runs:
/// `~/.claude/sessions/<pid>.json`, written for a process while it runs and kept by Claude Code
/// on macOS and on Windows alike (`docs/agent-processes-windows.md`).
///
/// Two readers need exactly this: the rule that knows an agent's process by its record rather
/// than by its path, and the link into Claude.app. A number handed out again has to be told from
/// the original the same way for both, which is why the comparison of starts lives here too.
///
/// Opening the record's file and asking the system when a process started are the caller's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeSessionRecord {
    pub process_id: i32,
    /// When the process started, as the record says, or `None` when it does not.
    pub started_at: Option<Moment>,
    /// The session the process runs, raw. Read only on this side of the socket, to be compared
    /// with a row's label — it names a transcript (ADR-0001).
    pub session_id: Option<String>,
    /// Whether Claude.app started this process for one of its sessions: `entrypoint` is
    /// `claude-desktop`.
    pub is_desktop_session: bool,
    /// Whether a program runs this session with no conversation window: `entrypoint` is
    /// `sdk-cli` (`claude -p`), `sdk-ts` or `sdk-py` (the Agent SDK). A child inherits its
    /// parent's entrypoint, so `-p` among a process's arguments is asked first; this is what is
    /// left for a run without it.
    pub is_headless_run: bool,
    /// The session's identifier inside Claude.app — `hostSessionId`, `local_…` — read only for
    /// a session Claude.app started: the field means "the host's name for me", and another host
    /// would name it in a scheme of its own.
    pub desktop_session_id: Option<String>,
    /// The folder the session works in, `cwd`, raw: Windows takes it from here, since it gives
    /// another process's folder only from that process's memory (ADR-0040). Swift asks the
    /// system instead.
    pub working_directory: Option<String>,
}

impl ClaudeSessionRecord {
    /// How far the record's start may be from the system's and still be the same process.
    pub const START_TOLERANCE: std::time::Duration = std::time::Duration::from_secs(60);

    /// The record these bytes spell, or `None` for anything that names no process.
    pub fn from_bytes(record: &[u8]) -> Option<Self> {
        let document = foreign_json::object(record)?;
        let process_id = record_process_id(document.get("pid"))?;
        let entrypoint = foreign_json::as_str(document.get("entrypoint"));
        let is_desktop_session = entrypoint == Some("claude-desktop");
        Some(Self {
            process_id,
            started_at: record_start(
                document.get("procStart"),
                foreign_json::as_number(document.get("startedAt")),
            ),
            session_id: foreign_json::as_str(document.get("sessionId")).map(str::to_owned),
            is_desktop_session,
            is_headless_run: entrypoint
                .is_some_and(|entrypoint| ["sdk-cli", "sdk-ts", "sdk-py"].contains(&entrypoint)),
            desktop_session_id: is_desktop_session
                .then(|| foreign_json::as_str(document.get("hostSessionId")).map(str::to_owned))
                .flatten(),
            working_directory: foreign_json::as_str(document.get("cwd")).map(str::to_owned),
        })
    }

    /// The folder a chat in Claude.app works in, as its record names it: only a folder the
    /// caller calls absolute and with no NUL in it, as a Codex chat's folder is read
    /// (`working_copies::codex_working_directory`). A relative or broken one would let a cleanup
    /// decide about a folder nobody named.
    pub fn desktop_folder(&self, is_absolute: impl Fn(&str) -> bool) -> Option<&str> {
        self.working_directory
            .as_deref()
            .filter(|path| self.is_desktop_session && is_absolute(path) && !path.contains('\0'))
    }

    /// The name of the folder the session works in, and never the path that leads to it
    /// (ADR-0001). The root of a disk has none.
    pub fn project_name(&self, spelling: PathSpelling) -> Option<String> {
        folder_name(self.working_directory.as_deref()?, spelling)
    }

    /// The session the process runs, as the label a row and a hook know it by: the identifier
    /// redacted the way it crosses the socket, never the identifier itself (ADR-0001).
    pub fn session_label(&self) -> Option<String> {
        self.session_id
            .as_deref()
            .map(crate::capture::label_for_raw_identifier)
    }

    /// The folder, under the one Claude Code was started with, that holds its records.
    pub const FOLDER: &str = "sessions";

    /// The name of the record of process `process_id` in `FOLDER`.
    pub fn file_name(process_id: i32) -> String {
        format!("{process_id}.json")
    }

    /// The process whose record a file in `FOLDER` is, by its name. Beside every record Claude Code
    /// keeps a `<pid>.<hash>.key` file, which is nobody's.
    pub fn process_of_file(name: &str) -> Option<i32> {
        let process_id = name.strip_suffix(".json")?.parse().ok()?;
        (Self::file_name(process_id) == name).then_some(process_id)
    }

    /// Which of the records found for process `process_id` in several of Claude's folders counts,
    /// by its place; `None` when none was found. A process that died without removing its record
    /// leaves it, and its number is handed out again: the live process's own record is taken, or
    /// the first when none is its own. One record alone is not asked about its process, so one
    /// that names no start still counts.
    pub fn choose<R: AsRef<[u8]>>(
        records: &[R],
        process_id: i32,
        system_start: impl FnOnce() -> Option<Moment>,
    ) -> Option<usize> {
        if records.len() < 2 {
            return records.len().checked_sub(1);
        }
        let started = system_start();
        records
            .iter()
            .position(|record| Self::live(record.as_ref(), process_id, started).is_some())
            .or(Some(0))
    }

    /// The record these bytes spell when it is the one of the live process `process_id`, as
    /// `ClaudeSessionRegistry` reads it: naming that process, with a start the system's
    /// (`system_start`) agrees with. A record left by a process that went, under a number the
    /// system has since handed on, is `None`.
    pub fn live(record: &[u8], process_id: i32, system_start: Option<Moment>) -> Option<Self> {
        let record = Self::from_bytes(record)?;
        (record.process_id == process_id && Self::starts_match(record.started_at?, system_start?))
            .then_some(record)
    }

    /// Whether a record's start and the system's are one process's, rather than a number the
    /// system handed to somebody else after the recorded process went.
    pub fn starts_match(recorded: Moment, system: Moment) -> bool {
        let apart = recorded
            .unix_nanoseconds()
            .abs_diff(system.unix_nanoseconds());
        u128::from(apart) < Self::START_TOLERANCE.as_nanos()
    }
}

/// The number as Claude Code writes it, a number, and in the quoted spelling older records used.
fn record_process_id(value: Option<&serde_json::Value>) -> Option<i32> {
    if let Some(text) = foreign_json::as_str(value) {
        return text.parse().ok();
    }
    let number = foreign_json::as_number(value)?;
    (number.fract() == 0.0 && number >= f64::from(i32::MIN) && number <= f64::from(i32::MAX)).then(
        || {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a whole number already checked to lie within the range of i32"
            )]
            let whole = number as i32;
            whole
        },
    )
}

/// The record's start of the process: the system's own reading first (`procStart`), and Claude
/// Code's clock (`startedAt`, milliseconds since 1970) for a record without one.
///
/// `procStart` is spelled one way on each system. On macOS it is the text of `ps -o lstart` in
/// UTC — `Sat Sep 12 09:53:31 2026`, a single-digit day padded with a space. On Windows it is a
/// number in quotes: the process's creation time in hundreds of nanoseconds since 1601, which
/// matches the system's answer to the microsecond, while `startedAt` lags it by up to 68 seconds
/// (measured on Claude Code 2.1.335, Windows 10.0.22621).
fn record_start(proc_start: Option<&serde_json::Value>, started_at: Option<f64>) -> Option<Moment> {
    foreign_json::as_str(proc_start)
        .and_then(|text| windows_file_time(text).or_else(|| ctime(text)))
        .or_else(|| started_at.and_then(Moment::from_unix_milliseconds))
}

fn windows_file_time(text: &str) -> Option<Moment> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Moment::from_windows_file_time(text.parse().ok()?)
}

/// `Sat Sep 12 09:53:31 2026` in UTC, the spelling of `ps -o lstart`, with any run of spaces
/// read as one. The weekday has to be one of the seven names; whether it is the date's own is
/// not asked.
fn ctime(text: &str) -> Option<Moment> {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut words = text.split(' ').filter(|word| !word.is_empty());
    let (weekday, month, day, clock, year) = (
        words.next()?,
        words.next()?,
        words.next()?,
        words.next()?,
        words.next()?,
    );
    if words.next().is_some() || !WEEKDAYS.contains(&weekday) {
        return None;
    }
    let month = i64::try_from(MONTHS.iter().position(|name| *name == month)?).ok()? + 1;
    let day: i64 = number_of_digits(day, 1..=2)?;
    let year: i64 = number_of_digits(year, 4..=4)?;
    let mut parts = clock.split(':');
    let (hour, minute, second) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (hour, minute, second): (i64, i64, i64) = (
        number_of_digits(hour, 2..=2)?,
        number_of_digits(minute, 2..=2)?,
        number_of_digits(second, 2..=2)?,
    );
    if day < 1
        || day > calendar::days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let seconds =
        calendar::days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(Moment::from_unix_seconds(seconds))
}

fn number_of_digits(text: &str, length: std::ops::RangeInclusive<usize>) -> Option<i64> {
    (length.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}
