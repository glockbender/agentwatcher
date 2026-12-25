//! The session engine driven by JSON commands, for an app that holds it across a language
//! boundary — the Swift app on the Mac (ADR-0032).
//!
//! A command names one of the engine's methods under `op`, with that method's arguments beside
//! it under the labels Swift gives them. The answer carries the method's result under `result`,
//! and every row the command changed under `changed` and `removed`, so the app can keep its own
//! copy of the rows and read them without a call. Values cross in the form Swift's synthesized
//! `Codable` gives the Swift types: a moment is seconds since 2001, a snapshot is what
//! `sessions-remembered.json` holds (`memory_files`), and an enum with values is an object
//! keyed by its case.
//!
//! A command runs on a copy of the engine, which replaces the engine only once the answer is
//! written. A command that cannot be read, or that panics, leaves the engine as it was.
//!
//! A bridge also holds the order a list of sessions is shown in (`ordering`), because that
//! order remembers when each session joined its group; the app keeps a bridge of its own for
//! each list it orders. The sessions to order come with the command, so a list the engine does not hold — the settings' demonstration — is ordered the
//! same way. The rules that remember nothing go through `query` instead, with no object at all.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_install_bridge;
use crate::background_session_bridge;
use crate::card_bridge;
use crate::catalog_bridge;
use crate::claude_usage::read_config_file;
use crate::claude_usage_bridge;
use crate::click_bridge;
use crate::codex_recovery_bridge;
use crate::codex_trust_bridge;
use crate::engine::{DepartureReason, IngestNote, RowChange, SessionStateEngine, Withholding};
use crate::event::{EventEnvelope, EventKind};
use crate::event_log_bridge;
use crate::git_command_bridge;
use crate::git_hook_bridge;
use crate::git_rules_bridge;
use crate::heard_bridge;
use crate::history::{DialogEvidence, RememberedWait, RememberedWaitEvidence};
use crate::json::JsonValue;
use crate::memory_bridge;
use crate::memory_files::{Dialog, DiscoveredProcess, SessionRecord, Swift, file_seconds};
use crate::menu_bridge;
use crate::monitor_bridge;
use crate::ordering::{SessionBlock, SessionOrder, SessionOrdering};
use crate::page_words_bridge;
use crate::process::{ClaudeSessionState, ClaudeSessionStatus, DiscoveredProcessChange};
use crate::process_search_bridge;
use crate::record_watch_bridge;
use crate::resource_bridge;
use crate::resource_history::KeptResources;
use crate::resource_history_bridge;
use crate::resource_monitor::{DEFAULT_INTERVAL, ResourceMonitor};
use crate::resource_sampler_bridge;
use crate::row_bridge;
use crate::session::{
    ActivityKind, MonitoringFault, SessionMode, SessionSnapshot, SessionThreadKind,
    UserInputRequestKind,
};
use crate::session_bridge;
use crate::session_facts_bridge;
use crate::session_files_bridge;
use crate::session_reach::AgentProcessPairs;
use crate::settings_bridge;
use crate::settings_window_bridge;
use crate::setup_guide_bridge;
use crate::supervisor_bridge;
use crate::supervisor_log_bridge;
use crate::theme_bridge;
use crate::theme_editor_bridge;
use crate::theme_store_bridge;
use crate::tooling_bridge;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::transcript_locator_bridge;
use crate::transcript_reader::{self, TranscriptReadError};
use crate::transcript_watch;
use crate::transcript_watch_bridge;
use crate::transcript_watcher::TranscriptWatcher;
use crate::transcript_watcher_bridge;
use crate::update_bridge;
use crate::usage::{AgentUsageLimits, UsageWindow};
use crate::waiting_bridge;
use crate::widget_card::widget_usage_places;
use crate::window_bridge;
use crate::wire::{AgentSource, BackgroundWorkKind, SessionClientKind, SessionDescription};
use crate::working_copies_bridge;

/// An engine, the order of the lists it is shown in, the resource monitor's schedule, the
/// transcript watcher's bookkeeping, and the commands that drive them.
#[derive(Debug, Clone)]
pub struct EngineBridge {
    engine: SessionStateEngine,
    ordering: SessionOrdering,
    monitor: ResourceMonitor,
    /// What sessions used while they were watched.
    resources: KeptResources,
    transcripts: TranscriptWatcher<String>,
    /// Which session each live agent process runs.
    pairs: AgentProcessPairs,
}

impl Default for EngineBridge {
    fn default() -> Self {
        Self {
            engine: SessionStateEngine::default(),
            ordering: SessionOrdering::default(),
            monitor: ResourceMonitor::new(false, DEFAULT_INTERVAL),
            resources: KeptResources::default(),
            transcripts: TranscriptWatcher::new(None),
            pairs: AgentProcessPairs::default(),
        }
    }
}

impl EngineBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// The answer to one command, or `None` when the command cannot be read or its answer
    /// cannot be written; the engine changes only when there is an answer.
    pub fn call(&mut self, command: &[u8]) -> Option<Vec<u8>> {
        let command: Command = serde_json::from_slice(command).ok()?;
        let mut next = self.clone();
        let result = command.run(&mut next)?;
        let mut answer = rows_changed(&self.engine, &next.engine)?;
        answer.insert("result".to_owned(), result);
        if let Some(limits) = usage_limits_changed(&self.engine, &next.engine).ok()? {
            answer.insert("usageLimits".to_owned(), limits);
        }
        if self.pairs != next.pairs {
            answer.insert(
                "agentProcesses".to_owned(),
                session_bridge::pairings(&next.pairs)?,
            );
        }
        let bytes = serde_json::to_vec(&Value::Object(answer)).ok()?;
        *self = next;
        Some(bytes)
    }

    pub fn engine(&self) -> &SessionStateEngine {
        &self.engine
    }
}

/// The rows the command left different, by identifier, and the ones it took away.
fn rows_changed(
    before: &SessionStateEngine,
    after: &SessionStateEngine,
) -> Option<serde_json::Map<String, Value>> {
    let changed = after
        .snapshots()
        .values()
        .filter(|row| before.snapshot(row.id()) != Some(row))
        .map(snapshot_value)
        .collect::<Option<Vec<_>>>()?;
    let removed: Vec<&String> = before
        .snapshots()
        .keys()
        .filter(|id| after.snapshot(id).is_none())
        .collect();
    let mut answer = serde_json::Map::new();
    answer.insert("changed".to_owned(), Value::Array(changed));
    answer.insert("removed".to_owned(), json!(removed));
    Some(answer)
}

/// Every agent's limits, when the command changed any of them.
fn usage_limits_changed(
    before: &SessionStateEngine,
    after: &SessionStateEngine,
) -> Result<Option<Value>, Unconverted> {
    if AgentSource::ALL
        .iter()
        .all(|source| before.usage_limits(*source) == after.usage_limits(*source))
    {
        return Ok(None);
    }
    let limits = AgentSource::ALL
        .iter()
        .filter_map(|source| after.usage_limits(*source))
        .map(Limits::of)
        .collect::<Option<Vec<_>>>()
        .ok_or(Unconverted)?;
    serde_json::to_value(limits)
        .map(Some)
        .map_err(|_| Unconverted)
}

// MARK: - Commands

#[derive(Deserialize)]
#[serde(tag = "op")]
enum Command {
    #[serde(rename = "receive")]
    Receive { event: Event },
    #[serde(rename = "mergeUsageLimits")]
    MergeUsageLimits { limits: Limits },
    #[serde(rename = "markTerminalClosed")]
    MarkTerminalClosed { id: String },
    #[serde(rename = "setViewer")]
    SetViewer {
        id: String,
        #[serde(rename = "processID", default)]
        process_id: Option<i32>,
    },
    #[serde(rename = "applyStatus")]
    ApplyStatus { id: String, status: Status },
    #[serde(rename = "applyFact")]
    ApplyFact { id: String, fact: Fact },
    #[serde(rename = "resetCodexQuestionBeacon")]
    ResetCodexQuestionBeacon { id: String, at: f64 },
    #[serde(rename = "applySignals")]
    ApplySignals { id: String, signals: Signals },
    #[serde(rename = "applyDescription")]
    ApplyDescription {
        id: String,
        description: SessionDescription,
    },
    #[serde(rename = "markObserved")]
    MarkObserved { id: String, at: f64 },
    #[serde(rename = "setMonitoringFault")]
    SetMonitoringFault {
        id: String,
        #[serde(default)]
        fault: Option<Swift<MonitoringFault>>,
    },
    #[serde(rename = "markSessionClosed")]
    MarkSessionClosed { id: String, at: f64 },
    #[serde(rename = "restore")]
    Restore { sessions: Vec<SessionRecord> },
    #[serde(rename = "removeSession")]
    RemoveSession { id: String },
    #[serde(rename = "dismissSession")]
    DismissSession { id: String },
    #[serde(rename = "wasDismissed")]
    WasDismissed { id: String },
    #[serde(rename = "removeWhenClosed")]
    RemoveWhenClosed { id: String },
    #[serde(rename = "takeRowsEndedAsAsked")]
    TakeRowsEndedAsAsked,
    #[serde(rename = "rememberedWaitsAwaitingEvidence")]
    RememberedWaitsAwaitingEvidence,
    #[serde(rename = "confirmRememberedWait")]
    ConfirmRememberedWait {
        id: String,
        #[serde(default)]
        evidence: Option<Evidence>,
    },
    #[serde(rename = "reconcileDiscoveredProcesses")]
    ReconcileDiscoveredProcesses { processes: Vec<DiscoveredProcess> },
    #[serde(rename = "markDesktopSessionsClosed")]
    MarkDesktopSessionsClosed { source: AgentSource, at: f64 },
    #[serde(rename = "markUnwatchedSessionsDisconnected")]
    MarkUnwatchedSessionsDisconnected {
        now: f64,
        after: f64,
        #[serde(rename = "watchedSessionIDs")]
        watched_session_ids: BTreeSet<String>,
    },
    #[serde(rename = "removeExpiredClosedSessions")]
    RemoveExpiredClosedSessions { now: f64, retention: f64 },
    /// Nothing changes: every row and every agent's limits come back as the result, for an app
    /// that lost its copy.
    #[serde(rename = "snapshots")]
    Snapshots,
    /// The sessions given, in the order `mode` puts them; the result is each one's place in
    /// the list given. Only the ordering's memory changes.
    #[serde(rename = "order")]
    Order(Order),
    /// What sessions used while they were watched, kept between launches
    /// (`resource_history_bridge`); only that memory changes.
    #[serde(rename = "resourceHistory")]
    ResourceHistory(resource_history_bridge::Call),
    /// One method of the resource monitor's schedule (`monitor_bridge`); only the schedule
    /// changes.
    #[serde(rename = "monitor")]
    Monitor(monitor_bridge::Call),
    /// One method of the transcript watcher (`transcript_watcher_bridge`); only the watcher
    /// changes.
    #[serde(rename = "transcripts")]
    Transcripts(transcript_watcher_bridge::Call),
    /// What the app asks about its rows beyond the engine's methods (`session_bridge`).
    #[serde(rename = "session")]
    Session(session_bridge::Call),
}

/// The arguments of `order`.
#[derive(Deserialize)]
struct Order {
    sessions: Vec<SessionRecord>,
    mode: String,
    blocks: Vec<String>,
    now: f64,
}

impl Order {
    /// Each session's place in the list given, in the order `mode` puts them.
    fn run(self, ordering: &mut SessionOrdering) -> Option<Value> {
        let sessions = snapshots(self.sessions)?;
        let blocks = self
            .blocks
            .iter()
            .map(|name| SessionBlock::named(name))
            .collect::<Option<Vec<_>>>()?;
        let ordered = ordering.order(
            &sessions,
            SessionOrder::named(&self.mode)?,
            &blocks,
            moment(self.now)?,
        );
        Some(json!(places(&sessions, &ordered)?))
    }
}

