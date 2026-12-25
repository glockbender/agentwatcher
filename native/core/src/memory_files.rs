//! The two files the app keeps between launches, in the form the Swift app writes them.
//!
//! `sessions-remembered.json` holds the sessions the last launch knew about and which session
//! each running agent process was; `session-resources.json` holds each session's peak memory
//! and processor time. The Swift app writes both with its standard encoder and no options, so
//! that encoder's form is the format, and this module writes and reads that form rather than
//! one of its own: two forms would be a second format nobody chose.
//!
//! What that form means, read from the Swift app's code:
//!
//! - every key is the name of a Swift property, written out below field by field, so that a
//!   field renamed here does not quietly rename a key;
//! - a moment is a number: seconds since the first of January 2001, UTC;
//! - an optional value that is not there is left out, and a list that is empty is written;
//! - a value missing where the Swift type has no optional, a word an enumeration does not know,
//!   or anything not JSON makes the whole file unreadable, and what is read is nothing — the
//!   Swift app reads both files with `try?` and starts empty;
//! - a key written twice keeps its first value, as the Swift decoder reads a request
//!   (measured on macOS 27.2 for the request, see `json`);
//! - a number that is not finite cannot be written, and nothing is: the Swift encoder refuses,
//!   and the app writes nothing rather than half a file.
//!
//! The bytes come from the caller and go back to it; where the files live and how they are
//! replaced is the caller's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::history::{self, RememberedWait};
use crate::json::{FirstValueWins, whole_number};
use crate::process::{DiscoveredAgentProcess, RememberedAgentProcess};
use crate::resource_history::SessionResourceRecord;
use crate::session::{
    ActivityKind, AwaitedDialog, MonitoringFault, SessionActivity, SessionContextTelemetry,
    SessionMode, SessionPhase, SessionSnapshot, SessionThreadKind, UserInputRequestKind,
};
pub(crate) use crate::spelling::Swift;
use crate::time::Moment;
use crate::wire::{AgentSource, BackgroundWorkKind, SessionClientKind};

/// What `sessions-remembered.json` held.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionMemory {
    /// The sessions the last launch would have restored, as it wrote them.
    pub sessions: Vec<SessionSnapshot>,
    /// Which session each running agent process belonged to, as the last launch heard it.
    pub agent_processes: Vec<RememberedAgentProcess>,
}

/// The session memory in a file's bytes: nothing, when they are not one.
pub fn read_session_memory(bytes: &[u8]) -> SessionMemory {
    let Some(document) = read::<SessionMemoryDocument>(bytes) else {
        return SessionMemory::default();
    };
    let sessions = document
        .sessions
        .into_iter()
        .map(|record| record.snapshot_by(moment_at))
        .collect();
    let agent_processes = document
        .agent_processes
        .unwrap_or_default()
        .into_iter()
        .map(ProcessPairing::pairing)
        .collect();
    match (sessions, agent_processes) {
        (Some(sessions), Some(agent_processes)) => SessionMemory {
            sessions,
            agent_processes,
        },
        _ => SessionMemory::default(),
    }
}

/// The bytes of the session memory for this session list, or `None` when it cannot be written.
///
/// Every session goes through `history::records` first, which is what the file means: not what
/// the sessions are doing, but what would be restored if the app started now. There is no way
/// to write a session past it.
pub fn session_memory_file<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    awaiting: &BTreeMap<String, RememberedWait>,
    agent_processes: &[RememberedAgentProcess],
) -> Option<Vec<u8>> {
    let document = SessionMemoryDocument {
        sessions: history::records(sessions, awaiting)
            .iter()
            .map(SessionRecord::of)
            .collect::<Option<_>>()?,
        agent_processes: Some(
            agent_processes
                .iter()
                .map(ProcessPairing::of)
                .collect::<Option<_>>()?,
        ),
    };
    serde_json::to_vec(&document).ok()
}

