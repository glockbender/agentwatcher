//! What a click on a session's row can do, and the other decisions the app makes about live
//! sessions outside the engine: whether the sweep is worth running, whether Claude is working,
//! which process a row is watched by and whether it is still the agent, which session a live
//! process runs, and which of an agent's folders an event came from.
//!
//! Every fact about a process — when it started, whether it lost its terminal, which processes
//! hold the terminal — is the caller's to find, and it is asked for in the order the rule asks:
//! the start time is asked again after the terminal, and that second answer is part of the rule.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::agent_folders::folder_label;
use crate::agents_heard::HeardFolder;
use crate::freshness::tracks_freshness;
use crate::process::{DiscoveredAgentProcess, RememberedAgentProcess};
use crate::session::{SessionPhase, SessionSnapshot};
use crate::text::sanitized_folder_label;
use crate::time::Moment;
use crate::widget_settings::ClosedSessionRetention;
use crate::wire::{AgentSource, HookIngressRequest, SessionClientKind};

/// How a click ends an agent: one its closed terminal left behind, two ways because a terminal
/// is closed two ways (ADR-0013), or a headless run (ADR-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEnding {
    /// The system took the terminal away and the agent hangs waiting for it to take its last
    /// output. Discarding that output through this device lets it exit.
    DiscardOutput { device_path: String },
    /// The terminal app closed the tab and kept the terminal, and the agent runs on in it. The
    /// hang-up the closed tab never sent ends it and the shell it was started from, the agent
    /// first.
    HangUp { process_ids: Vec<i32> },
    /// A headless run, asked to stop.
    Terminate { process_id: i32 },
}

/// Whether a click on a session's row has anything to bring forward.
///
/// Optional where it is passed, and `None` is not `Nowhere`: one means nobody asked, the other
/// means somebody asked and the answer was no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionReach {
    /// An application holds the session, and a click raises it.
    AnApplication,
    /// Nothing does — the host has quit, or the session never had a window of its own.
    Nowhere,
    /// The session's terminal was closed and its agent stayed behind, and a click ends the
    /// agent this way — `None` when nothing here can, and then the click has nothing to do.
    ClosedTerminal(Option<AgentEnding>),
    /// The session is a headless run: no window, and a click offers to end the run this way —
    /// `None` when nothing here can, because its process is unknown or no longer the run's.
    HeadlessRun(Option<AgentEnding>),
}

/// What a click on a session's row came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionClick {
    /// A window came forward.
    Raised,
    /// Nothing did, and the log says why.
    NothingRaised,
    /// The session is broken or a headless run, and ending its agent this way is put to the
    /// person who clicked before anything is done (ADR-0013, ADR-0021).
    AsksToEndAgent(AgentEnding),
}

/// Why a click asks to end an agent, which is what the question says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndAgentReason {
    ClosedTerminal,
    HeadlessRun,
}

impl EndAgentReason {
    pub fn of(session: &SessionSnapshot) -> Self {
        if session.host_kind() == Some(SessionClientKind::Headless) {
            Self::HeadlessRun
        } else {
            Self::ClosedTerminal
        }
    }
}

/// Whether the question "end this agent?" still holds for `session`: it is still without its
/// terminal, or still a run that has not ended, and something here can still end its agent — a
/// question whose yes could do nothing would be a lie. Asked again whenever what is shown is
/// rebuilt.
pub fn end_agent_question_holds(
    session: Option<&SessionSnapshot>,
    reach: impl FnOnce(&SessionSnapshot) -> SessionReach,
) -> bool {
    let Some(session) = session else {
        return false;
    };
    match reach(session) {
        SessionReach::ClosedTerminal(Some(_)) => session.phase == SessionPhase::TerminalClosed,
        SessionReach::HeadlessRun(Some(_)) => session.phase != SessionPhase::SessionClosed,
        SessionReach::AnApplication
        | SessionReach::Nowhere
        | SessionReach::ClosedTerminal(None)
        | SessionReach::HeadlessRun(None) => false,
    }
}

/// What the question calls the session: its name, or its project when it has none.
pub fn end_agent_name(session: &SessionSnapshot) -> Option<&str> {
    session
        .title
        .as_deref()
        .filter(|title| !title.is_empty())
        .or_else(|| {
            session
                .project_name
                .as_deref()
                .filter(|project| !project.is_empty())
        })
}

/// What the system says about an agent's terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerminalState {
    /// It has one, and the terminal is still there.
    Attached,
    /// It had one and the system took it away: the terminal is gone.
    Lost,
    /// It never had one.
    NeverHad,
}