impl Command {
    /// The method's result as Swift reads it, or `None` when an argument is not a value the
    /// engine can take.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm to a command, each a line or two"
    )]
    fn run(self, state: &mut EngineBridge) -> Option<Value> {
        let EngineBridge {
            engine,
            ordering,
            monitor,
            resources,
            transcripts,
            pairs,
        } = state;
        let row =
            |row: Option<SessionSnapshot>| row.as_ref().map_or(Some(Value::Null), snapshot_value);
        let rows = |rows: Vec<SessionSnapshot>| {
            rows.iter()
                .map(snapshot_value)
                .collect::<Option<Vec<_>>>()
                .map(Value::Array)
        };
        match self {
            Self::Receive { event } => session_bridge::receive(engine, pairs, &event.envelope()?),
            Self::MergeUsageLimits { limits } => {
                Some(json!(engine.merge_usage_limits(limits.limits()?)))
            }
            Self::MarkTerminalClosed { id } => row(engine.mark_terminal_closed(&id)),
            Self::SetViewer { id, process_id } => row(engine.set_viewer(process_id, &id)),
            Self::ApplyStatus { id, status } => row(engine.apply_status(status.status()?, &id)),
            Self::ApplyFact { id, fact } => row(engine.apply_fact(&fact.fact()?, &id)),
            Self::ResetCodexQuestionBeacon { id, at } => {
                row(engine.reset_codex_question_beacon(&id, moment(at)?))
            }
            Self::ApplySignals { id, signals } => {
                row(engine.apply_signals(&signals.signals(), &id))
            }
            Self::ApplyDescription { id, description } => {
                row(engine.apply_description(&description, &id))
            }
            Self::MarkObserved { id, at } => row(engine.mark_observed(moment(at)?, &id)),
            Self::SetMonitoringFault { id, fault } => {
                row(engine.set_monitoring_fault(fault.map(|fault| fault.0), &id))
            }
            Self::MarkSessionClosed { id, at } => row(engine.mark_session_closed(&id, moment(at)?)),
            Self::Restore { sessions } => {
                let sessions = sessions
                    .into_iter()
                    .map(SessionRecord::snapshot)
                    .collect::<Option<Vec<_>>>()?;
                rows(engine.restore(&sessions))
            }
            Self::RemoveSession { id } => row(engine.remove_session(&id)),
            Self::DismissSession { id } => row(engine.dismiss_session(&id)),
            Self::WasDismissed { id } => Some(json!(engine.was_dismissed(&id))),
            Self::RemoveWhenClosed { id } => {
                engine.remove_when_closed(&id);
                Some(Value::Null)
            }
            Self::TakeRowsEndedAsAsked => rows(engine.take_rows_ended_as_asked()),
            Self::RememberedWaitsAwaitingEvidence => engine
                .remembered_waits_awaiting_evidence()
                .iter()
                .map(|(id, wait)| Some((id.clone(), Wait::of(wait)?)))
                .collect::<Option<BTreeMap<_, _>>>()
                .and_then(|waits| serde_json::to_value(waits).ok()),
            Self::ConfirmRememberedWait { id, evidence } => {
                let evidence = optional(evidence, Evidence::evidence).ok()?;
                row(engine.confirm_remembered_wait(&id, evidence.as_ref()))
            }
            Self::ReconcileDiscoveredProcesses { processes } => {
                session_bridge::reconcile(engine, pairs, processes)
            }
            Self::MarkDesktopSessionsClosed { source, at } => {
                rows(engine.mark_desktop_sessions_closed(source, moment(at)?))
            }
            Self::MarkUnwatchedSessionsDisconnected {
                now,
                after,
                watched_session_ids,
            } => rows(engine.mark_unwatched_sessions_disconnected(
                moment(now)?,
                Duration::try_from_secs_f64(after).ok()?,
                &watched_session_ids,
            )),
            Self::RemoveExpiredClosedSessions { now, retention } => {
                Some(json!(engine.remove_expired_closed_sessions(
                    moment(now)?,
                    Duration::try_from_secs_f64(retention).ok()?
                )))
            }
            Self::Snapshots => {
                let limits = AgentSource::ALL
                    .iter()
                    .filter_map(|source| engine.usage_limits(*source))
                    .map(Limits::of)
                    .collect::<Option<Vec<_>>>()?;
                Some(json!({
                    "rows": rows(engine.snapshots().values().cloned().collect())?,
                    "usageLimits": serde_json::to_value(limits).ok()?,
                    "agentProcesses": session_bridge::pairings(pairs)?,
                }))
            }
            Self::Order(order) => order.run(ordering),
            Self::Monitor(call) => call.run(monitor),
            Self::ResourceHistory(call) => call.run(resources),
            Self::Transcripts(call) => call.run(transcripts),
            Self::Session(call) => call.run(engine, pairs),
        }
    }
}

// MARK: - Queries

/// A rule that remembers nothing, asked once.
#[derive(Deserialize)]
#[serde(tag = "op")]
enum Query {
    /// The block a session is in at this moment.
    #[serde(rename = "block")]
    Block {
        session: Box<SessionRecord>,
        now: f64,
    },
    /// The sessions given, in the places the shown list held them; the result is each one's
    /// place in the list given.
    #[serde(rename = "holdingPlaces")]
    HoldingPlaces {
        #[serde(rename = "shownIDs")]
        shown_ids: Vec<String>,
        ordered: Vec<SessionRecord>,
    },
    /// What the sampled processes cost each session (`resource_bridge`).
    #[serde(rename = "resourceReport")]
    ResourceReport(Box<resource_bridge::Question>),
    /// Whether a resource monitor in this state keeps a timer.
    #[serde(rename = "shouldSample")]
    ShouldSample {
        #[serde(rename = "isEnabled")]
        is_enabled: bool,
        sessions: Vec<SessionRecord>,
    },
    /// The debug log's line about a report, given as the text `resourceReport` answered as
    /// `previous`.
    #[serde(rename = "resourceSummary")]
    ResourceSummary { report: String, milliseconds: f64 },
    /// The row's template as the repairs leave it.
    #[serde(rename = "rowLayout")]
    RowLayout { template: row_bridge::Template },
    /// The row's template the settings file's values hold.
    #[serde(rename = "rowLayoutRead")]
    RowLayoutRead {
        settings: BTreeMap<String, JsonValue>,
    },
    /// Every key of the row's template as the settings file keeps it.
    #[serde(rename = "rowLayoutValues")]
    RowLayoutValues { template: row_bridge::Template },
    /// The parts of a row that narrow when the widget does.
    #[serde(rename = "rowPartsGivingWay")]
    RowPartsGivingWay,
    /// What each row's resources part reads, from the latest figure of its session.
    #[serde(rename = "rowResourceTexts")]
    RowResourceTexts {
        style: String,
        figures: Vec<Option<row_bridge::Figure>>,
    },
    /// The widest figures a row keeps room for on a machine of `cores` cores.
    #[serde(rename = "rowWidestFigures")]
    RowWidestFigures { cores: u32 },
    /// What each session's row says and decides under one template at one moment.
    #[serde(rename = "rows")]
    Rows {
        /// Read one by one, so that a session this core cannot read costs only its own row.
        sessions: Vec<Value>,
        template: row_bridge::Template,
        /// Seconds since 2001.
        now: f64,
        #[serde(rename = "watchesResources")]
        watches_resources: bool,
    },
    /// What has to happen to the rows on screen so that they show a new list.
    #[serde(rename = "rowListUpdate")]
    RowListUpdate {
        old: Vec<row_bridge::ListedRow>,
        new: Vec<row_bridge::ListedRow>,
    },
    /// What the hover card over one session's row says.
    #[serde(rename = "hoverCard")]
    HoverCard(Box<card_bridge::CardQuestion>),
    /// What the hover card says of memory and processor, from what the app holds of them.
    #[serde(rename = "cardResources")]
    CardResources(Box<card_bridge::Reading>),
    /// The line under the divider for each account's limits, its clocks left for the app to
    /// write in the person's own way.
    #[serde(rename = "usageLines")]
    UsageLines {
        limits: Vec<Value>,
        /// Seconds since 2001: the menu's short form for that moment, or the widget's full one.
        #[serde(rename = "compactAt", default)]
        compact_at: Option<f64>,
    },
    /// Which accounts' limits the widget writes under its rows (`widget_usage_places`).
    #[serde(rename = "widgetUsage")]
    WidgetUsage { sources: Vec<AgentSource> },
    /// Everything a theme's look decides for one count of sessions by phase.
    #[serde(rename = "lookDecisions")]
    LookDecisions(Box<theme_bridge::LookQuestion>),
    /// The event log's line about an accepted event (`event_log::describe`).
    #[serde(rename = "eventLine")]
    EventLine { event: Box<Event> },
    /// A message stamped with the time the shell formatted, and bounded (`event_log::entry`).
    #[serde(rename = "logEntry")]
    LogEntry { time: String, message: String },
    /// Entries bounded as the event log keeps them (`event_log::bounded_entry`).
    #[serde(rename = "boundedEntries")]
    BoundedEntries { entries: Vec<String> },
    /// A desktop client's link to one of its own sessions (`desktop_session_link`), answered as
    /// `{"link": …}`, `null` when the client would refuse the identifier or the transcript is
    /// another session's.
    #[serde(rename = "desktopLink")]
    DesktopLink { link: DesktopLinkQuestion },
    /// The waiting chats among these sessions, in order, with their words (`waiting_chats`).
    #[serde(rename = "waitingRows")]
    WaitingRows { sessions: Vec<Value> },
    /// The waiting chats among these sessions that a search leaves, found by their words or by
    /// their entry in the window's catalog.
    #[serde(rename = "waitingSearch")]
    WaitingSearch {
        sessions: Vec<Value>,
        search: String,
        entries: Vec<waiting_bridge::Entry>,
    },
    /// The chats of the Projects & Recent window that a scope, a filter and a search leave at
    /// `now`, by identifier, in order (`project_catalog::visible`).
    #[serde(rename = "catalogVisible")]
    CatalogVisible {
        entries: Vec<waiting_bridge::Entry>,
        scope: catalog_bridge::Scope,
        filter: String,
        search: String,
        now: f64,
    },
    /// The page an `agentwatch://` link names (`project_catalog::WatchDestination`), answered as
    /// `{"destination": …}`, `null` when it names none.
    #[serde(rename = "watchDestination")]
    WatchDestination { link: String, development: bool },
    /// A click on a session's row after the steps the app has taken (`session_reach::click`),
    /// answered as `{"ask": step}` while it needs another, then `{"click": …, "notes": […]}`
    /// (ADR-0050).
    #[serde(rename = "click")]
    Click {
        session: Value,
        steps: Vec<click_bridge::Step>,
    },
    /// The same for a menu line, whose session is `null` when it has gone
    /// (`session_reach::menu_click`).
    #[serde(rename = "menuClick")]
    MenuClick {
        session: Value,
        steps: Vec<click_bridge::Step>,
    },
    /// What a click on the row would do (`session_reach::reach`), by the same steps as a click:
    /// `{"ask": step}`, then `{"reach": …, "notes": []}` (ADR-0050).
    #[serde(rename = "reach")]
    Reach {
        session: Value,
        steps: Vec<click_bridge::Step>,
    },
    /// Whether the question to end the agent still holds (`end_agent_question_holds`); the
    /// session is `null` when it has gone. `{"holds": …, "notes": []}` at the end.
    #[serde(rename = "endAgentQuestionHolds")]
    EndAgentQuestionHolds {
        session: Value,
        steps: Vec<click_bridge::Step>,
    },
    /// The yes to that question (`session_reach::end_agent`): `{"ending": …, "notes": […]}` at the
    /// end, the ending `null` when nothing is to be done.
    #[serde(rename = "endAgent")]
    EndAgent {
        id: String,
        session: Value,
        steps: Vec<click_bridge::Step>,
    },
    /// A change to, or question about, `agents-heard.json` as the shell holds it
    /// (`heard_bridge`).
    #[serde(rename = "agentsHeard")]
    AgentsHeard {
        document: Value,
        change: heard_bridge::Change,
    },
    /// The name every line about the session `id` starts with (`supervisor_log::label_of_id`).
    #[serde(rename = "sessionLabel")]
    SessionLabel { id: String },
    /// One line the event log says about a session (`supervisor_log`).
    #[serde(rename = "sessionNote")]
    SessionNote {
        note: Box<supervisor_log_bridge::Note>,
    },
    /// The status menu's summary line for counts of needs you, working, done and idle.
    #[serde(rename = "menuSummary")]
    MenuSummary { counts: [usize; 4] },
    /// Each state's name where a person picks it.
    #[serde(rename = "attentionNames")]
    AttentionNames,
    /// The title of the menu's widget line.
    #[serde(rename = "widgetLineTitle")]
    WidgetLineTitle {
        #[serde(rename = "isWidgetVisible")]
        is_widget_visible: bool,
    },
    /// The menu's session lines, or the sessions it has to know about first.
    #[serde(rename = "menuSessionLines")]
    MenuSessionLines {
        sessions: Vec<Value>,
        listing: Vec<String>,
        /// Whether each session's agent can be ended, for the sessions already asked about.
        #[serde(default)]
        endable: BTreeMap<String, bool>,
    },
    /// Where each cell of the icon's grid stands.
    #[serde(rename = "iconGrid")]
    IconGrid { count: usize },
    /// Each state's share of the sphere icon.
    #[serde(rename = "sphereLayout")]
    SphereLayout {
        counts: Vec<usize>,
        #[serde(rename = "needsPersonFirst")]
        needs_person_first: bool,
    },
    /// How opaque each mark is at one point of its breath.
    #[serde(rename = "breaths")]
    Breaths { depths: Vec<f64>, phase: f64 },
    /// The widget's counter of rows hidden past an edge.
    #[serde(rename = "overflowBadge")]
    OverflowBadge {
        hidden: usize,
        #[serde(rename = "needingYou")]
        needing_you: usize,
    },
    /// Whether each session's row can be dismissed at one moment, and from when.
    #[serde(rename = "dismissals")]
    Dismissals {
        sessions: Vec<Value>,
        /// Seconds since 2001.
        now: f64,
    },
    /// What the hover card says of one session's work and name.
    #[serde(rename = "sessionTexts")]
    SessionTexts { session: Box<SessionRecord> },
    /// The number beside each counter.
    #[serde(rename = "counterTexts")]
    CounterTexts { counts: Vec<row_bridge::Counted> },
    /// What each row gives up when the widget is too narrow for it.
    #[serde(rename = "rowFits")]
    RowFits(row_bridge::MeasuredRows),
    /// Each row's timer, from the seconds since its session last spoke.
    #[serde(rename = "elapsedTexts")]
    ElapsedTexts { seconds: Vec<f64> },
    /// Any other op: one rule of one subject (`RuleQuery`).
    #[serde(untagged)]
    Rule(RuleQuery),
}