/// The records in `session-resources.json`, by session identifier: none, when the bytes are not
/// that file.
pub fn read_resource_history(bytes: &[u8]) -> BTreeMap<String, SessionResourceRecord> {
    read::<ResourceDocument>(bytes)
        .and_then(|document| {
            document
                .sessions
                .into_iter()
                .map(|(id, record)| Some((id, record.record()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// The bytes of `session-resources.json` for these records, or `None` when one of them holds a
/// number that is not finite.
pub fn resource_history_file(records: &BTreeMap<String, SessionResourceRecord>) -> Option<Vec<u8>> {
    let document = ResourceDocument {
        sessions: records
            .iter()
            .map(|(id, record)| Some((id.clone(), ResourceRecord::of(record)?)))
            .collect::<Option<_>>()?,
    };
    serde_json::to_vec(&document).ok()
}

fn read<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    let FirstValueWins(value) = serde_json::from_slice(bytes).ok()?;
    serde_json::from_value(value).ok()
}

// MARK: - Moments

/// The first of January 2001, UTC, in seconds since 1970: where the Swift app counts a moment
/// from in these files.
const REFERENCE_UNIX_SECONDS: i64 = 978_307_200;
const NANOSECONDS: i64 = 1_000_000_000;

/// A moment as the file writes it: seconds since 2001, as a double.
///
/// A double does not hold every nanosecond of a moment today — its step is about a tenth of a
/// microsecond — so the number written is the nearest one that is not later than the moment.
/// Read back, a moment is then never later than the one written: a row restored from the file
/// is never newer than an event that happened at the moment the row was last heard from.
pub(crate) fn file_seconds(moment: Moment) -> Option<f64> {
    let relative = i128::from(moment.unix_nanoseconds())
        - i128::from(REFERENCE_UNIX_SECONDS) * i128::from(NANOSECONDS);
    let whole = i64::try_from(relative.div_euclid(i128::from(NANOSECONDS))).ok()?;
    let part = u32::try_from(relative.rem_euclid(i128::from(NANOSECONDS))).ok()?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a moment holds at most about ten billion seconds, well below 2^53"
    )]
    let mut seconds = whole as f64 + f64::from(part) / 1e9;
    // The nearest double is at most a step past the moment; a few steps down are enough.
    for _ in 0..4 {
        if moment_at(seconds)? <= moment {
            return Some(seconds);
        }
        seconds = seconds.next_down();
    }
    None
}

/// The moment a number of seconds since 2001 names, as every value the Swift app hands in is
/// read. A moment past either end of what `Moment`
/// holds — about the years 1678 and 2262 — is taken as that end, as `Moment::from_unix_seconds`
/// takes one: a reset time a transcript puts in the year 9999, or one session's stray time, must not
/// refuse the whole command or the whole list.
pub(crate) fn clamped_moment(seconds: f64) -> Option<Moment> {
    /// The ends in whole seconds, so that the moment crosses back to Swift as a number too.
    const LAST: i64 = i64::MAX / 1_000_000_000;
    const FIRST: i64 = i64::MIN / 1_000_000_000;
    if !seconds.is_finite() {
        return None;
    }
    moment_at(seconds).or(Some(Moment::from_unix_seconds(if seconds < 0.0 {
        FIRST
    } else {
        LAST
    })))
}

/// The moment a number of seconds since 2001 names, or `None` when no moment holds it.
pub(crate) fn moment_at(seconds: f64) -> Option<Moment> {
    if !seconds.is_finite() {
        return None;
    }
    let whole = seconds.floor();
    let fraction = ((seconds - whole) * 1e9).round();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole number out of range saturates, and the checked arithmetic below refuses it"
    )]
    let (whole, fraction) = (whole as i64, fraction as i64);
    whole
        .checked_add(REFERENCE_UNIX_SECONDS)?
        .checked_mul(NANOSECONDS)?
        .checked_add(fraction)
        .map(Moment::from_unix_nanoseconds)
}

/// A number the file can hold.
fn finite(number: f64) -> Option<f64> {
    number.is_finite().then_some(number)
}

// MARK: - The session memory

#[derive(Serialize, Deserialize)]
struct SessionMemoryDocument {
    #[serde(rename = "sessions")]
    sessions: Vec<SessionRecord>,
    #[serde(
        rename = "agentProcesses",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    agent_processes: Option<Vec<ProcessPairing>>,
}

/// `SessionSnapshot` as the Swift app's encoder writes it.
#[derive(Serialize, Deserialize)]
pub(crate) struct SessionRecord {
    #[serde(rename = "id")]
    id: String,
    #[serde(rename = "source")]
    source: AgentSource,
    #[serde(rename = "arrivalIndex", deserialize_with = "whole_number::required")]
    arrival_index: i64,
    #[serde(rename = "title", default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(
        rename = "projectName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    project_name: Option<String>,
    #[serde(rename = "gitBranch", default, skip_serializing_if = "Option::is_none")]
    git_branch: Option<String>,
    #[serde(rename = "mode")]
    mode: Swift<SessionMode>,
    #[serde(rename = "phase")]
    phase: Swift<SessionPhase>,
    #[serde(
        rename = "userInputRequestKind",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    user_input_request_kind: Option<Swift<UserInputRequestKind>>,
    #[serde(
        rename = "awaitedDialogs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    awaited_dialogs: Option<Vec<Dialog>>,
    #[serde(
        rename = "pendingCodexQuestions",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pending_codex_questions: Option<BTreeMap<String, f64>>,
    #[serde(
        rename = "codexQuestionsClearedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    codex_questions_cleared_at: Option<f64>,
    #[serde(
        rename = "codexTextSubmittedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    codex_text_submitted_at: Option<f64>,
    #[serde(
        rename = "rateLimitReachedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    rate_limit_reached_at: Option<f64>,
    #[serde(rename = "activities")]
    activities: Vec<Activity>,
    #[serde(rename = "lastObservedAt")]
    last_observed_at: f64,
    #[serde(
        rename = "agentProcessID",
        default,
        deserialize_with = "whole_number::optional",
        skip_serializing_if = "Option::is_none"
    )]
    agent_process_id: Option<i32>,
    #[serde(
        rename = "sharedHostProcessID",
        default,
        deserialize_with = "whole_number::optional",
        skip_serializing_if = "Option::is_none"
    )]
    shared_host_process_id: Option<i32>,
    #[serde(
        rename = "clientKind",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    client_kind: Option<SessionClientKind>,
    #[serde(
        rename = "contextTelemetry",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    context_telemetry: Option<Telemetry>,
    #[serde(rename = "modelName", default, skip_serializing_if = "Option::is_none")]
    model_name: Option<String>,
    #[serde(
        rename = "reasoningEffort",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    reasoning_effort: Option<String>,
    #[serde(
        rename = "threadKind",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    thread_kind: Option<Swift<SessionThreadKind>>,
    #[serde(
        rename = "threadNickname",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    thread_nickname: Option<String>,
    #[serde(
        rename = "monitoringFault",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    monitoring_fault: Option<Swift<MonitoringFault>>,
    #[serde(
        rename = "workedOnce",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    worked_once: Option<bool>,
    #[serde(
        rename = "discoveredProcess",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    discovered_process: Option<DiscoveredProcess>,
    #[serde(
        rename = "continuedBy",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    continued_by: Option<Vec<String>>,
    #[serde(
        rename = "releasedCopies",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    released_copies: Option<Vec<String>>,
    #[serde(
        rename = "backgroundWork",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    background_work: Option<Vec<BackgroundWorkKind>>,
    #[serde(
        rename = "viewerProcessID",
        default,
        deserialize_with = "whole_number::optional",
        skip_serializing_if = "Option::is_none"
    )]
    viewer_process_id: Option<i32>,
}