/// What a click's rules ask the caller about a process, by number.
pub trait AgentProcessFacts {
    /// When the process now holding this number started, or `None` when none does.
    fn started_at(&mut self, process_id: i32) -> Option<Moment>;
    /// What the system says about its terminal, or `None` when it could not be asked.
    fn terminal_state(&mut self, process_id: i32) -> Option<TerminalState>;
    /// The device its lost terminal was, when the process still holds it.
    fn terminal_device_path(&mut self, process_id: i32) -> Option<String>;
    /// The processes that hold its terminal, the process first and the shell it was started
    /// from after it — empty when there is no such chain.
    fn terminal_process_chain(&mut self, process_id: i32) -> Vec<i32>;
}

/// What a click on `session`'s row can do. A closed terminal comes first, then a headless run;
/// anything else is reached through its application, if `has_application` finds one.
pub fn reach(
    session: &SessionSnapshot,
    facts: &mut impl AgentProcessFacts,
    has_application: impl FnOnce(&SessionSnapshot) -> bool,
) -> SessionReach {
    if session.phase == SessionPhase::TerminalClosed {
        return SessionReach::ClosedTerminal(closed_terminal_ending(session, facts));
    }
    if session.host_kind() == Some(SessionClientKind::Headless) {
        return SessionReach::HeadlessRun(headless_run_ending(session, facts));
    }
    if has_application(session) {
        SessionReach::AnApplication
    } else {
        SessionReach::Nowhere
    }
}

/// The session's agent process and when it started, when the process now holding its number is
/// still the one the session spoke from.
pub fn verified_agent(
    session: &SessionSnapshot,
    facts: &mut impl AgentProcessFacts,
) -> Option<(i32, Moment)> {
    let process_id = session.agent_process_id?;
    let started_at = facts.started_at(process_id)?;
    (started_at <= session.last_observed_at).then_some((process_id, started_at))
}

/// How a click ends a headless run: asked to stop, while the run has not ended and its process
/// is still the run's.
pub fn headless_run_ending(
    session: &SessionSnapshot,
    facts: &mut impl AgentProcessFacts,
) -> Option<AgentEnding> {
    if session.phase == SessionPhase::SessionClosed {
        return None;
    }
    let (process_id, _) = verified_agent(session, facts)?;
    Some(AgentEnding::Terminate { process_id })
}

/// How a click ends the agent a closed terminal left behind. A lost terminal's output is
/// discarded through its device; a kept one — the tab gone, the terminal not — is hung up,
/// when the chain of processes holding it starts with the agent. Either way the agent's start
/// time is asked again afterwards: a number handed to another process in between offers
/// nothing.
pub fn closed_terminal_ending(
    session: &SessionSnapshot,
    facts: &mut impl AgentProcessFacts,
) -> Option<AgentEnding> {
    let (process_id, started_at) = verified_agent(session, facts)?;
    let ending = match facts.terminal_state(process_id)? {
        TerminalState::Lost => facts
            .terminal_device_path(process_id)
            .map(|device_path| AgentEnding::DiscardOutput { device_path }),
        TerminalState::Attached => {
            let chain = facts.terminal_process_chain(process_id);
            (chain.first() == Some(&process_id))
                .then_some(AgentEnding::HangUp { process_ids: chain })
        }
        TerminalState::NeverHad => return None,
    };
    if facts.started_at(process_id) != Some(started_at) {
        return None;
    }
    ending
}

/// Whether a terminal session's row should be marked as having lost its terminal: a terminal
/// session, not marked yet, with a process the system says lost it.
pub fn has_lost_its_terminal(
    session: &SessionSnapshot,
    terminal_state: impl FnOnce(i32) -> Option<TerminalState>,
) -> bool {
    session.client_kind == Some(SessionClientKind::Cli)
        && session.phase != SessionPhase::TerminalClosed
        && session
            .agent_process_id
            .is_some_and(|process_id| terminal_state(process_id) == Some(TerminalState::Lost))
}

/// How often the sweep runs while there is something for it to do.
pub const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(15);

/// Whether the sweep has anything to do: a session claims work and its age is worth watching,
/// or a closed session waits to be removed on its own.
pub fn has_maintenance_work(
    sessions: &[SessionSnapshot],
    retention: ClosedSessionRetention,
) -> bool {
    sessions.iter().any(|session| {
        tracks_freshness(session.phase)
            || (session.phase == SessionPhase::SessionClosed
                && retention != ClosedSessionRetention::Manual)
    })
}

/// Whether a person's Claude session is working — not a headless run — which is when the
/// account's limits are worth reading.
pub fn claude_is_working(sessions: &[SessionSnapshot]) -> bool {
    sessions.iter().any(|session| {
        session.source() == AgentSource::Claude
            && session.client_kind != Some(SessionClientKind::Headless)
            && tracks_freshness(session.phase)
    })
}