/// The answer to one query, as `{"result": …}`, or `None` when the query cannot be read.
pub fn query(command: &[u8]) -> Option<Vec<u8>> {
    let result = match serde_json::from_slice(command).ok()? {
        Query::Block { session, now } => {
            json!(SessionBlock::of(&session.snapshot()?, moment(now)?).name())
        }
        Query::HoldingPlaces { shown_ids, ordered } => {
            let ordered = snapshots(ordered)?;
            let references: Vec<&SessionSnapshot> = ordered.iter().collect();
            json!(places(
                &ordered,
                &SessionOrdering::holding_places(&shown_ids, &references)
            )?)
        }
        Query::ResourceReport(question) => question.answer()?,
        Query::ShouldSample {
            is_enabled,
            sessions,
        } => monitor_bridge::sampling(is_enabled, sessions)?,
        Query::ResourceSummary {
            report,
            milliseconds,
        } => monitor_bridge::summary_line(&report, milliseconds)?,
        Query::RowLayout { template } => row_bridge::repaired(&template)?,
        Query::RowLayoutRead { settings } => row_bridge::read(&settings)?,
        Query::RowLayoutValues { template } => row_bridge::values(&template)?,
        Query::RowPartsGivingWay => row_bridge::giving_way(),
        Query::RowResourceTexts { style, figures } => row_bridge::resource_texts(&style, &figures)?,
        Query::RowWidestFigures { cores } => row_bridge::widest_figures(cores),
        Query::Rows {
            sessions,
            template,
            now,
            watches_resources,
        } => row_bridge::rows(sessions, &template, moment(now)?, watches_resources)?,
        Query::RowListUpdate { old, new } => row_bridge::list_update(&old, &new),
        Query::RowFits(measured) => row_bridge::fits(&measured),
        Query::Dismissals { sessions, now } => row_bridge::dismissals(sessions, moment(now)?),
        Query::HoverCard(question) => card_bridge::hover_card(*question)?,
        Query::LookDecisions(question) => theme_bridge::look_decisions(&question)?,
        Query::EventLine { event } => event_log_bridge::event_line(&event.envelope()?),
        Query::LogEntry { time, message } => event_log_bridge::log_entry(&time, &message),
        Query::BoundedEntries { entries } => event_log_bridge::bounded_entries(&entries),
        Query::DesktopLink { link } => json!({ "link": link.answer() }),
        Query::WaitingRows { sessions } => waiting_bridge::rows(&sessions)?,
        Query::WaitingSearch {
            sessions,
            search,
            entries,
        } => waiting_bridge::search(&sessions, &search, entries)?,
        Query::CatalogVisible {
            entries,
            scope,
            filter,
            search,
            now,
        } => catalog_bridge::visible(entries, scope, &filter, &search, moment(now)?)?,
        Query::Click { session, steps } => click_bridge::click(&session, steps)?,
        Query::MenuClick { session, steps } => click_bridge::menu_click(&session, steps)?,
        Query::AgentsHeard { document, change } => heard_bridge::answer(&document, change)?,
        Query::Reach { session, steps } => click_bridge::reach(&session, steps)?,
        Query::EndAgentQuestionHolds { session, steps } => {
            click_bridge::end_agent_question_holds(&session, steps)?
        }
        Query::EndAgent { id, session, steps } => click_bridge::end_agent(&id, &session, steps)?,
        Query::WatchDestination { link, development } => {
            catalog_bridge::destination(&link, development)
        }
        Query::SessionLabel { id } => supervisor_log_bridge::label(&id),
        Query::SessionNote { note } => supervisor_log_bridge::note(*note),
        Query::MenuSummary { counts } => menu_bridge::summary(counts),
        Query::AttentionNames => menu_bridge::attention_names(),
        Query::WidgetLineTitle { is_widget_visible } => {
            menu_bridge::widget_title(is_widget_visible)
        }
        Query::MenuSessionLines {
            sessions,
            listing,
            endable,
        } => menu_bridge::session_lines(&sessions, &listing, &endable)?,
        Query::IconGrid { count } => menu_bridge::grid(count),
        Query::SphereLayout {
            counts,
            needs_person_first,
        } => menu_bridge::sphere(&counts, needs_person_first),
        Query::Breaths { depths, phase } => menu_bridge::breaths(&depths, phase),
        Query::OverflowBadge {
            hidden,
            needing_you,
        } => menu_bridge::overflow(hidden, needing_you),
        Query::CardResources(reading) => card_bridge::card_resources_of(*reading)?,
        Query::UsageLines { limits, compact_at } => {
            card_bridge::usage_lines(limits, optional(compact_at, moment).ok()?)
        }
        Query::WidgetUsage { sources } => json!(widget_usage_places(&sources)),
        Query::SessionTexts { session } => row_bridge::session_texts(*session)?,
        Query::CounterTexts { counts } => row_bridge::counter_texts(&counts)?,
        Query::ElapsedTexts { seconds } => row_bridge::elapsed_texts(&seconds),
        Query::Rule(rule) => rule.answer()?,
    };
    serde_json::to_vec(&json!({ "result": result })).ok()
}

/// A question that names one rule of one subject, which that subject's module answers. Kept
/// apart from `Query` so the dispatch stays short; the wire names are the same, and `Query`
/// reads it from the bytes it has already parsed when no op of its own matches.
#[derive(Deserialize)]
#[serde(tag = "op")]
enum RuleQuery {
    /// One rule of the settings file's widget keys (`settings_bridge`).
    #[serde(rename = "widgetSettingRule")]
    WidgetSetting { rule: settings_bridge::Rule },
    /// One rule of the themes folder (`theme_store_bridge`).
    #[serde(rename = "themeStoreRule")]
    ThemeStore { rule: theme_store_bridge::Rule },
    /// The words of the Resources and Usage pages and the end-agent question (`page_words_bridge`).
    #[serde(rename = "pageWordsRule")]
    PageWords { rule: page_words_bridge::Rule },
    /// Git protection's page (`git_rules_bridge`), asked about no file.
    #[serde(rename = "gitRulesRule")]
    GitRules { rule: git_rules_bridge::Rule },
    /// The files the app remembers between launches (`memory_bridge`).
    #[serde(rename = "memoryFilesRule")]
    MemoryFiles { rule: memory_bridge::Rule },
    /// A read back of a Codex transcript after a restart (`codex_recovery_bridge`).
    #[serde(rename = "codexRecoveryRule")]
    CodexRecovery { rule: codex_recovery_bridge::Rule },
    /// Where a watched transcript is read from (`transcript_watch_bridge`).
    #[serde(rename = "transcriptWatchRule")]
    TranscriptWatch { rule: transcript_watch_bridge::Rule },
    /// When Claude Code's record of a process is read (`record_watch_bridge`).
    #[serde(rename = "recordWatchRule")]
    RecordWatch { rule: record_watch_bridge::Rule },
    /// The settings window's words and the Order page's footnote (`settings_window_bridge`).
    #[serde(rename = "settingsWindowRule")]
    SettingsWindow { rule: settings_window_bridge::Rule },
    /// A look's edits, what text on a background is drawn for and the icon's cells
    /// (`theme_bridge`).
    #[serde(rename = "themeRule")]
    Theme { rule: theme_bridge::Rule },
    /// One rule of the theme editor (`theme_editor_bridge`).
    #[serde(rename = "themeEditorRule")]
    ThemeEditor { rule: theme_editor_bridge::Rule },
    /// One rule of finding a session's transcript (`transcript_locator_bridge`).
    #[serde(rename = "transcriptLocatorRule")]
    TranscriptLocator {
        rule: transcript_locator_bridge::Rule,
    },
    /// How Git is asked, and what about a branch (`git_command_bridge`).
    #[serde(rename = "gitCommandRule")]
    GitCommand { rule: git_command_bridge::Rule },
    /// When the app may start Claude Code for the plan's usage (`claude_usage_bridge`).
    #[serde(rename = "claudeUsageRule")]
    ClaudeUsage { rule: claude_usage_bridge::Rule },
    /// One of the supervisor's small rules (`supervisor_bridge`), answered as the rule's value.
    #[serde(rename = "supervisorRule")]
    Supervisor { rule: supervisor_bridge::Rule },
    /// What a row's fields mean (`session_facts_bridge`).
    #[serde(rename = "sessionFactsRule")]
    SessionFacts { rule: session_facts_bridge::Rule },
    /// An agent's folders and the labels its identifiers go by (`session_files_bridge`).
    #[serde(rename = "sessionFilesRule")]
    SessionFiles { rule: session_files_bridge::Rule },
    /// The list of changes and the message between two copies of the app (`update_bridge`).
    #[serde(rename = "updateRule")]
    Update { rule: update_bridge::Rule },
    /// The rules about a background session's door and window (`background_session_bridge`).
    #[serde(rename = "backgroundSessionRule")]
    BackgroundSession {
        rule: background_session_bridge::Rule,
    },
    /// A repository's working copies and their settings page (`working_copies_bridge`).
    #[serde(rename = "workingCopiesRule")]
    WorkingCopies { rule: working_copies_bridge::Rule },
    /// One of the Tooling page's rules (`tooling_bridge`), answered as the rule's value.
    #[serde(rename = "toolingRule")]
    Tooling { rule: tooling_bridge::Rule },
    /// An agent's hooks and changing them (`agent_install_bridge`), asked about no file.
    #[serde(rename = "agentInstallRule")]
    AgentInstall { rule: agent_install_bridge::Rule },
    /// The words of Git protection's hook (`git_hook_bridge`), asked about no file.
    #[serde(rename = "gitHookRule")]
    GitHook { rule: git_hook_bridge::Rule },
    /// What the guide that connects an agent says (`setup_guide_bridge`).
    #[serde(rename = "setupGuideRule")]
    SetupGuide { rule: setup_guide_bridge::Rule },
    /// Having Codex trust the app's hooks (`codex_trust_bridge`), answered as the rule's value.
    #[serde(rename = "codexTrustRule")]
    CodexTrust { rule: codex_trust_bridge::Rule },
    /// One of the rules about where windows stand (`window_bridge`), answered as the rule's value.
    #[serde(rename = "windowRule")]
    Window { rule: window_bridge::Rule },
    /// The event log's words and how its file is counted (`event_log_bridge`).
    #[serde(rename = "eventLogRule")]
    EventLog { rule: event_log_bridge::Rule },
    /// The rest of the Projects & Recent window, and the words of the waiting chats and their
    /// beacon (`catalog_bridge`).
    #[serde(rename = "catalogRule")]
    Catalog { rule: catalog_bridge::Rule },
    /// What the pointer or a rebuilt list means to the hover card (`card_bridge`), for a shell
    /// that keeps the session the pointer is on.
    #[serde(rename = "hoverCardStep")]
    HoverCardStep {
        #[serde(default)]
        hovered: Option<String>,
        event: card_bridge::HoverEvent,
    },
    /// What stands at a row's end when its `×` is offered as `dismissal` says (`row_bridge`).
    #[serde(rename = "dismissColumn")]
    DismissColumn {
        dismissal: row_bridge::DismissOffer,
        #[serde(rename = "reservesColumn")]
        reserves_column: bool,
    },
    /// The menu's line for every account's limits, and its tooltip.
    #[serde(rename = "menuUsageLine")]
    MenuUsageLine { limits: Vec<Value>, now: f64 },
    /// When the short form of these lines next says something else by itself.
    #[serde(rename = "shortUsageChange")]
    ShortUsageChange {
        limits: Vec<Value>,
        /// Seconds since 2001.
        now: f64,
    },
}

impl RuleQuery {
    fn answer(self) -> Option<Value> {
        Some(match self {
            RuleQuery::ShortUsageChange { limits, now } => {
                card_bridge::short_usage_change(limits, moment(now)?)
            }
            RuleQuery::HoverCardStep { hovered, event } => card_bridge::hover_step(hovered, event),
            RuleQuery::DismissColumn {
                dismissal,
                reserves_column,
            } => row_bridge::dismiss_column_of(dismissal, reserves_column),
            RuleQuery::MenuUsageLine { limits, now } => {
                card_bridge::menu_usage_line(limits, moment(now)?)
            }
            RuleQuery::EventLog { rule } => event_log_bridge::answer(&rule),
            RuleQuery::Catalog { rule } => catalog_bridge::answer(rule)?,
            RuleQuery::WidgetSetting { rule } => settings_bridge::answer(rule)?,
            RuleQuery::ThemeStore { rule } => theme_store_bridge::answer(rule)?,
            RuleQuery::Theme { rule } => theme_bridge::answer(&rule)?,
            RuleQuery::ThemeEditor { rule } => theme_editor_bridge::answer(rule),
            RuleQuery::GitRules { rule } => git_rules_bridge::answer(rule)?,
            RuleQuery::PageWords { rule } => page_words_bridge::answer(rule)?,
            RuleQuery::SettingsWindow { rule } => settings_window_bridge::answer(rule)?,
            RuleQuery::RecordWatch { rule } => record_watch_bridge::answer(rule)?,
            RuleQuery::TranscriptWatch { rule } => transcript_watch_bridge::answer(&rule),
            RuleQuery::CodexRecovery { rule } => codex_recovery_bridge::answer(rule)?,
            RuleQuery::MemoryFiles { rule } => memory_bridge::answer(rule)?,
            RuleQuery::TranscriptLocator { rule } => transcript_locator_bridge::answer(rule),
            RuleQuery::Supervisor { rule } => supervisor_bridge::answer(rule)?,
            RuleQuery::BackgroundSession { rule } => background_session_bridge::answer(rule)?,
            RuleQuery::SessionFacts { rule } => session_facts_bridge::answer(rule)?,
            RuleQuery::SessionFiles { rule } => session_files_bridge::answer(rule)?,
            RuleQuery::Update { rule } => update_bridge::answer(&rule),
            RuleQuery::ClaudeUsage { rule } => claude_usage_bridge::answer(rule)?,
            RuleQuery::WorkingCopies { rule } => working_copies_bridge::answer(rule)?,
            RuleQuery::Tooling { rule } => tooling_bridge::answer(rule)?,
            RuleQuery::AgentInstall { rule } => agent_install_bridge::answer(rule)?,
            RuleQuery::GitHook { rule } => git_hook_bridge::answer(rule),
            RuleQuery::GitCommand { rule } => git_command_bridge::answer(rule),
            RuleQuery::SetupGuide { rule } => setup_guide_bridge::answer(rule)?,
            RuleQuery::CodexTrust { rule } => codex_trust_bridge::answer(rule)?,
            RuleQuery::Window { rule } => window_bridge::answer(rule)?,
        })
    }
}