impl SessionRecord {
    pub(crate) fn of(snapshot: &SessionSnapshot) -> Option<Self> {
        let seconds = |moment: Option<Moment>| {
            moment
                .map(file_seconds)
                .map_or(Some(None), |value| value.map(Some))
        };
        Some(Self {
            id: snapshot.id().to_owned(),
            source: snapshot.source(),
            arrival_index: snapshot.arrival_index,
            title: snapshot.title.clone(),
            project_name: snapshot.project_name.clone(),
            git_branch: snapshot.git_branch.clone(),
            mode: Swift(snapshot.mode),
            phase: Swift(snapshot.phase),
            user_input_request_kind: snapshot.user_input_request_kind.map(Swift),
            awaited_dialogs: snapshot
                .awaited_dialogs
                .as_ref()
                .map(|dialogs| dialogs.iter().map(Dialog::of).collect()),
            pending_codex_questions: snapshot
                .pending_codex_questions
                .as_ref()
                .map(|questions| {
                    questions
                        .iter()
                        .map(|(question, asked_at)| {
                            Some((question.clone(), file_seconds(*asked_at)?))
                        })
                        .collect::<Option<_>>()
                })
                .map_or(Some(None), |value| value.map(Some))?,
            codex_questions_cleared_at: seconds(snapshot.codex_questions_cleared_at)?,
            codex_text_submitted_at: seconds(snapshot.codex_text_submitted_at)?,
            rate_limit_reached_at: seconds(snapshot.rate_limit_reached_at)?,
            activities: snapshot
                .activities
                .iter()
                .map(Activity::of)
                .collect::<Option<_>>()?,
            last_observed_at: file_seconds(snapshot.last_observed_at)?,
            agent_process_id: snapshot.agent_process_id,
            shared_host_process_id: snapshot.shared_host_process_id,
            client_kind: snapshot.client_kind,
            context_telemetry: snapshot
                .context_telemetry
                .map(Telemetry::of)
                .map_or(Some(None), |value| value.map(Some))?,
            model_name: snapshot.model_name.clone(),
            reasoning_effort: snapshot.reasoning_effort.clone(),
            thread_kind: snapshot.thread_kind.map(Swift),
            thread_nickname: snapshot.thread_nickname.clone(),
            monitoring_fault: snapshot.monitoring_fault.map(Swift),
            worked_once: snapshot.worked_once,
            discovered_process: snapshot
                .discovered_process
                .as_ref()
                .map(DiscoveredProcess::of)
                .map_or(Some(None), |value| value.map(Some))?,
            continued_by: snapshot.continued_by.clone(),
            released_copies: snapshot.released_copies.clone(),
            background_work: snapshot.background_work.clone(),
            viewer_process_id: snapshot.viewer_process_id,
        })
    }