/// The process a row is watched by, for when it exits: the agent's, for every Claude session
/// and for a Codex thread in a terminal or a headless run. A Codex thread in the desktop app is
/// watched through the app instead, which hosts many threads in one process.
pub fn watched_process(session: &SessionSnapshot) -> Option<i32> {
    let watched = session.source() == AgentSource::Claude
        || matches!(
            session.client_kind,
            Some(SessionClientKind::Headless | SessionClientKind::Cli)
        );
    watched.then_some(session.agent_process_id).flatten()
}

/// Whether the process holding `process_id` is still the agent a session heard from: it started
/// no later than the last thing heard. A number handed out again belongs to a younger process.
pub fn is_still_the_agent(
    process_id: i32,
    last_observed_at: Moment,
    started_at: impl FnOnce(i32) -> Option<Moment>,
) -> bool {
    started_at(process_id).is_some_and(|started| started <= last_observed_at)
}

/// Whether something still vouches for a session a previous launch remembered: for a desktop
/// thread, its agent's desktop app — `desktop_app_running` answers whether it runs, or `None`
/// when that agent's desktop app vouches for nothing — and otherwise its agent's process.
pub fn is_host_alive(
    session: &SessionSnapshot,
    started_at: impl FnOnce(i32) -> Option<Moment>,
    desktop_app_running: impl FnOnce(AgentSource) -> Option<bool>,
) -> bool {
    if session.client_kind == Some(SessionClientKind::Desktop)
        && let Some(running) = desktop_app_running(session.source())
    {
        return running;
    }
    session.agent_process_id.is_some_and(|process_id| {
        is_still_the_agent(process_id, session.last_observed_at, started_at)
    })
}

/// Which session each live agent process runs, as a hook once said: kept between launches, so
/// a process whose row is gone still becomes a row with its session's name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentProcessPairs {
    by_process: BTreeMap<i32, RememberedAgentProcess>,
}

impl AgentProcessPairs {
    /// The pairs a previous launch remembered. Two for one number keep the first.
    pub fn remembered(records: impl IntoIterator<Item = RememberedAgentProcess>) -> Self {
        let mut by_process = BTreeMap::new();
        for record in records {
            by_process.entry(record.process_id).or_insert(record);
        }
        Self { by_process }
    }

    /// Every pair, by process number, as the memory file keeps them.
    pub fn records(&self) -> impl Iterator<Item = &RememberedAgentProcess> {
        self.by_process.values()
    }

    /// Pairs `session` with its agent process, when it spoke for itself — a row built from a
    /// process says nothing about which session it runs — and names one. `started_at` is asked
    /// only when the pair is new. Answers whether anything changed.
    pub fn remember(
        &mut self,
        session: &SessionSnapshot,
        started_at: impl FnOnce(i32) -> Option<Moment>,
    ) -> bool {
        if session.discovered_process.is_some() {
            return false;
        }
        let Some(process_id) = session.agent_process_id else {
            return false;
        };
        let label = session.session_label();
        if self
            .by_process
            .get(&process_id)
            .is_some_and(|pair| pair.session_label == label)
        {
            return false;
        }
        let Some(started_at) = started_at(process_id) else {
            return false;
        };
        self.by_process.insert(
            process_id,
            RememberedAgentProcess {
                source: session.source(),
                process_id,
                started_at,
                session_label: label.to_owned(),
            },
        );
        true
    }

    /// Forgets every pair whose run of the process is not among the live ones. Answers whether
    /// any was forgotten.
    pub fn keep_live(&mut self, live_process_labels: &BTreeSet<String>) -> bool {
        let before = self.by_process.len();
        self.by_process
            .retain(|_, pair| live_process_labels.contains(&pair.process_label()));
        self.by_process.len() != before
    }

    /// The process, knowing its session when a pair names this very run of it.
    pub fn recognised(&self, process: &DiscoveredAgentProcess) -> DiscoveredAgentProcess {
        match self.by_process.get(&process.process_id) {
            Some(pair)
                if pair.process_label() == process.process_label()
                    && pair.source == process.source =>
            {
                process.knowing(&pair.session_label)
            }
            _ => process.clone(),
        }
    }
}

/// Which of its agent's folders a request came from: the one its folder label names, unless
/// that is the default folder — `default_folder` is that folder's canonical path — or no folder
/// label a sender writes.
pub fn reporting_folder(request: &HookIngressRequest, default_folder: &str) -> HeardFolder {
    match sanitized_folder_label(request.agent_folder_label.as_deref()) {
        Some(label) if label != folder_label(default_folder) => HeardFolder::Listed {
            label: label.to_owned(),
        },
        _ => HeardFolder::Default,
    }
}