/// A rule asked about bytes the caller read, such as the tail of a transcript. The bytes travel
/// beside the question rather than inside it: a tail can end part-way through a character, and
/// the offsets in an answer count the bytes as they lie in the file.
#[derive(Deserialize)]
#[serde(tag = "op")]
enum Reading {
    /// The facts and signals in the bytes appended to a transcript since the last read
    /// (`transcript_reader::read`).
    #[serde(rename = "readTranscript")]
    ReadTranscript {
        source: AgentSource,
        #[serde(rename = "observedAt")]
        observed_at: f64,
    },
    /// What the opening of a transcript says about the session
    /// (`transcript_reader::read_opening`).
    #[serde(rename = "readOpening")]
    ReadOpening { source: AgentSource },
    /// What the event log's file holds, read back at launch from `tail_offset` on
    /// (`event_log::stored_entries`).
    #[serde(rename = "storedEntries")]
    StoredEntries { cut: bool },
    /// What `agents-heard.json` says, in the form the shell holds (`heard_bridge::read`).
    #[serde(rename = "readAgentsHeard")]
    ReadAgentsHeard,
    /// What one reading of a `.claude.json` brought (`claude_usage::read_config_file`):
    /// `{"limits": …, "isWhole": …}`.
    #[serde(rename = "readClaudeUsage")]
    ReadClaudeUsage { now: f64 },
    /// What a line of Claude Code's output says to the `get_usage` request named `id`
    /// (`claude_usage_bridge`).
    #[serde(rename = "readClaudeUsageReply")]
    ClaudeUsageReply { id: String, now: f64 },
    /// The settings file (`settings_bridge::read_file`).
    #[serde(rename = "readSettingsFile")]
    ReadSettingsFile,
    /// The file an agent's hooks stand in (`agent_install_bridge`).
    #[serde(rename = "agentInstallFile")]
    AgentInstall {
        reading: agent_install_bridge::Reading,
    },
    /// Git protection's hook in an agent's profile (`git_hook_bridge`).
    #[serde(rename = "gitHookProfile")]
    GitHookProfile { reading: git_hook_bridge::Reading },
    /// Git protection's rules file (`git_rules_bridge`).
    #[serde(rename = "gitRules")]
    GitRules { reading: git_rules_bridge::Reading },
    /// What Git printed about a working copy (`working_copies_bridge`).
    #[serde(rename = "readGitOutput")]
    GitOutput {
        reading: working_copies_bridge::Reading,
    },
    /// What one of an agent's own files says (`session_files_bridge`).
    #[serde(rename = "readSessionFile")]
    SessionFile {
        reading: session_files_bridge::Reading,
    },
    /// Which processes of this machine are an agent's (`process_search_bridge`).
    #[serde(rename = "searchProcesses")]
    SearchProcesses {
        search: process_search_bridge::Search,
        answers: process_search_bridge::Answers,
    },
    /// One pass of the resource monitor over the machine (`resource_sampler_bridge`).
    #[serde(rename = "sampleResources")]
    SampleResources {
        answers: resource_sampler_bridge::Answers,
    },
    /// `sessions-remembered.json` read back (`memory_bridge`).
    #[serde(rename = "readSessionMemory")]
    ReadSessionMemory,
    /// The bytes a read back of a Codex transcript asked for (`codex_recovery_bridge`).
    #[serde(rename = "codexRecoveryStep")]
    CodexRecoveryStep {
        state: crate::codex_recovery::Recovery,
    },
    /// One read of a watched transcript, ordinary or first (`transcript_watch_bridge`).
    #[serde(rename = "watchTranscript")]
    WatchTranscript {
        source: AgentSource,
        read: transcript_watch_bridge::Read,
    },
    /// What a tail read while catching up says about a remembered wait
    /// (`transcript_watch_bridge`).
    #[serde(rename = "tailWaitEvidence")]
    TailWaitEvidence {
        source: AgentSource,
        dialogs: Vec<crate::memory_files::Dialog>,
    },
    /// Whether an asking Codex subagent, known by `label`, has stopped, from the tail of its own
    /// file (`transcript_watch::subagent_end`): the fact, or `null` while its turn goes on.
    #[serde(rename = "subagentEnd")]
    SubagentEnd { label: String },
}

/// The answer to one reading of `bytes`, as `{"result": …}`, or `None` when the question
/// cannot be read.
///
/// A transcript tail too large to be read is an answer, not a failure:
/// `{"incrementTooLarge": count}` beside `{"increment": …}`, because the caller acts on it.
pub fn query_about(command: &[u8], bytes: &[u8]) -> Option<Vec<u8>> {
    let result = match serde_json::from_slice(command).ok()? {
        Reading::ReadTranscript {
            source,
            observed_at,
        } => match transcript_reader::read(bytes, source, moment(observed_at)?) {
            Ok(increment) => json!({ "increment": {
                "facts": increment.facts.iter().map(Fact::of).collect::<Option<Vec<_>>>()?,
                "consumedByteCount": increment.consumed_byte_count,
                "newestRecordAt": optional(increment.newest_record_at, file_seconds).ok()?,
                "signals": Signals::of(&increment.signals),
            } }),
            Err(TranscriptReadError::IncrementTooLarge { actual_byte_count }) => {
                json!({ "incrementTooLarge": actual_byte_count })
            }
        },
        Reading::ReadOpening { source } => {
            json!(Signals::of(&transcript_reader::read_opening(bytes, source)))
        }
        Reading::StoredEntries { cut } => event_log_bridge::stored(bytes, cut),
        Reading::ReadAgentsHeard => heard_bridge::read(bytes)?,
        Reading::GitRules { reading } => git_rules_bridge::read(reading, bytes)?,
        Reading::ReadSettingsFile => settings_bridge::read_file(bytes),
        Reading::AgentInstall { reading } => agent_install_bridge::read(reading, bytes)?,
        Reading::GitHookProfile { reading } => git_hook_bridge::read(reading, bytes)?,
        Reading::GitOutput { reading } => working_copies_bridge::read(&reading, bytes),
        Reading::SessionFile { reading } => session_files_bridge::read(reading, bytes)?,
        Reading::SearchProcesses { search, answers } => {
            process_search_bridge::answer(&search, answers, bytes)?
        }
        Reading::SampleResources { answers } => resource_sampler_bridge::answer(answers, bytes)?,
        Reading::ReadSessionMemory => memory_bridge::read_sessions(bytes)?,
        Reading::CodexRecoveryStep { state } => codex_recovery_bridge::take(state, bytes)?,
        Reading::WatchTranscript { source, read } => {
            transcript_watch_bridge::read(read, source, bytes)?
        }
        Reading::TailWaitEvidence { source, dialogs } => {
            transcript_watch_bridge::tail_wait_evidence(bytes, source, dialogs)?
        }
        Reading::SubagentEnd { label } => match transcript_watch::subagent_end(&label, bytes) {
            Some(fact) => json!(Fact::of(&fact)?),
            None => Value::Null,
        },
        Reading::ReadClaudeUsage { now } => {
            let file = read_config_file(bytes, moment(now)?);
            let limits = match &file.limits {
                Some(limits) => json!(Limits::of(limits)?),
                None => Value::Null,
            };
            json!({ "limits": limits, "isWhole": file.is_whole })
        }
        Reading::ClaudeUsageReply { id, now } => claude_usage_bridge::read_reply(bytes, &id, now)?,
    };
    serde_json::to_vec(&json!({ "result": result })).ok()
}

pub(crate) fn snapshots(records: Vec<SessionRecord>) -> Option<Vec<SessionSnapshot>> {
    records.into_iter().map(SessionRecord::snapshot).collect()
}

/// Where each of `arranged` stands in `given`, by identity rather than by name: two sessions
/// with one identifier are still two rows.
fn places(given: &[SessionSnapshot], arranged: &[&SessionSnapshot]) -> Option<Vec<usize>> {
    arranged
        .iter()
        .map(|snapshot| given.iter().position(|row| std::ptr::eq(row, *snapshot)))
        .collect()
}

// MARK: - Results

fn snapshot_value(snapshot: &SessionSnapshot) -> Option<Value> {
    serde_json::to_value(SessionRecord::of(snapshot)?).ok()
}

/// `RowChange`, with each enumeration keyed by its case as Swift writes one.
pub(crate) fn row_change(change: &RowChange) -> Option<Value> {
    let mut fields = serde_json::Map::new();
    if let Some(row) = &change.row {
        fields.insert("row".to_owned(), snapshot_value(row)?);
    }
    if let Some(withheld) = change.withheld {
        let case = match withheld {
            Withholding::AnnouncedItself => "announcedItself",
            Withholding::EndedWithoutWorking => "endedWithoutWorking",
            Withholding::EndedAfterItsRowWasDismissed => "endedAfterItsRowWasDismissed",
        };
        fields.insert("withheld".to_owned(), json!({ case: {} }));
    }
    let departures = change
        .rows_that_left
        .iter()
        .map(|departure| {
            let reason = match departure.reason {
                DepartureReason::ClaimedByItsOwnSession => "claimedByItsOwnSession",
                DepartureReason::ItsProcessNowRunsAnother => "itsProcessNowRunsAnother",
                DepartureReason::FoldedIntoTheRowItContinues => "foldedIntoTheRowItContinues",
            };
            Some(json!({ "row": snapshot_value(&departure.row)?, "reason": { reason: {} } }))
        })
        .collect::<Option<Vec<_>>>()?;
    fields.insert("rowsThatLeft".to_owned(), Value::Array(departures));
    if let Some(note) = &change.note {
        let note = match note {
            IngestNote::Continued { folded_own_row } => {
                json!({ "continued": { "foldedOwnRow": folded_own_row } })
            }
            IngestNote::Released {
                copies,
                row_was_closed,
            } => json!({ "released": { "copies": copies, "rowWasClosed": row_was_closed } }),
        };
        fields.insert("note".to_owned(), note);
    }
    Some(Value::Object(fields))
}

pub(crate) fn process_change(change: &DiscoveredProcessChange) -> Option<Value> {
    let added = change
        .added
        .iter()
        .map(snapshot_value)
        .collect::<Option<Vec<_>>>()?;
    Some(json!({ "added": added, "removedIDs": change.removed_ids }))
}

// MARK: - Values in Swift's form

/// `EventEnvelope`.
#[derive(Deserialize)]
pub(crate) struct Event {
    #[serde(rename = "schemaVersion")]
    schema_version: i64,
    source: AgentSource,
    #[serde(rename = "sessionID")]
    session_id: String,
    #[serde(default)]
    description: Option<SessionDescription>,
    #[serde(rename = "activityID", default)]
    activity_id: Option<String>,
    #[serde(rename = "observedAt")]
    observed_at: f64,
    kind: String,
    #[serde(default)]
    mode: Option<Swift<SessionMode>>,
    #[serde(rename = "activityKind", default)]
    activity_kind: Option<String>,
    #[serde(rename = "activityOutlivesTurn")]
    activity_outlives_turn: bool,
    #[serde(rename = "activityOutlivesItsCall")]
    activity_outlives_its_call: bool,
    #[serde(rename = "userInputRequestKind", default)]
    user_input_request_kind: Option<Swift<UserInputRequestKind>>,
    #[serde(rename = "agentID", default)]
    agent_id: Option<String>,
    #[serde(rename = "agentProcessID", default)]
    agent_process_id: Option<i32>,
    #[serde(rename = "sharedHostProcessID", default)]
    shared_host_process_id: Option<i32>,
    #[serde(rename = "clientKind", default)]
    client_kind: Option<SessionClientKind>,
    #[serde(rename = "forkedFromSessionID", default)]
    forked_from_session_id: Option<String>,
    #[serde(rename = "startedAsCopy")]
    started_as_copy: bool,
    #[serde(rename = "backgroundWork", default)]
    background_work: Option<Vec<BackgroundWorkKind>>,
}

impl Event {
    pub(crate) fn envelope(self) -> Option<EventEnvelope> {
        Some(EventEnvelope {
            schema_version: self.schema_version,
            source: self.source,
            session_id: self.session_id,
            description: self.description,
            activity_id: self.activity_id,
            observed_at: moment(self.observed_at)?,
            kind: EventKind::named(&self.kind)?,
            mode: self.mode.map(|mode| mode.0),
            activity_kind: match self.activity_kind {
                Some(name) => Some(ActivityKind::named(&name)?),
                None => None,
            },
            activity_outlives_turn: self.activity_outlives_turn,
            activity_outlives_its_call: self.activity_outlives_its_call,
            user_input_request_kind: self.user_input_request_kind.map(|kind| kind.0),
            agent_id: self.agent_id,
            agent_process_id: self.agent_process_id,
            shared_host_process_id: self.shared_host_process_id,
            client_kind: self.client_kind,
            forked_from_session_id: self.forked_from_session_id,
            started_as_copy: self.started_as_copy,
            background_work: self.background_work,
        })
    }
}

/// `UsageWindow`.
#[derive(Serialize, Deserialize)]
struct Window {
    #[serde(rename = "usedPercentage")]
    used_percentage: f64,
    #[serde(rename = "resetsAt", default, skip_serializing_if = "Option::is_none")]
    resets_at: Option<f64>,
}