    /// The snapshot a record the app hands in describes, or `None` when the value is not a record
    /// this core reads. What a call does with a `None` — refuse, write null for the row, or pass
    /// the row over — is each call's own, and its bridge says which.
    pub(crate) fn snapshot_of(record: &serde_json::Value) -> Option<SessionSnapshot> {
        Self::deserialize(record).ok()?.snapshot()
    }

    /// The snapshot this record describes, every moment in it read as the bridge reads one
    /// (`clamped_moment`): one session's stray time does not refuse the whole call.
    pub(crate) fn snapshot(self) -> Option<SessionSnapshot> {
        self.snapshot_by(clamped_moment)
    }

    /// The snapshot, each moment read by `moment_of`. The file reader passes `moment_at`: the
    /// Swift decoder refuses a row whose time is out of range (`Fixtures/`).
    fn snapshot_by(self, moment_of: fn(f64) -> Option<Moment>) -> Option<SessionSnapshot> {
        let moment =
            |seconds: Option<f64>| seconds.map(moment_of).map_or(Some(None), |at| at.map(Some));
        let mut snapshot = SessionSnapshot::new(
            &self.id,
            self.source,
            self.arrival_index,
            moment_of(self.last_observed_at)?,
        );
        snapshot.title = self.title;
        snapshot.project_name = self.project_name;
        snapshot.git_branch = self.git_branch;
        snapshot.mode = self.mode.0;
        snapshot.phase = self.phase.0;
        snapshot.user_input_request_kind = self.user_input_request_kind.map(|value| value.0);
        snapshot.awaited_dialogs = self
            .awaited_dialogs
            .map(|dialogs| dialogs.into_iter().map(Dialog::dialog).collect());
        snapshot.pending_codex_questions = self
            .pending_codex_questions
            .map(|questions| {
                questions
                    .into_iter()
                    .map(|(question, asked_at)| Some((question, moment_of(asked_at)?)))
                    .collect::<Option<_>>()
            })
            .map_or(Some(None), |questions| questions.map(Some))?;
        snapshot.codex_questions_cleared_at = moment(self.codex_questions_cleared_at)?;
        snapshot.codex_text_submitted_at = moment(self.codex_text_submitted_at)?;
        snapshot.rate_limit_reached_at = moment(self.rate_limit_reached_at)?;
        snapshot.activities = self
            .activities
            .into_iter()
            .map(|activity| activity.activity(moment_of))
            .collect::<Option<_>>()?;
        snapshot.agent_process_id = self.agent_process_id;
        snapshot.shared_host_process_id = self.shared_host_process_id;
        snapshot.client_kind = self.client_kind;
        snapshot.context_telemetry = self.context_telemetry.map(Telemetry::telemetry);
        snapshot.model_name = self.model_name;
        snapshot.reasoning_effort = self.reasoning_effort;
        snapshot.thread_kind = self.thread_kind.map(|value| value.0);
        snapshot.thread_nickname = self.thread_nickname;
        snapshot.monitoring_fault = self.monitoring_fault.map(|value| value.0);
        snapshot.worked_once = self.worked_once;
        snapshot.discovered_process = self
            .discovered_process
            .map(|process| process.process_by(moment_of))
            .map_or(Some(None), |process| process.map(Some))?;
        snapshot.continued_by = self.continued_by;
        snapshot.released_copies = self.released_copies;
        snapshot.background_work = self.background_work;
        snapshot.viewer_process_id = self.viewer_process_id;
        Some(snapshot)
    }
}