/// `AgentUsageLimits`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Limits {
    source: AgentSource,
    #[serde(rename = "fiveHour", default, skip_serializing_if = "Option::is_none")]
    five_hour: Option<Window>,
    #[serde(rename = "sevenDay", default, skip_serializing_if = "Option::is_none")]
    seven_day: Option<Window>,
    #[serde(rename = "observedAt")]
    observed_at: f64,
}

impl Window {
    fn of(window: &UsageWindow) -> Option<Self> {
        Some(Self {
            used_percentage: window.used_percentage,
            resets_at: optional(window.resets_at, file_seconds).ok()?,
        })
    }

    fn window(self) -> Option<UsageWindow> {
        Some(UsageWindow {
            used_percentage: self.used_percentage,
            resets_at: optional(self.resets_at, moment).ok()?,
        })
    }
}

impl Limits {
    pub(crate) fn of(limits: &AgentUsageLimits) -> Option<Self> {
        Some(Self {
            source: limits.source,
            five_hour: optional(limits.five_hour.as_ref(), Window::of).ok()?,
            seven_day: optional(limits.seven_day.as_ref(), Window::of).ok()?,
            observed_at: file_seconds(limits.observed_at)?,
        })
    }

    pub(crate) fn limits(self) -> Option<AgentUsageLimits> {
        Some(AgentUsageLimits {
            source: self.source,
            five_hour: optional(self.five_hour, Window::window).ok()?,
            seven_day: optional(self.seven_day, Window::window).ok()?,
            observed_at: moment(self.observed_at)?,
        })
    }
}

/// `ClaudeSessionStatus`.
#[derive(Deserialize)]
pub(crate) struct Status {
    state: String,
    #[serde(rename = "updatedAt")]
    updated_at: f64,
}

impl Status {
    pub(crate) fn status(self) -> Option<ClaudeSessionStatus> {
        let state = match self.state.as_str() {
            "busy" => ClaudeSessionState::Busy,
            "idle" => ClaudeSessionState::Idle,
            "waiting" => ClaudeSessionState::Waiting,
            "shell" => ClaudeSessionState::Shell,
            _ => return None,
        };
        Some(ClaudeSessionStatus {
            state,
            updated_at: moment(self.updated_at)?,
        })
    }
}

/// Which desktop client's link, and from what: Claude.app's from its own name for the session,
/// ChatGPT.app's from the name of the transcript found for the row.
#[derive(Debug, Deserialize)]
#[serde(tag = "client")]
pub(crate) enum DesktopLinkQuestion {
    #[serde(rename = "claude")]
    Claude {
        #[serde(rename = "desktopSessionID")]
        desktop_session_id: String,
    },
    #[serde(rename = "codex")]
    Codex {
        /// The transcript's file name without its extension.
        stem: String,
        #[serde(rename = "sessionLabel")]
        session_label: String,
    },
}

impl DesktopLinkQuestion {
    fn answer(&self) -> Option<String> {
        match self {
            Self::Claude { desktop_session_id } => {
                crate::desktop_session_link::claude(desktop_session_id)
            }
            Self::Codex {
                stem,
                session_label,
            } => crate::desktop_session_link::codex(stem, session_label),
        }
    }
}

/// `TranscriptFact`: an object with the case's name as its only key.
#[derive(Serialize, Deserialize)]
pub(crate) enum Fact {
    #[serde(rename = "callReturned")]
    CallReturned {
        #[serde(rename = "activityID")]
        activity_id: String,
        at: f64,
    },
    #[serde(rename = "callFailed")]
    CallFailed {
        #[serde(rename = "activityID")]
        activity_id: String,
        at: f64,
    },
    #[serde(rename = "workEnded")]
    WorkEnded {
        #[serde(rename = "activityID")]
        activity_id: String,
        at: f64,
    },
    #[serde(rename = "callStarted")]
    CallStarted {
        #[serde(rename = "activityID")]
        activity_id: String,
        kind: Swift<ActivityKind>,
        at: f64,
    },
    #[serde(rename = "codexQuestionAsked")]
    CodexQuestionAsked {
        #[serde(rename = "activityID")]
        activity_id: String,
        at: f64,
    },
    #[serde(rename = "codexQuestionAnswered")]
    CodexQuestionAnswered {
        #[serde(rename = "activityID")]
        activity_id: String,
        at: f64,
    },
    #[serde(rename = "codexTextSubmitted")]
    CodexTextSubmitted { at: f64 },
    #[serde(rename = "turnInterrupted")]
    TurnInterrupted { at: f64 },
    #[serde(rename = "turnRateLimited")]
    TurnRateLimited { at: f64 },
    #[serde(rename = "turnFailed")]
    TurnFailed { at: f64 },
}

impl Fact {
    pub(crate) fn of(fact: &TranscriptFact) -> Option<Self> {
        Some(match fact {
            TranscriptFact::CallReturned { activity_id, at } => Self::CallReturned {
                activity_id: activity_id.clone(),
                at: file_seconds(*at)?,
            },
            TranscriptFact::CallFailed { activity_id, at } => Self::CallFailed {
                activity_id: activity_id.clone(),
                at: file_seconds(*at)?,
            },
            TranscriptFact::WorkEnded { activity_id, at } => Self::WorkEnded {
                activity_id: activity_id.clone(),
                at: file_seconds(*at)?,
            },
            TranscriptFact::CallStarted {
                activity_id,
                kind,
                at,
            } => Self::CallStarted {
                activity_id: activity_id.clone(),
                kind: Swift(*kind),
                at: file_seconds(*at)?,
            },
            TranscriptFact::CodexQuestionAsked { activity_id, at } => Self::CodexQuestionAsked {
                activity_id: activity_id.clone(),
                at: file_seconds(*at)?,
            },
            TranscriptFact::CodexQuestionAnswered { activity_id, at } => {
                Self::CodexQuestionAnswered {
                    activity_id: activity_id.clone(),
                    at: file_seconds(*at)?,
                }
            }
            TranscriptFact::CodexTextSubmitted { at } => Self::CodexTextSubmitted {
                at: file_seconds(*at)?,
            },
            TranscriptFact::TurnInterrupted { at } => Self::TurnInterrupted {
                at: file_seconds(*at)?,
            },
            TranscriptFact::TurnRateLimited { at } => Self::TurnRateLimited {
                at: file_seconds(*at)?,
            },
            TranscriptFact::TurnFailed { at } => Self::TurnFailed {
                at: file_seconds(*at)?,
            },
        })
    }

    pub(crate) fn fact(self) -> Option<TranscriptFact> {
        Some(match self {
            Self::CallReturned { activity_id, at } => TranscriptFact::CallReturned {
                activity_id,
                at: moment(at)?,
            },
            Self::CallFailed { activity_id, at } => TranscriptFact::CallFailed {
                activity_id,
                at: moment(at)?,
            },
            Self::WorkEnded { activity_id, at } => TranscriptFact::WorkEnded {
                activity_id,
                at: moment(at)?,
            },
            Self::CallStarted {
                activity_id,
                kind,
                at,
            } => TranscriptFact::CallStarted {
                activity_id,
                kind: kind.into(),
                at: moment(at)?,
            },
            Self::CodexQuestionAsked { activity_id, at } => TranscriptFact::CodexQuestionAsked {
                activity_id,
                at: moment(at)?,
            },
            Self::CodexQuestionAnswered { activity_id, at } => {
                TranscriptFact::CodexQuestionAnswered {
                    activity_id,
                    at: moment(at)?,
                }
            }
            Self::CodexTextSubmitted { at } => {
                TranscriptFact::CodexTextSubmitted { at: moment(at)? }
            }
            Self::TurnInterrupted { at } => TranscriptFact::TurnInterrupted { at: moment(at)? },
            Self::TurnRateLimited { at } => TranscriptFact::TurnRateLimited { at: moment(at)? },
            Self::TurnFailed { at } => TranscriptFact::TurnFailed { at: moment(at)? },
        })
    }
}

/// `TranscriptSignals`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Signals {
    #[serde(rename = "modelName", default)]
    model_name: Option<String>,
    #[serde(rename = "reasoningEffort", default)]
    reasoning_effort: Option<String>,
    #[serde(rename = "contextInputTokens", default)]
    context_input_tokens: Option<i64>,
    #[serde(rename = "contextWindowTokens", default)]
    context_window_tokens: Option<i64>,
    #[serde(rename = "gitBranch", default)]
    git_branch: Option<String>,
    #[serde(rename = "threadKind", default)]
    thread_kind: Option<Swift<SessionThreadKind>>,
    #[serde(rename = "threadNickname", default)]
    thread_nickname: Option<String>,
}

impl Signals {
    pub(crate) fn of(signals: &TranscriptSignals) -> Self {
        Self {
            model_name: signals.model_name.clone(),
            reasoning_effort: signals.reasoning_effort.clone(),
            context_input_tokens: signals.context_input_tokens,
            context_window_tokens: signals.context_window_tokens,
            git_branch: signals.git_branch.clone(),
            thread_kind: signals.thread_kind.map(Swift),
            thread_nickname: signals.thread_nickname.clone(),
        }
    }

    pub(crate) fn signals(self) -> TranscriptSignals {
        TranscriptSignals {
            model_name: self.model_name,
            reasoning_effort: self.reasoning_effort,
            context_input_tokens: self.context_input_tokens,
            context_window_tokens: self.context_window_tokens,
            git_branch: self.git_branch,
            thread_kind: self.thread_kind.map(Into::into),
            thread_nickname: self.thread_nickname,
        }
    }
}

/// `SessionHistory.RememberedWait`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Wait {
    dialogs: Vec<Dialog>,
    #[serde(rename = "observedAt")]
    observed_at: f64,
    /// Swift always writes it; an older caller that leaves it out has asked no question.
    #[serde(rename = "codexQuestions", default)]
    codex_questions: BTreeMap<String, f64>,
}

impl Wait {
    pub(crate) fn of(wait: &RememberedWait) -> Option<Self> {
        Some(Self {
            dialogs: wait.dialogs.iter().map(Dialog::of).collect(),
            observed_at: file_seconds(wait.observed_at)?,
            codex_questions: wait
                .codex_questions
                .iter()
                .map(|(id, at)| Some((id.clone(), file_seconds(*at)?)))
                .collect::<Option<_>>()?,
        })
    }

    pub(crate) fn wait(self) -> Option<RememberedWait> {
        Some(RememberedWait {
            dialogs: self.dialogs.into_iter().map(Dialog::dialog).collect(),
            observed_at: moment(self.observed_at)?,
            codex_questions: self
                .codex_questions
                .into_iter()
                .map(|(id, at)| Some((id, moment(at)?)))
                .collect::<Option<_>>()?,
        })
    }
}

/// `SessionHistory.RememberedWaitEvidence`.
#[derive(Deserialize)]
pub(crate) struct Evidence {
    dialogs: Vec<DialogProof>,
    #[serde(rename = "newestInterruptionAt", default)]
    newest_interruption_at: Option<f64>,
    #[serde(rename = "openCodexQuestions")]
    open_codex_questions: BTreeSet<String>,
}

/// `SessionHistory.RememberedWaitEvidence.DialogEvidence`.
#[derive(Deserialize)]
struct DialogProof {
    dialog: Dialog,
    #[serde(rename = "callEndedAt", default)]
    call_ended_at: Option<f64>,
}

impl Evidence {
    pub(crate) fn evidence(self) -> Option<RememberedWaitEvidence> {
        Some(RememberedWaitEvidence {
            dialogs: self
                .dialogs
                .into_iter()
                .map(|proof| {
                    Some(DialogEvidence {
                        dialog: proof.dialog.dialog(),
                        call_ended_at: optional(proof.call_ended_at, moment).ok()?,
                    })
                })
                .collect::<Option<_>>()?,
            newest_interruption_at: optional(self.newest_interruption_at, moment).ok()?,
            open_codex_questions: self.open_codex_questions,
        })
    }
}

pub(crate) use crate::memory_files::clamped_moment as moment;

/// `convert` applied to a value that may be absent: `Unconverted` when the value is there and does
/// not convert, `Ok(None)` when there was nothing to convert.
pub(crate) fn optional<T, U>(
    value: Option<T>,
    convert: impl FnOnce(T) -> Option<U>,
) -> Result<Option<U>, Unconverted> {
    match value {
        Some(value) => convert(value).map(Some).ok_or(Unconverted),
        None => Ok(None),
    }
}

/// A value that is there and does not convert.
pub(crate) struct Unconverted;

/// Kept for the tests: a moment as the bridge writes it.
#[cfg(test)]
fn seconds(moment: crate::time::Moment) -> f64 {
    file_seconds(moment).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Moment;

    fn call(bridge: &mut EngineBridge, command: &Value) -> Value {
        serde_json::from_slice(&bridge.call(command.to_string().as_bytes()).unwrap()).unwrap()
    }

    fn start(session: &str, at: f64) -> Value {
        json!({ "op": "receive", "event": {
            "schemaVersion": 1, "source": "claude", "sessionID": session, "observedAt": at,
            "kind": "sessionStarted", "activityOutlivesTurn": false,
            "activityOutlivesItsCall": false, "startedAsCopy": false, "agentProcessID": 4242,
        }})
    }

    /// Two rows as the engine writes them: `s1` arrived first, `s2` second and later.
    fn two_rows() -> (Value, Value) {
        let mut bridge = EngineBridge::new();
        let first = call(&mut bridge, &start("s1", 800_000_000.0));
        let second = call(&mut bridge, &start("s2", 800_000_100.0));
        (
            first["result"]["change"]["row"].clone(),
            second["result"]["change"]["row"].clone(),
        )
    }

    fn read(question: &Value, bytes: &[u8]) -> Value {
        let answer = query_about(question.to_string().as_bytes(), bytes).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    /// A Codex call's output, the half-written line after it, and the bytes counted as they
    /// lie in the file: the half line is left for the next read.
    #[test]
    fn a_transcript_tail_answers_with_facts_in_swifts_form() {
        let line = concat!(
            r#"{"type":"response_item","timestamp":"2026-09-05T02:09:56Z","#,
            r#""payload":{"type":"function_call_output","call_id":"call_abc"}}"#,
            "\n"
        );
        let mut tail = line.as_bytes().to_vec();
        tail.extend_from_slice("{\"type\":\"résumé".as_bytes());
        tail.truncate(tail.len() - 1);
        let question =
            json!({ "op": "readTranscript", "source": "codex", "observedAt": 800_000_000.0 });
        let increment = &read(&question, &tail)["increment"];
        let expected = transcript_reader::read(
            line.as_bytes(),
            AgentSource::Codex,
            Moment::from_unix_seconds(0),
        )
        .unwrap()
        .facts;
        assert_eq!(
            increment["facts"],
            json!([Fact::of(&expected[0]).unwrap()]),
            "the reader's fact, with the label it gives the call"
        );
        assert_eq!(increment["facts"][0]["callReturned"]["at"], 810_266_996.0);
        assert_eq!(increment["consumedByteCount"], line.len());
        assert_eq!(increment["newestRecordAt"], 810_266_996.0);
        assert_eq!(increment["signals"]["modelName"], Value::Null);
        assert!(
            increment["signals"].get("modelName").is_some(),
            "written as null"
        );
    }

    #[test]
    fn a_tail_too_large_to_read_is_an_answer() {
        let tail = vec![b'\n'; transcript_reader::MAXIMUM_INCREMENT_BYTE_COUNT + 1];
        let question =
            json!({ "op": "readTranscript", "source": "claude", "observedAt": 800_000_000.0 });
        assert_eq!(
            read(&question, &tail),
            json!({ "incrementTooLarge": transcript_reader::MAXIMUM_INCREMENT_BYTE_COUNT + 1 })
        );
    }

    #[test]
    fn an_opening_answers_with_its_signals() {
        let opening = concat!(
            r#"{"type":"session_meta","payload":{"session_id":"s","thread_source":"subagent","#,
            r#""agent_nickname":"Ada","git":{"branch":"main"}}}"#,
            "\n"
        );
        let signals = read(
            &json!({ "op": "readOpening", "source": "codex" }),
            opening.as_bytes(),
        );
        assert_eq!(signals["gitBranch"], "main");
        assert_eq!(signals["threadKind"], "subagent");
        assert_eq!(signals["threadNickname"], "Ada");
    }

    /// Every case of fact crosses in the form the engine takes back: what Swift decodes from a
    /// read is what it sends with `applyFact`. The moment is one a double holds exactly; a
    /// millisecond one comes back up to a step earlier (`file_seconds`).
    #[test]
    fn every_case_of_fact_crosses_back() {
        let at = moment(810_266_996.5).unwrap();
        let id = || "call".to_owned();
        let facts = [
            TranscriptFact::CallReturned {
                activity_id: id(),
                at,
            },
            TranscriptFact::CallFailed {
                activity_id: id(),
                at,
            },
            TranscriptFact::WorkEnded {
                activity_id: id(),
                at,
            },
            TranscriptFact::CallStarted {
                activity_id: id(),
                kind: ActivityKind::Advisor,
                at,
            },
            TranscriptFact::CodexQuestionAsked {
                activity_id: id(),
                at,
            },
            TranscriptFact::CodexQuestionAnswered {
                activity_id: id(),
                at,
            },
            TranscriptFact::CodexTextSubmitted { at },
            TranscriptFact::TurnInterrupted { at },
            TranscriptFact::TurnRateLimited { at },
            TranscriptFact::TurnFailed { at },
        ];
        for fact in facts {
            let written = serde_json::to_vec(&Fact::of(&fact).unwrap()).unwrap();
            let back = serde_json::from_slice::<Fact>(&written).unwrap().fact();
            assert_eq!(back, Some(fact));
        }
    }

    fn ask(query: &Value) -> Value {
        serde_json::from_slice::<Value>(&super::query(query.to_string().as_bytes()).unwrap())
            .unwrap()["result"]
            .clone()
    }

    #[test]
    fn an_order_answers_with_each_rows_place_in_the_list_given() {
        let (first, second) = two_rows();
        let mut bridge = EngineBridge::new();
        let order = |mode: &str| {
            json!({ "op": "order", "sessions": [second, first], "mode": mode,
                "blocks": ["active", "inactive", "broken", "closed"], "now": 800_000_200.0 })
        };
        assert_eq!(
            call(&mut bridge, &order("arrival"))["result"],
            json!([1, 0])
        );
        assert_eq!(
            call(&mut bridge, &order("recentActivity"))["result"],
            json!([0, 1])
        );
        let answer = call(&mut bridge, &order("blocks"));
        assert_eq!(
            answer["changed"],
            json!([]),
            "ordering moves no row of the engine"
        );
        assert!(bridge.engine().snapshots().is_empty());
    }

    /// The order remembers when each session joined its group, so the object keeps it between
    /// commands: a session that speaks again without changing its block keeps its place, where
    /// a fresh order would lift it by its newer word.
    #[test]
    fn an_order_remembers_who_joined_a_group_first() {
        let (first, second) = two_rows();
        let order = |first: &Value| {
            json!({ "op": "order", "sessions": [first, second], "mode": "blocks",
                "blocks": ["active", "inactive", "broken", "closed"], "now": 800_000_400.0 })
        };
        let mut bridge = EngineBridge::new();
        assert_eq!(call(&mut bridge, &order(&first))["result"], json!([1, 0]));
        let mut spoke_again = first.clone();
        spoke_again["lastObservedAt"] = json!(800_000_300.0);
        assert_eq!(
            call(&mut bridge, &order(&spoke_again))["result"],
            json!([1, 0]),
            "still in the block it joined first"
        );
        assert_eq!(
            call(&mut EngineBridge::new(), &order(&spoke_again))["result"],
            json!([0, 1]),
            "a fresh order places it by its newer word"
        );
    }

    #[test]
    fn an_order_in_a_mode_it_does_not_know_answers_nothing() {
        let (first, _) = two_rows();
        let mut bridge = EngineBridge::new();
        let order = json!({ "op": "order", "sessions": [first], "mode": "sideways",
            "blocks": [], "now": 800_000_200.0 });
        assert!(bridge.call(order.to_string().as_bytes()).is_none());
    }

    /// A table in Swift's form: the agent of `s1` and a shell it runs, sampled at `at`.
    fn sampled(at: f64, agent_time: f64, footprint: u64) -> Value {
        let process = |id: i32, parent: i32, name: &str, time: f64| {
            json!({ "processID": id, "parentProcessID": parent, "startedAt": null, "name": name,
                "footprint": footprint, "resident": 0, "cpuTime": time,
                "finishedChildrenCPUTime": 0.0, "markers": [], "workingDirectory": null })
        };
        json!({ "sampledAt": at, "hosts": [], "applications": [], "agentWatch": null,
            "machine": null, "processor": null, "processes": [
                process(4242, 1, "claude", agent_time),
                process(4300, 4242, "zsh", 0.0),
            ] })
    }

    fn resource_report(table: &Value, sessions: &[Value], previous: &Value) -> Value {
        ask(
            &json!({ "op": "resourceReport", "table": table, "sessions": sessions,
            "previous": previous }),
        )
    }

    /// The parts of a session come as a list, and the load of the next report is counted
    /// from what the first one handed back as `previous`.
    #[test]
    fn a_resource_report_counts_its_load_from_the_one_handed_back() {
        let (first, _) = two_rows();
        let before = resource_report(
            &sampled(800_000_200.0, 1.0, 10),
            std::slice::from_ref(&first),
            &Value::Null,
        );
        let session = &before["report"]["sessions"][0];
        assert_eq!(session["sessionID"], "claude:s1");
        assert_eq!(
            session["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|share| share["part"]["kind"].clone())
                .collect::<Vec<_>>(),
            [json!("agent"), json!("commands")]
        );
        assert_eq!(session["total"]["footprint"], 20);
        assert_eq!(session["cpuLoad"], Value::Null, "no report before it");
        assert!(
            before["report"].get("basis").is_none(),
            "the basis is not shown"
        );

        let after = resource_report(
            &sampled(800_000_205.0, 3.0, 10),
            &[first],
            &before["previous"],
        );
        let load = after["report"]["sessions"][0]["cpuLoad"].as_f64().unwrap();
        assert!((load - 0.4).abs() < 1e-9, "{load}");
    }

    /// A count at its end crosses as it is: `UInt64.max` is a number JSON holds exactly.
    #[test]
    fn a_footprint_at_the_end_of_its_count_crosses_whole() {
        let (first, _) = two_rows();
        let report = resource_report(
            &sampled(800_000_200.0, 1.0, u64::MAX),
            &[first],
            &Value::Null,
        );
        assert_eq!(
            report["report"]["sessions"][0]["parts"][0]["usage"]["footprint"],
            u64::MAX
        );
        assert_eq!(
            report["report"]["sessions"][0]["total"]["footprint"],
            u64::MAX
        );
    }

    #[test]
    fn a_previous_report_that_does_not_read_is_no_answer() {
        let (first, _) = two_rows();
        let question = json!({ "op": "resourceReport", "table": sampled(800_000_200.0, 1.0, 10),
            "sessions": [first], "previous": "{" });
        assert!(super::query(question.to_string().as_bytes()).is_none());
    }

    #[test]
    fn two_rows_with_one_identifier_keep_two_places() {
        let (first, _) = two_rows();
        let mut bridge = EngineBridge::new();
        let order = json!({ "op": "order", "sessions": [first, first], "mode": "arrival",
            "blocks": [], "now": 800_000_200.0 });
        assert_eq!(call(&mut bridge, &order)["result"], json!([0, 1]));
    }

    #[test]
    fn a_query_names_the_block_a_session_is_in() {
        let (first, _) = two_rows();
        assert_eq!(
            ask(&json!({ "op": "block", "session": first, "now": 800_000_001.0 })),
            "active"
        );
    }

    #[test]
    fn a_query_holds_the_places_a_shown_list_gave() {
        let (first, second) = two_rows();
        let held = ask(
            &json!({ "op": "holdingPlaces", "shownIDs": ["claude:s2", "claude:s1"],
            "ordered": [first, second] }),
        );
        assert_eq!(held, json!([1, 0]));
        assert!(super::query(b"{\"op\": \"sideways\"}").is_none());
    }

    #[test]
    fn an_event_answers_with_its_row_and_the_row_as_changed() {
        let mut bridge = EngineBridge::new();
        let answer = call(&mut bridge, &start("s1", 800_000_000.123_456_7));
        let row = &answer["result"]["change"]["row"];
        assert_eq!(row["id"], "claude:s1");
        assert_eq!(row["lastObservedAt"], 800_000_000.123_456_7);
        assert_eq!(answer["changed"].as_array().unwrap().len(), 1);
        assert_eq!(answer["removed"], json!([]));
        assert_eq!(bridge.engine().snapshots().len(), 1);
    }

    #[test]
    fn a_command_that_changes_nothing_reports_no_rows() {
        let mut bridge = EngineBridge::new();
        call(&mut bridge, &start("s1", 800_000_000.0));
        let answer = call(
            &mut bridge,
            &json!({ "op": "wasDismissed", "id": "claude:s1" }),
        );
        assert_eq!(answer["result"], false);
        assert_eq!(answer["changed"], json!([]));
    }

    #[test]
    fn a_removed_row_is_named_as_removed() {
        let mut bridge = EngineBridge::new();
        call(&mut bridge, &start("s1", 800_000_000.0));
        let answer = call(
            &mut bridge,
            &json!({ "op": "removeSession", "id": "claude:s1" }),
        );
        assert_eq!(answer["result"]["id"], "claude:s1");
        assert_eq!(answer["removed"], json!(["claude:s1"]));
    }

    #[test]
    fn a_command_it_cannot_read_leaves_the_engine_as_it_was() {
        let mut bridge = EngineBridge::new();
        call(&mut bridge, &start("s1", 800_000_000.0));
        let before = bridge.engine().snapshots().clone();
        assert!(
            bridge
                .call(br#"{"op":"markObserved","id":"claude:s1"}"#)
                .is_none()
        );
        assert!(bridge.call(br#"{"op":"nothing"}"#).is_none());
        let negative =
            json!({ "op": "removeExpiredClosedSessions", "now": 800_000_100.0, "retention": -1.0 });
        assert!(bridge.call(negative.to_string().as_bytes()).is_none());
        assert_eq!(bridge.engine().snapshots(), &before);
    }

    #[test]
    fn an_old_schema_is_refused_by_its_version() {
        let mut bridge = EngineBridge::new();
        let mut event = start("s1", 800_000_000.0);
        event["event"]["schemaVersion"] = json!(9);
        let answer = call(&mut bridge, &event);
        assert_eq!(answer["result"], json!({ "unsupportedSchemaVersion": 9 }));
    }

    #[test]
    fn usage_limits_come_back_when_they_change() {
        let mut bridge = EngineBridge::new();
        let limits = json!({ "op": "mergeUsageLimits", "limits": {
            "source": "claude", "fiveHour": { "usedPercentage": 12.5, "resetsAt": 800_003_600.0 },
            "observedAt": 800_000_000.0,
        }});
        let answer = call(&mut bridge, &limits);
        assert_eq!(answer["result"], true);
        assert_eq!(answer["usageLimits"][0]["fiveHour"]["usedPercentage"], 12.5);
        let again = call(&mut bridge, &limits);
        assert!(again.get("usageLimits").is_none());
    }

    #[test]
    fn a_moment_past_the_range_is_taken_as_its_end() {
        let last = moment(1.0e12).unwrap();
        assert_eq!(
            moment(-1.0e12).map(Moment::unix_nanoseconds),
            Some(-last.unix_nanoseconds())
        );
        assert_eq!(moment(f64::NAN), None);
        let mut bridge = EngineBridge::new();
        let far = json!({ "op": "mergeUsageLimits", "limits": {
            "source": "codex", "fiveHour": { "usedPercentage": 1.0, "resetsAt": 1.0e10 },
            "sevenDay": { "usedPercentage": 2.0 }, "observedAt": 800_000_000.0,
        }});
        let answer = call(&mut bridge, &far);
        assert_eq!(answer["result"], true);
        assert_eq!(
            answer["usageLimits"][0]["fiveHour"]["resetsAt"],
            seconds(last)
        );
        assert_eq!(answer["usageLimits"][0]["sevenDay"]["usedPercentage"], 2.0);
    }

    #[test]
    fn every_row_and_the_limits_come_back_for_an_app_that_lost_its_copy() {
        let mut bridge = EngineBridge::new();
        call(&mut bridge, &start("s1", 800_000_000.0));
        let answer = call(&mut bridge, &json!({ "op": "snapshots" }));
        assert_eq!(answer["result"]["rows"][0]["id"], "claude:s1");
        assert_eq!(answer["result"]["usageLimits"], json!([]));
        assert_eq!(answer["result"]["agentProcesses"], json!([]));
        assert_eq!(answer["changed"], json!([]));
    }

    #[test]
    fn a_moment_crosses_back_as_the_same_number() {
        for at in [800_000_000.123_456_7, 1.0e-3, 812_345_678.999_999_9] {
            assert_eq!(seconds(moment(at).unwrap()).to_bits(), at.to_bits());
        }
    }

    /// An event as Swift encodes it, with every field Swift always writes.
    fn swift_event(changes: &Value) -> Value {
        let mut event = json!({
            "schemaVersion": 1, "source": "codex", "sessionID": "id_session",
            "observedAt": 800_000_000.0, "kind": "activityStarted",
            "activityOutlivesTurn": false, "activityOutlivesItsCall": false, "startedAsCopy": false,
        });
        for (key, value) in changes.as_object().unwrap() {
            event[key] = value.clone();
        }
        event
    }

    #[test]
    fn the_event_log_answers_with_its_line_entry_and_bounds() {
        let event = swift_event(&json!({
            "activityKind": "backgroundTask", "activityID": "call_1", "agentID": "id_agent",
        }));
        assert_eq!(
            ask(&json!({ "op": "eventLine", "event": event })),
            json!("Codex · id_session · activityStarted backgroundTask · call_1 · from id_agent")
        );
        assert_eq!(
            ask(&json!({ "op": "logEntry", "time": "09:41:05", "message": "a\r\nb" })),
            json!("09:41:05  a  b")
        );
        let long = "é".repeat(600);
        assert_eq!(
            ask(&json!({ "op": "boundedEntries", "entries": ["x\ny", long, ""] })),
            json!(["x y", crate::event_log::bounded_entry(&long), ""])
        );
    }

    /// An event of a kind the core does not spell is refused, not described as something else.
    #[test]
    fn an_event_line_refuses_a_kind_the_core_does_not_know() {
        let event = swift_event(&json!({ "kind": "somethingNew" }));
        let question = json!({ "op": "eventLine", "event": event });
        assert!(super::query(question.to_string().as_bytes()).is_none());
    }

    /// A cut tail drops its first line; the answer says the file is to be written again.
    #[test]
    fn stored_entries_answer_with_the_lines_and_whether_to_rewrite() {
        let question = json!({ "op": "storedEntries", "cut": true });
        assert_eq!(
            read(&question, b"tail of a line\none\ntwo\n"),
            json!({ "entries": ["one", "two"], "needsRewrite": true })
        );
        assert_eq!(
            read(&question, b""),
            json!({ "entries": [], "needsRewrite": true }),
            "a cut tail with nothing in it"
        );
        assert_eq!(
            read(&question, b"no line feed"),
            json!({ "entries": [], "needsRewrite": true }),
            "a cut tail that never reaches the end of its first line"
        );
        let question = json!({ "op": "storedEntries", "cut": false });
        assert_eq!(
            read(&question, b"one\n\xff\n"),
            json!({ "entries": ["one", "\u{FFFD}"], "needsRewrite": false })
        );
    }

    fn note(note: &Value) -> Value {
        ask(&json!({ "op": "sessionNote", "note": note }))
    }

    /// The fixture's sessions as the app sends them: the list and each search come back as
    /// Swift's `WaitingChatsModel` gave them.
    #[test]
    fn the_waiting_chats_answer_as_the_fixture_recorded() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Fixtures/WaitingChats/list.json");
        let recording: Value =
            serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON");
        let sessions = recording["sessions"].clone();
        assert_eq!(
            ask(&json!({ "op": "waitingRows", "sessions": sessions })),
            recording["rows"]
        );
        let by_id = |id: &Value| {
            sessions
                .as_array()
                .expect("sessions")
                .iter()
                .find(|session| session["id"] == *id)
                .expect("the entry's session")
                .clone()
        };
        let entries: Vec<Value> = recording["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|entry| json!({ "session": by_id(&entry["id"]), "copy": entry["copy"] }))
            .collect();
        for search in recording["searches"].as_array().expect("searches") {
            assert_eq!(
                ask(&json!({ "op": "waitingSearch", "sessions": sessions,
                    "search": search["search"], "entries": entries })),
                search["ids"],
                "{}",
                search["search"]
            );
        }
        // A session the core cannot read refuses the whole list rather than leave a chat out.
        let unreadable = json!({ "op": "waitingRows", "sessions": [{ "id": 1 }] });
        assert!(super::query(unreadable.to_string().as_bytes()).is_none());
    }

    /// Claude's limits come back, or `null` when the file holds none to trust. What else the file
    /// holds may be nested deeper than this parser reads.
    #[test]
    fn a_claude_config_file_answers_its_limits() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let file = format!(
            r#"{{"projects": {deep}, "oauthAccount": {{"accountUuid": "a"}}, "cachedUsageUtilization": {{
            "fetchedAtMs": 1795210525765, "accountUuid": "a",
            "utilization": {{"five_hour": {{"utilization": 18}}}}}}}}"#
        );
        let read = |bytes: &[u8], now: f64| {
            let question = json!({ "op": "readClaudeUsage", "now": now });
            let answer = super::query_about(question.to_string().as_bytes(), bytes).unwrap();
            serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
        };
        // 2001's count: the fetch, two minutes on.
        let fetched = 1_795_210_525.765 - 978_307_200.0;
        let found = read(file.as_bytes(), fetched + 120.0);
        assert_eq!(found["limits"]["source"], json!("claude"));
        assert_eq!(found["limits"]["fiveHour"]["usedPercentage"], json!(18.0));
        assert_eq!(found["isWhole"], json!(true));
        // A whole file with nothing to trust is not read again until it changes; a file caught in
        // the middle of a write is.
        assert_eq!(
            read(file.as_bytes(), fetched + 7_200.0),
            json!({ "limits": null, "isWhole": true })
        );
        assert_eq!(
            read(b"{\"cut\": ", fetched),
            json!({ "limits": null, "isWhole": false })
        );
    }

    /// `Fixtures/SupervisorRules/rules.json`, recorded on the Mac: each question
    /// as the app sends it, and the answer it got.
    #[test]
    fn every_supervisor_rule_answers_as_swift_did() {
        let fixture = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../Fixtures/SupervisorRules/rules.json"
        ))
        .expect("the fixture");
        let cases: Vec<Value> = serde_json::from_str(&fixture).expect("JSON");
        assert!(!cases.is_empty());
        for case in &cases {
            let answer = ask(&json!({ "op": "supervisorRule", "rule": case["rule"] }));
            assert_eq!(answer, case["answer"], "{}", case["name"]);
        }
        for refused in [
            json!({ "op": "supervisorRule", "rule": { "rule": "hasMaintenanceWork",
                "phases": ["napping"], "keepClosedFor": null } }),
            json!({ "op": "supervisorRule", "rule": { "rule": "claudeIsWorking",
                "sessions": [{ "id": 1 }] } }),
            json!({ "op": "supervisorRule", "rule": { "rule": "isHostAlive",
                "session": cases.iter().find(|c| c["rule"]["rule"] == "isHostAlive")
                    .expect("a liveness case")["rule"]["session"],
                "startedAt": "soon", "desktopAppRunning": null } }),
            // A number no process has is refused, never read as some other one.
            json!({ "op": "supervisorRule", "rule": { "rule": "mayTerminate",
                "processID": 2_147_483_648_i64, "ownProcessID": 100 } }),
            json!({ "op": "supervisorRule", "rule": { "rule": "mayTerminate",
                "processID": 7220.5, "ownProcessID": 100 } }),
        ] {
            assert!(
                super::query(refused.to_string().as_bytes()).is_none(),
                "{refused}"
            );
        }
    }

    /// `Fixtures/Tooling/rules.json`, recorded on the Mac: each question about the
    /// Tooling page as the app sends it, and the answer it got.
    #[test]
    fn every_tooling_rule_answers_as_swift_did() {
        let fixture = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../Fixtures/Tooling/rules.json"
        ))
        .expect("the fixture");
        let cases: Vec<Value> = serde_json::from_str(&fixture).expect("JSON");
        assert!(!cases.is_empty());
        for case in &cases {
            let answer = ask(&json!({ "op": "toolingRule", "rule": case["rule"] }));
            assert_eq!(answer, case["answer"], "{}", case["name"]);
        }
        let sections = cases
            .iter()
            .find(|c| c["rule"]["rule"] == "agentSections")
            .expect("a sections case");
        let mut no_codex = sections["rule"].clone();
        no_codex["defaultFolders"]
            .as_object_mut()
            .expect("the default folders")
            .remove("codex");
        let mut unknown_agent = sections["rule"].clone();
        unknown_agent["folders"]["gemini"] = json!([]);
        let mut unknown_default = sections["rule"].clone();
        unknown_default["defaultFolders"]["gemini"] =
            sections["rule"]["defaultFolders"]["codex"].clone();
        for refused in [
            no_codex,
            unknown_agent,
            unknown_default,
            json!({ "rule": "hookStateText", "state": { "kind": "broken" } }),
            json!({ "rule": "complaint", "states": [{ "kind": "stale" }] }),
            json!({ "rule": "hooksInstalledMessage", "agent": "gemini", "folder": null }),
        ] {
            let question = json!({ "op": "toolingRule", "rule": refused });
            assert!(
                super::query(question.to_string().as_bytes()).is_none(),
                "{question}"
            );
        }
    }

    /// Whether two JSON values are equal, numbers by their value: Swift writes `4.0` as `4`.
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
            }
            _ => a == b,
        }
    }

    /// `Fixtures/Windows/rules.json`, recorded on the Mac: each window rule on the
    /// boundaries it turns on, as the app asks it.
    #[test]
    fn every_window_rule_answers_as_swift_did() {
        let fixture = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../Fixtures/Windows/rules.json"
        ))
        .expect("the fixture");
        let cases: Vec<Value> = serde_json::from_str(&fixture).expect("JSON");
        assert!(cases.len() > 100);
        for case in &cases {
            let answer = ask(&json!({ "op": "windowRule", "rule": case["rule"] }));
            assert!(
                same(&answer, &case["answer"]),
                "{}: {answer} against {}",
                case["name"],
                case["answer"]
            );
        }
        let rect = json!({ "x": 0, "y": 0, "width": 340, "height": 84 });
        for refused in [
            json!({ "rule": "highlightRects", "edge": "middle", "bounds": rect, "depth": 13,
                "cornerRun": 26 }),
            json!({ "rule": "resizedFrame", "initial": rect, "edge": "Left",
                "delta": { "x": 0, "y": 0 }, "minimum": { "width": 200, "height": 84 } }),
            json!({ "rule": "beaconScreens", "waitingCount": 1, "enabled": true, "scope": "always" }),
            json!({ "rule": "beaconScreens", "waitingCount": -1, "enabled": true,
                "scope": "allModes" }),
            json!({ "rule": "zone", "point": { "x": 1 }, "bounds": rect }),
        ] {
            let question = json!({ "op": "windowRule", "rule": refused });
            assert!(
                super::query(question.to_string().as_bytes()).is_none(),
                "{question}"
            );
        }
    }

    /// `Fixtures/Tooling/guide.json`, recorded on the Mac: every place the setup guide
    /// can stand, beside readings that move it and ones that do not, with every move.
    #[test]
    fn every_move_of_the_guide_answers_as_swift_did() {
        let fixture = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../Fixtures/Tooling/guide.json"
        ))
        .expect("the fixture");
        let cases: Vec<Value> = serde_json::from_str(&fixture).expect("JSON");
        assert!(!cases.is_empty());
        for case in &cases {
            let answer = ask(&json!({ "op": "toolingRule", "rule": case["rule"] }));
            assert_eq!(answer, case["answer"], "{}", case["name"]);
        }
        let rule = &cases[0]["rule"];
        let mut no_agent = rule.clone();
        no_agent["journey"] = json!({ "step": "verify", "agent": null });
        let mut no_step = rule.clone();
        no_step["journey"] = json!({ "step": "done", "agent": "claude" });
        let mut no_move = rule.clone();
        no_move["action"] = json!({ "kind": "choose", "agent": "gemini" });
        for refused in [no_agent, no_step, no_move] {
            let question = json!({ "op": "toolingRule", "rule": refused });
            assert!(
                super::query(question.to_string().as_bytes()).is_none(),
                "{question}"
            );
        }
    }

    /// `Fixtures/Tooling/heard.json`, recorded on the Mac: a file read, then each
    /// change with what the store held after it and whether it wrote, and each question's answer.
    #[test]
    fn every_heard_step_answers_as_swift_did() {
        fn seconds(document: &Value) -> BTreeMap<String, f64> {
            serde_json::from_value(document["heard"].clone()).expect("seconds by key")
        }
        let fixture = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../Fixtures/Tooling/heard.json"
        ))
        .expect("the fixture");
        let scenarios: Vec<Value> = serde_json::from_str(&fixture).expect("JSON");
        assert!(!scenarios.is_empty());
        for scenario in &scenarios {
            let name = &scenario["name"];
            let bytes = scenario["file"].as_str().unwrap_or_default().as_bytes();
            let read =
                super::query_about(br#"{"op":"readAgentsHeard"}"#, bytes).expect("a reading");
            let mut held = serde_json::from_slice::<Value>(&read).expect("JSON")["result"].clone();
            assert_eq!(seconds(&held), seconds(&scenario["read"]), "{name}");
            assert_eq!(held["installed"], scenario["read"]["installed"], "{name}");
            for step in scenario["steps"].as_array().expect("steps") {
                let answer = ask(&json!({ "op": "agentsHeard", "document": held,
                    "change": step["change"] }));
                let recorded = &step["answer"];
                if recorded.is_object() {
                    assert_eq!(answer["write"], recorded["write"], "{name}: {step}");
                    let document = &recorded["document"];
                    assert_eq!(
                        seconds(&answer["document"]),
                        seconds(document),
                        "{name}: {step}"
                    );
                    assert_eq!(
                        answer["document"]["installed"], document["installed"],
                        "{name}"
                    );
                    assert!(answer["file"].is_string(), "{name}: the bytes to write");
                    held = answer["document"].clone();
                } else {
                    assert_eq!(&answer, recorded, "{name}: {step}");
                }
            }
        }
        let held = json!({ "heard": {}, "installed": [] });
        for (document, change) in [
            (
                json!({ "heard": {} }),
                json!({ "kind": "hasHeard", "agent": "claude" }),
            ),
            (
                held.clone(),
                json!({ "kind": "hasHeard", "agent": "gemini" }),
            ),
            (
                held.clone(),
                json!({ "kind": "recordInstall", "agent": "codex", "label": "work" }),
            ),
            (
                held,
                json!({ "kind": "record", "agent": "codex", "label": null, "at": "soon" }),
            ),
        ] {
            let question = json!({ "op": "agentsHeard", "document": document, "change": change });
            assert!(
                super::query(question.to_string().as_bytes()).is_none(),
                "{question}"
            );
        }
    }

    /// `Fixtures/Click/reach.json`, recorded on the Mac: what a click would do, whether
    /// the question to end an agent holds, and the yes — each question in order, the lines the rule
    /// writes and its answer. What the app then did about a yes is the shell's, not checked here.
    #[test]
    fn every_reach_and_end_asks_for_the_steps_swift_took_in_order() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Fixtures/Click/reach.json");
        let recording: Value =
            serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON");
        let scenarios = recording.as_array().expect("scenarios");
        assert!(!scenarios.is_empty());
        for scenario in scenarios {
            let name = &scenario["name"];
            let (op, key) = match scenario["rule"].as_str() {
                Some("reach") => ("reach", "reach"),
                Some("holds") => ("endAgentQuestionHolds", "holds"),
                Some("endAgent") => ("endAgent", "ending"),
                other => panic!("{name}: no rule {other:?}"),
            };
            let taken = scenario["steps"].as_array().expect("steps");
            let mut steps: Vec<Value> = Vec::new();
            loop {
                let answer = ask(&json!({ "op": op, "id": scenario["id"],
                    "session": scenario["session"], "steps": steps }));
                let Some(question) = answer.get("ask") else {
                    assert_eq!(steps.len(), taken.len(), "{name}");
                    assert_eq!(answer[key], scenario["answer"], "{name}");
                    assert_eq!(answer["notes"], scenario["notes"], "{name}");
                    break;
                };
                let step = taken
                    .get(steps.len())
                    .unwrap_or_else(|| panic!("{name}: asked past the steps: {question}"));
                assert_eq!(question["kind"], step["kind"], "{name}");
                assert_eq!(question.get("processID"), step.get("processID"), "{name}");
                steps.push(step.clone());
            }
        }
        // A step that answers another question refuses, as for a click.
        let row = &scenarios[0];
        assert!(
            super::query(
                json!({ "op": "reach", "session": row["session"],
                    "steps": [{ "kind": "startedAt", "processID": 1, "at": null }] })
                .to_string()
                .as_bytes()
            )
            .is_none()
        );
    }

    #[test]
    fn every_click_asks_for_the_steps_swift_took_in_order() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Fixtures/Click/clicks.json");
        let recording: Value =
            serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON");
        for scenario in recording.as_array().expect("scenarios") {
            let op = if scenario["place"] == "row" {
                "click"
            } else {
                "menuClick"
            };
            let taken = scenario["steps"].as_array().expect("steps");
            let mut steps: Vec<Value> = Vec::new();
            loop {
                let answer =
                    ask(&json!({ "op": op, "session": scenario["session"], "steps": steps }));
                let Some(question) = answer.get("ask") else {
                    assert_eq!(steps.len(), taken.len(), "{}", scenario["name"]);
                    assert_eq!(answer["click"], scenario["click"], "{}", scenario["name"]);
                    assert_eq!(answer["notes"], scenario["notes"], "{}", scenario["name"]);
                    break;
                };
                let step = taken.get(steps.len()).unwrap_or_else(|| {
                    panic!("{}: asked past the steps: {question}", scenario["name"])
                });
                assert_eq!(question["kind"], step["kind"], "{}", scenario["name"]);
                assert_eq!(
                    question.get("processID"),
                    step.get("processID"),
                    "{}",
                    scenario["name"]
                );
                steps.push(step.clone());
            }
        }
        // A step that answers another question, and a step never asked for, refuse.
        let session = &recording[0]["session"];
        let process_id = &recording[0]["steps"][0]["processID"];
        let refused = [
            json!({ "op": "click", "session": session,
                "steps": [{ "kind": "focusHost", "raised": true, "tab": { "kind": "asked" } }] }),
            json!({ "op": "click", "session": session, "steps": [
                { "kind": "terminalState", "processID": process_id, "state": "attached" },
                { "kind": "focusHost", "raised": true, "tab": { "kind": "asked" } },
                { "kind": "tabIsGoneWithTerminalKept", "gone": true }] }),
            // Another process's answer.
            json!({ "op": "click", "session": session, "steps": [
                { "kind": "terminalState", "processID": 1, "state": "attached" }] }),
            // A state this version does not know, and missing words with no words.
            json!({ "op": "click", "session": session, "steps": [
                { "kind": "terminalState", "processID": process_id, "state": "borrowed" }] }),
            json!({ "op": "click", "session": session, "steps": [
                { "kind": "terminalState", "processID": process_id, "state": "attached" },
                { "kind": "focusHost", "raised": false, "tab": { "kind": "missing" } }] }),
            // A marked row it cannot read.
            json!({ "op": "click", "session": session, "steps": [
                { "kind": "terminalState", "processID": process_id, "state": "lost" },
                { "kind": "markTerminalClosed", "session": { "id": 1 } }] }),
        ];
        for question in refused {
            assert!(
                super::query(question.to_string().as_bytes()).is_none(),
                "{question}"
            );
        }
    }

    #[test]
    fn the_catalog_answers_as_the_fixture_recorded() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Fixtures/Catalog/catalog.json");
        let recording: Value =
            serde_json::from_slice(&std::fs::read(path).expect("the fixture")).expect("JSON");
        let sessions = recording["sessions"].as_array().expect("sessions");
        let entries: Vec<Value> = recording["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|entry| {
                let session = sessions
                    .iter()
                    .find(|session| session["id"] == entry["id"])
                    .expect("the entry's session");
                json!({ "session": session, "copy": entry["copy"] })
            })
            .collect();
        for case in recording["visible"].as_array().expect("visible") {
            assert_eq!(
                ask(
                    &json!({ "op": "catalogVisible", "entries": entries, "scope": case["scope"],
                    "filter": case["filter"], "search": case["search"], "now": recording["now"] })
                )
                .as_array()
                .expect("rows")
                .iter()
                .map(|row| row["id"].clone())
                .collect::<Value>(),
                case["ids"],
                "{case}"
            );
        }
        for case in recording["destinations"].as_array().expect("destinations") {
            assert_eq!(
                ask(&json!({ "op": "watchDestination", "link": case["link"],
                    "development": case["development"] })),
                json!({ "destination": case["destination"] }),
                "{case}"
            );
        }
        let update = ask(
            &json!({ "op": "catalogRule", "rule": { "rule": "update", "previous": [],
            "sessions": sessions, "sourceChanged": false, "refresh": false } }),
        );
        assert_eq!(update["candidates"], recording["candidates"]);
        assert_eq!(update["profileSessions"], recording["profileSessions"]);
        assert_eq!(update["reread"], true);
        // The same chats again need no reading of the disk.
        let kept: Vec<&Value> = sessions
            .iter()
            .filter(|session| {
                recording["candidates"]
                    .as_array()
                    .expect("candidates")
                    .contains(&session["id"])
            })
            .collect();
        let mut kept = kept;
        kept.sort_by_key(|session| session["id"].as_str());
        let again = |previous: &[&Value], source_changed: bool, refresh: bool| {
            ask(
                &json!({ "op": "catalogRule", "rule": { "rule": "update", "previous": previous,
                "sessions": sessions, "sourceChanged": source_changed, "refresh": refresh } }),
            )["reread"]
                .clone()
        };
        assert_eq!(again(&kept, false, false), false);
        assert_eq!(again(&kept, true, false), true);
        assert_eq!(again(&kept, false, true), true);
        let copy = |common: &str, project: &str| json!({ "commonDirectory": common, "root": project, "project": project });
        assert_eq!(
            ask(
                &json!({ "op": "catalogRule", "rule": { "rule": "sidebar", "copies": [
                copy("/w/b/.git", "/w/b"), null, copy("/w/a/.git", "/w/a"),
                copy("/w/b/.git", "/w/b") ] } })
            ),
            json!({ "projects": ["/w/a/.git", "/w/b/.git"], "hasUnknown": true })
        );
        // A filter this version does not name, and an entry it cannot read, refuse.
        for refused in [
            json!({ "op": "catalogVisible", "entries": [], "scope": { "kind": "recent" },
                "filter": "Everything", "search": "", "now": 0.0 }),
            json!({ "op": "catalogVisible", "entries": [{ "session": { "id": 1 } }],
                "scope": { "kind": "recent" }, "filter": "All", "search": "", "now": 0.0 }),
        ] {
            assert!(
                super::query(refused.to_string().as_bytes()).is_none(),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_desktop_link_answers_with_the_link_or_null() {
        assert_eq!(
            ask(
                &json!({ "op": "desktopLink", "link": { "client": "claude", "desktopSessionID": "local_a1" } })
            ),
            json!({ "link": "claude://code/continue?session=local_a1" })
        );
        assert_eq!(
            ask(
                &json!({ "op": "desktopLink", "link": { "client": "claude", "desktopSessionID": "local_a b" } })
            ),
            json!({ "link": null })
        );
        let thread = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b";
        let label = crate::capture::label_for_raw_identifier(thread);
        assert_eq!(
            ask(&json!({ "op": "desktopLink",
                "link": { "client": "codex", "stem": format!("rollout-{thread}"), "sessionLabel": label } })),
            json!({ "link": format!("codex://threads/{thread}") })
        );
        assert_eq!(
            ask(&json!({ "op": "desktopLink",
                "link": { "client": "codex", "stem": format!("rollout-{thread}"), "sessionLabel": "id_other" } })),
            json!({ "link": null })
        );
    }

    #[test]
    fn a_session_note_answers_with_the_line_supervisor_log_writes() {
        assert_eq!(
            ask(&json!({ "op": "sessionLabel", "id": "codex:019a" })),
            json!("Codex · codex:019a")
        );
        assert_eq!(
            note(&json!({ "kind": "desktopAppClosed", "source": "codex", "sessions": 3 })),
            json!("Codex · desktop app closed 3 session(s)")
        );
        assert_eq!(
            note(&json!({ "kind": "noSignal", "id": "claude:9f2c" })),
            json!("Claude · claude:9f2c · no signal")
        );
        assert_eq!(
            note(&json!({ "kind": "refused", "source": "codex",
                "refusal": { "kind": "unsupportedEvent", "source": "claude", "name": "bell\u{7}" } })),
            json!("Codex · refused claude sent \"bell\", which this app does not handle")
        );
        assert_eq!(
            note(
                &json!({ "kind": "refused", "source": "claude", "refusal": { "kind": "somethingElse" } })
            ),
            json!("Claude · refused an event this app could not read")
        );
    }

    /// A kind the core does not spell is refused, not told as another one.
    #[test]
    fn a_session_note_refuses_a_kind_it_does_not_know() {
        let question = json!({ "op": "sessionNote", "note": {
            "kind": "somethingNew", "id": "claude:9f2c" } });
        assert!(super::query(question.to_string().as_bytes()).is_none());
    }
}