/// `AwaitedDialog`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Dialog {
    #[serde(rename = "agentID", default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
    #[serde(
        rename = "activityID",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    activity_id: Option<String>,
    #[serde(rename = "kind", default, skip_serializing_if = "Option::is_none")]
    kind: Option<Swift<UserInputRequestKind>>,
}

impl Dialog {
    pub(crate) fn of(dialog: &AwaitedDialog) -> Self {
        Self {
            agent_id: dialog.agent_id.clone(),
            activity_id: dialog.activity_id.clone(),
            kind: dialog.kind.map(Swift),
        }
    }

    pub(crate) fn dialog(self) -> AwaitedDialog {
        AwaitedDialog {
            agent_id: self.agent_id,
            activity_id: self.activity_id,
            kind: self.kind.map(|kind| kind.0),
        }
    }
}

/// `SessionActivity`.
#[derive(Serialize, Deserialize)]
struct Activity {
    #[serde(rename = "id")]
    id: String,
    #[serde(rename = "kind")]
    kind: Swift<ActivityKind>,
    #[serde(rename = "startedAt")]
    started_at: f64,
    #[serde(rename = "parentID", default, skip_serializing_if = "Option::is_none")]
    parent_id: Option<String>,
    #[serde(rename = "outlivesTurn")]
    outlives_turn: bool,
    #[serde(rename = "outlivesItsCall")]
    outlives_its_call: bool,
}

impl Activity {
    fn of(activity: &SessionActivity) -> Option<Self> {
        Some(Self {
            id: activity.id.clone(),
            kind: Swift(activity.kind),
            started_at: file_seconds(activity.started_at)?,
            parent_id: activity.parent_id.clone(),
            outlives_turn: activity.outlives_turn,
            outlives_its_call: activity.outlives_its_call,
        })
    }

    fn activity(self, moment_of: fn(f64) -> Option<Moment>) -> Option<SessionActivity> {
        Some(SessionActivity {
            id: self.id,
            kind: self.kind.0,
            started_at: moment_of(self.started_at)?,
            parent_id: self.parent_id,
            outlives_turn: self.outlives_turn,
            outlives_its_call: self.outlives_its_call,
        })
    }
}

/// `SessionContextTelemetry`.
#[derive(Serialize, Deserialize)]
struct Telemetry {
    #[serde(
        rename = "totalInputTokens",
        deserialize_with = "whole_number::required"
    )]
    total_input_tokens: i64,
    #[serde(
        rename = "usedPercentage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    used_percentage: Option<f64>,
}

impl Telemetry {
    fn of(telemetry: SessionContextTelemetry) -> Option<Self> {
        Some(Self {
            total_input_tokens: telemetry.total_input_tokens,
            used_percentage: telemetry
                .used_percentage
                .map(finite)
                .map_or(Some(None), |value| value.map(Some))?,
        })
    }

    fn telemetry(self) -> SessionContextTelemetry {
        SessionContextTelemetry {
            total_input_tokens: self.total_input_tokens,
            used_percentage: self.used_percentage,
        }
    }
}

/// `DiscoveredAgentProcess`.
#[derive(Serialize, Deserialize)]
pub(crate) struct DiscoveredProcess {
    #[serde(rename = "source")]
    source: AgentSource,
    #[serde(rename = "processID", deserialize_with = "whole_number::required")]
    process_id: i32,
    #[serde(rename = "startedAt")]
    started_at: f64,
    #[serde(
        rename = "projectName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    project_name: Option<String>,
    #[serde(
        rename = "knownSessionLabel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    known_session_label: Option<String>,
    #[serde(
        rename = "clientKind",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    client_kind: Option<SessionClientKind>,
}

impl DiscoveredProcess {
    pub(crate) fn of(process: &DiscoveredAgentProcess) -> Option<Self> {
        Some(Self {
            source: process.source,
            process_id: process.process_id,
            started_at: file_seconds(process.started_at)?,
            project_name: process.project_name.clone(),
            known_session_label: process.known_session_label.clone(),
            client_kind: process.client_kind,
        })
    }

    pub(crate) fn process(self) -> Option<DiscoveredAgentProcess> {
        self.process_by(clamped_moment)
    }

    fn process_by(self, moment_of: fn(f64) -> Option<Moment>) -> Option<DiscoveredAgentProcess> {
        Some(DiscoveredAgentProcess {
            source: self.source,
            process_id: self.process_id,
            started_at: moment_of(self.started_at)?,
            project_name: self.project_name,
            known_session_label: self.known_session_label,
            client_kind: self.client_kind,
        })
    }
}

/// `RememberedAgentProcess`.
#[derive(Serialize, Deserialize)]
pub(crate) struct ProcessPairing {
    #[serde(rename = "source")]
    source: AgentSource,
    #[serde(rename = "processID", deserialize_with = "whole_number::required")]
    process_id: i32,
    #[serde(rename = "startedAt")]
    started_at: f64,
    #[serde(rename = "sessionLabel")]
    session_label: String,
}

impl ProcessPairing {
    pub(crate) fn of(pairing: &RememberedAgentProcess) -> Option<Self> {
        Some(Self {
            source: pairing.source,
            process_id: pairing.process_id,
            started_at: file_seconds(pairing.started_at)?,
            session_label: pairing.session_label.clone(),
        })
    }

    pub(crate) fn pairing(self) -> Option<RememberedAgentProcess> {
        Some(RememberedAgentProcess {
            source: self.source,
            process_id: self.process_id,
            started_at: moment_at(self.started_at)?,
            session_label: self.session_label,
        })
    }
}

// MARK: - The resource history

#[derive(Serialize, Deserialize)]
struct ResourceDocument {
    #[serde(rename = "sessions")]
    sessions: BTreeMap<String, ResourceRecord>,
}

/// `SessionResourceRecord`.
#[derive(Serialize, Deserialize)]
pub(crate) struct ResourceRecord {
    #[serde(rename = "peakFootprint", deserialize_with = "whole_number::required")]
    peak_footprint: u64,
    #[serde(rename = "cpuTime")]
    cpu_time: f64,
    #[serde(rename = "lastSeenAt")]
    last_seen_at: f64,
}

impl ResourceRecord {
    pub(crate) fn of(record: &SessionResourceRecord) -> Option<Self> {
        Some(Self {
            peak_footprint: record.peak_footprint,
            cpu_time: finite(record.cpu_time)?,
            last_seen_at: file_seconds(record.last_seen_at)?,
        })
    }

    pub(crate) fn record(self) -> Option<SessionResourceRecord> {
        Some(SessionResourceRecord {
            peak_footprint: self.peak_footprint,
            cpu_time: self.cpu_time,
            last_seen_at: moment_at(self.last_seen_at)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The remembered sessions and the settings file spell a kind of work the same way, and a
    /// word no kind has refuses the file.
    #[test]
    fn a_kind_of_work_is_spelled_here_as_everywhere_else() {
        for kind in ActivityKind::ALL {
            let written = serde_json::to_string(&Swift(kind)).expect("a spelling");
            assert_eq!(written, format!("\"{}\"", kind.name()));
            let read: Swift<ActivityKind> = serde_json::from_str(&written).expect("a kind");
            assert_eq!(read.0, kind);
        }
        assert!(serde_json::from_str::<Swift<ActivityKind>>("\"Shell\"").is_err());
    }
}
