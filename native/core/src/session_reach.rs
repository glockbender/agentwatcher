//! What a click on a session's row can do, the way to its tab, and the other decisions the app
//! makes about live sessions outside the engine: whether the sweep is worth running, whether
//! Claude is working, which process a row is watched by and whether it is still the agent, which
//! session a live process runs, and which of an agent's folders an event came from.
//!
//! Every fact about a process — when it started, whether it lost its terminal, which processes
//! hold the terminal — is the caller's to find, and it is asked for in the order the rule asks:
//! the start time is asked again after the terminal, and that second answer is part of the rule.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::agent_folders::folder_label;
use crate::agents_heard::HeardFolder;
use crate::event::{EventEnvelope, EventKind};
use crate::freshness::tracks_freshness;
use crate::process::{DiscoveredAgentProcess, RememberedAgentProcess};
use crate::session::{SessionPhase, SessionSnapshot};
use crate::supervisor_log::{label, label_of_id, terminal_closed_note};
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

/// Whether a click on this session asks to end its agent: it lost its terminal, or it is a run
/// with no window.
pub fn asks_to_end_agent(session: &SessionSnapshot) -> bool {
    session.phase == SessionPhase::TerminalClosed
        || session.host_kind() == Some(SessionClientKind::Headless)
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
    is_still_the_agent(process_id, session.last_observed_at, |_| Some(started_at))
        .then_some((process_id, started_at))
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

/// The process to ask the system about for a row that may have lost its terminal: a terminal
/// session's, while the row is not marked yet.
pub fn terminal_to_ask(session: &SessionSnapshot) -> Option<i32> {
    let may_be_marked = session.client_kind == Some(SessionClientKind::Cli)
        && session.phase != SessionPhase::TerminalClosed;
    may_be_marked.then_some(session.agent_process_id).flatten()
}

/// Whether a row should be marked as having lost its terminal: one worth asking about, whose
/// process the system says lost it.
pub fn has_lost_its_terminal(
    session: &SessionSnapshot,
    terminal_state: impl FnOnce(i32) -> Option<TerminalState>,
) -> bool {
    terminal_to_ask(session)
        .is_some_and(|process_id| terminal_state(process_id) == Some(TerminalState::Lost))
}

/// What asking a host for a session's tab came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabFocusAttempt {
    /// Somebody was asked. Whether they found the tab is not knowable from here.
    Asked,
    /// This host has no way to address a tab at all. The ordinary case, and not news.
    Unaddressable,
    /// Something a person could act on is missing, said in words for the log.
    Missing(String),
    /// The tab is gone and its host kept the terminal, so the agent runs on behind nothing a
    /// click could bring forward. The words are the evidence, for the log (ADR-0013).
    Gone(String),
}

/// What bringing a session's host forward came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusOutcome {
    pub raised: bool,
    pub tab: TabFocusAttempt,
}

/// The way to a session's tab, found before its host is raised: a route ends at a window of
/// its own, which is exactly the reason not to bring every other window of the host along.
/// Which route a host gets, and the addresses in it, are the caller's to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabRoute {
    /// Ghostty focuses this terminal: window and tab in the one call.
    Ghostty { terminal_id: String },
    /// A desktop client shows the session itself, by the link it answers with one of its
    /// sessions.
    DesktopClient(String),
    /// The host's window that holds the session is known and its tab is not: Windows Terminal,
    /// whose window is found through the owner of the console's pseudo window and whose tabs
    /// have no address from outside (ADR-0041). Only that window comes forward, and nothing is
    /// asked of it after. The number is the caller's own name for the window. macOS never knows
    /// a window without its tab, so Swift has no such route.
    Window { window_id: u64 },
    /// Nothing here addresses a tab, and the reason belongs in the log.
    NoTab(TabFocusAttempt),
}

/// Whether raising the host brings every one of its windows forward: only when nothing is going
/// to pick one. Where a route exists, the wide net would pile every window of the host on top
/// and leave the route to put the right one above the pile.
pub const fn raises_every_window(route: &TabRoute) -> bool {
    matches!(route, TabRoute::NoTab(_))
}

/// What a click does with a session's host, once its route is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusPlan {
    /// Nothing comes forward, and the attempt says why.
    Nothing(TabFocusAttempt),
    /// The route's link is opened and nothing else: the client brings itself forward.
    OpenLink,
    /// The host is raised, then the route is followed.
    Raise { every_window: bool },
}

/// The plan for `route`. `desktop_application` says whether the application is a desktop client,
/// which the caller tells by its identity; a session whose host is one counts as well. With
/// `require_desktop_link`, such a session is opened by its link alone. A tab that is gone raises
/// nothing: the window that came forward would show whatever the host had, not the session.
pub fn focus_plan(
    host_kind: Option<SessionClientKind>,
    route: &TabRoute,
    require_desktop_link: bool,
    desktop_application: bool,
) -> FocusPlan {
    let desktop = host_kind == Some(SessionClientKind::Desktop) || desktop_application;
    if require_desktop_link && desktop {
        return match route {
            TabRoute::DesktopClient(_) => FocusPlan::OpenLink,
            TabRoute::NoTab(reason) => FocusPlan::Nothing(reason.clone()),
            TabRoute::Ghostty { .. } | TabRoute::Window { .. } => {
                FocusPlan::Nothing(TabFocusAttempt::Unaddressable)
            }
        };
    }
    if let TabRoute::NoTab(attempt @ TabFocusAttempt::Gone(_)) = route {
        return FocusPlan::Nothing(attempt.clone());
    }
    FocusPlan::Raise {
        every_window: raises_every_window(route),
    }
}

/// Opens the chat a waiting-chats click offers. The client's own link brings it forward; raising
/// the application by itself could show a different chat, so nothing else is tried.
pub fn open_desktop_chat(
    route: &TabRoute,
    follow: impl FnOnce(&TabRoute) -> TabFocusAttempt,
) -> FocusOutcome {
    match route {
        TabRoute::DesktopClient(_) => {
            let attempt = follow(route);
            FocusOutcome {
                raised: attempt == TabFocusAttempt::Asked,
                tab: attempt,
            }
        }
        TabRoute::NoTab(reason) => FocusOutcome {
            raised: false,
            tab: reason.clone(),
        },
        TabRoute::Ghostty { .. } | TabRoute::Window { .. } => FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Unaddressable,
        },
    }
}

/// Brings a session's host forward along its route, then asks for the tab: raised first,
/// because a host's own focus assumes it is already in front, and the route decided first,
/// because only the route says how many windows to raise.
///
/// `route` is `None` when no application holds the session. `desktop_application` says whether
/// that application is a desktop client, which the caller tells by its identity; a session
/// whose host is a desktop client counts as well. With `require_desktop_link`, such a session
/// is opened by its link alone. A tab that is gone raises nothing: the window that came forward
/// would show whatever the host had, not the session. `raise` is told whether to bring every
/// window, and `follow` walks the route, a route without a tab answering with its reason. A
/// background session not shown in any terminal has no host to raise and is not brought here:
/// what a click opens for it is the caller's.
pub fn focus_by_route(
    session: &SessionSnapshot,
    route: Option<TabRoute>,
    require_desktop_link: bool,
    desktop_application: bool,
    raise: impl FnOnce(bool) -> bool,
    follow: impl FnOnce(&TabRoute) -> TabFocusAttempt,
) -> FocusOutcome {
    let Some(route) = route else {
        return FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Unaddressable,
        };
    };
    let raised = match focus_plan(
        session.host_kind(),
        &route,
        require_desktop_link,
        desktop_application,
    ) {
        FocusPlan::Nothing(tab) => return FocusOutcome { raised: false, tab },
        FocusPlan::OpenLink => return open_desktop_chat(&route, follow),
        FocusPlan::Raise { every_window } => raise(every_window),
    };
    // The window that came forward is the whole route: there is no tab to ask for.
    let tab = if matches!(route, TabRoute::Window { .. }) {
        TabFocusAttempt::Unaddressable
    } else {
        follow(&route)
    };
    FocusOutcome { raised, tab }
}

/// What a click and its answer ask of the app around them, beside the facts about processes.
pub trait ClickHost: AgentProcessFacts {
    /// Marks the session's row as having lost its terminal and shows it, answering with the
    /// marked row when that changed anything.
    fn mark_terminal_closed(&mut self, session_id: &str) -> Option<SessionSnapshot>;
    /// Brings forward whatever holds the session.
    fn focus_host(&mut self, session: &SessionSnapshot) -> FocusOutcome;
    /// Whether the session's tab is still gone while its terminal is kept.
    fn tab_is_gone_with_terminal_kept(&mut self, session: &SessionSnapshot) -> bool;
    /// Writes a line into the event log.
    fn note(&mut self, line: String);
}

/// What a click on a session's row does. A click ends nothing by itself: a broken session or a
/// headless run answers with the question, and `end_agent` carries out a yes (ADR-0013,
/// ADR-0021). A click that reached nothing says so in the log.
pub fn click(session: &SessionSnapshot, host: &mut impl ClickHost) -> SessionClick {
    if session.phase == SessionPhase::TerminalClosed {
        return ask_to_end_agent(session, host);
    }
    if session.host_kind() == Some(SessionClientKind::Headless) {
        if let Some(ending) = headless_run_ending(session, host) {
            return SessionClick::AsksToEndAgent(ending);
        }
        host.note(format!(
            "{} · a headless run, and nothing here can end it",
            label(session)
        ));
        return SessionClick::NothingRaised;
    }
    // Asked at the click as well as on a scan: a click is when a person wants the answer.
    if has_lost_its_terminal(session, |process_id| host.terminal_state(process_id))
        && let Some(marked) = host.mark_terminal_closed(session.id())
    {
        host.note(terminal_closed_note(&marked));
        return ask_to_end_agent(&marked, host);
    }
    let outcome = host.focus_host(session);
    // The other way a terminal is closed with its agent left behind.
    if let TabFocusAttempt::Gone(evidence) = &outcome.tab {
        if let Some(marked) = host.mark_terminal_closed(session.id()) {
            host.note(format!(
                "{} · its tab is gone and the terminal kept: {evidence}",
                label(&marked)
            ));
            return ask_to_end_agent(&marked, host);
        }
        host.note(format!(
            "{} · {evidence}; nothing to bring forward",
            label(session)
        ));
        return SessionClick::NothingRaised;
    }
    match (&outcome.tab, outcome.raised) {
        (TabFocusAttempt::Missing(reason), false) => host.note(format!(
            "{} · {reason}; nothing to bring forward",
            label(session)
        )),
        (_, false) => host.note(format!("{} · nothing to bring forward", label(session))),
        (TabFocusAttempt::Missing(reason), true) => {
            host.note(format!("{} · {reason}; window only", label(session)));
        }
        (_, true) => {}
    }
    if outcome.raised {
        SessionClick::Raised
    } else {
        SessionClick::NothingRaised
    }
}

/// A click on a line of the status menu, answered from the session as it is now — `None` when
/// it has gone since the menu opened.
pub fn menu_click(session: Option<&SessionSnapshot>, host: &mut impl ClickHost) -> SessionClick {
    match session {
        None => {
            host.note(
                "Menu · the session was gone before the click; nothing to bring forward".to_owned(),
            );
            SessionClick::NothingRaised
        }
        Some(session) if session.phase == SessionPhase::SessionClosed => {
            host.note(
                "Menu · the session ended while the menu was open; nothing was done".to_owned(),
            );
            SessionClick::NothingRaised
        }
        Some(session) => click(session, host),
    }
}

/// The question a broken session's click puts, or nothing when no way here can end its agent.
fn ask_to_end_agent(session: &SessionSnapshot, host: &mut impl ClickHost) -> SessionClick {
    if let Some(ending) = closed_terminal_ending(session, host) {
        return SessionClick::AsksToEndAgent(ending);
    }
    host.note(format!(
        "{} · terminal closed, and nothing here can end its agent",
        label(session)
    ));
    SessionClick::NothingRaised
}

/// What a yes to "end this agent?" sends, once everything is asked again: the finding behind
/// the question may be minutes old, the agent gone since and its terminal handed to somebody's
/// new tab. `None` sends nothing, and the log says why. `session` is the row as it is now,
/// `None` when it has gone.
///
/// The caller sends the ending and says how that went; when it went out, the row goes once its
/// session closes, and not before.
pub fn end_agent(
    session_id: &str,
    session: Option<&SessionSnapshot>,
    host: &mut impl ClickHost,
) -> Option<AgentEnding> {
    let Some(session) = session else {
        host.note(format!(
            "{} · the session was gone before the answer; nothing was done",
            label_of_id(session_id)
        ));
        return None;
    };
    if session.host_kind() == Some(SessionClientKind::Headless) {
        let ending = headless_run_ending(session, host);
        if ending.is_none() {
            host.note(format!(
                "{} · the run has ended or its process is gone; nothing was sent",
                label(session)
            ));
        }
        return ending;
    }
    if session.phase != SessionPhase::TerminalClosed {
        host.note(format!(
            "{} · no longer without its terminal; nothing was done",
            label(session)
        ));
        return None;
    }
    match closed_terminal_ending(session, host) {
        Some(AgentEnding::HangUp { process_ids }) => hang_up_holds(session, &process_ids, host)
            .then_some(AgentEnding::HangUp { process_ids }),
        Some(ending @ AgentEnding::DiscardOutput { .. }) => Some(ending),
        Some(AgentEnding::Terminate { .. }) | None => {
            host.note(format!(
                "{} · its agent no longer hangs without a terminal; nothing was done",
                label(session)
            ));
            None
        }
    }
}

/// Whether a hang-up still ends the agent and the shell of a tab that is gone: the same
/// process, its tab still gone, and the same chain holding its terminal, asked between two
/// looks at when the process started.
fn hang_up_holds(
    session: &SessionSnapshot,
    process_ids: &[i32],
    host: &mut impl ClickHost,
) -> bool {
    let Some((process_id, started_at)) = verified_agent(session, host) else {
        return false;
    };
    if process_ids.first() != Some(&process_id) {
        return false;
    }
    if !host.tab_is_gone_with_terminal_kept(session) {
        host.note(format!(
            "{} · its tab is no longer missing from Ghostty; nothing was sent",
            label(session)
        ));
        return false;
    }
    host.started_at(process_id) == Some(started_at)
        && host.terminal_process_chain(process_id) == process_ids
        && host.started_at(process_id) == Some(started_at)
}

/// Whether to ask which terminal shows a background session: on its own events while none is
/// known, and `even_if_known` on restore, whose answer is from another launch. A row built from a
/// process has no hooks and is left alone.
pub fn viewer_worth_asking(session: &SessionSnapshot, even_if_known: bool) -> bool {
    session.client_kind == Some(SessionClientKind::Background)
        && session.discovered_process.is_none()
        && session.phase != SessionPhase::SessionClosed
        && (even_if_known || session.viewer_process_id.is_none())
}

/// Whether the row an event has just changed is worth asking who shows it. Not on a start that
/// names no original: the copy's process first runs the two-second session `--resume` leaves
/// behind, and any later hook asks again.
pub fn event_asks_for_viewer(event: &EventEnvelope) -> bool {
    event.kind != EventKind::SessionStarted || event.forked_from_session_id.is_some()
}

/// What finding the terminal that shows a background session needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerQuestion {
    /// The process whose record names the job.
    pub process_id: i32,
    /// The processes other rows' sessions run in: a terminal gone back to its first conversation
    /// shows that one, whatever its record still says of the job. A row built from a process is
    /// no conversation the app knows of, and its terminal may well be the viewer.
    pub running_other_rows: BTreeSet<i32>,
}

/// The question to ask about the row `session_id`, or nothing when it is not worth asking
/// (`viewer_worth_asking`).
pub fn viewer_question(
    rows: &BTreeMap<String, SessionSnapshot>,
    session_id: &str,
    even_if_known: bool,
) -> Option<ViewerQuestion> {
    let session = rows.get(session_id)?;
    if !viewer_worth_asking(session, even_if_known) {
        return None;
    }
    Some(ViewerQuestion {
        process_id: session.agent_process_id?,
        running_other_rows: rows
            .values()
            .filter(|row| {
                row.id() != session_id
                    && row.phase != SessionPhase::SessionClosed
                    && row.discovered_process.is_none()
            })
            .filter_map(|row| row.agent_process_id)
            .collect(),
    })
}

/// The rows built from a process that know which session they are, in the order they came: the
/// ones whose transcript can be asked for a name. The rest have no file anyone can call theirs.
pub fn recognised_rows(rows: &BTreeMap<String, SessionSnapshot>) -> Vec<&SessionSnapshot> {
    let mut recognised: Vec<_> = rows
        .values()
        .filter(|row| {
            row.discovered_process
                .as_ref()
                .is_some_and(|process| process.known_session_label.is_some())
        })
        .collect();
    recognised.sort_by_key(|row| row.arrival_index);
    recognised
}

/// How often the sweep runs while there is something for it to do.
pub const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(15);

/// Whether the sweep has anything to do: a session claims work and its age is worth watching,
/// or a closed session waits to be removed on its own. From the sessions' phases alone: all the
/// rule reads, and all a shell that asks on every change of a row need send.
pub fn has_maintenance_work_in(
    phases: impl IntoIterator<Item = SessionPhase>,
    retention: ClosedSessionRetention,
) -> bool {
    phases.into_iter().any(|phase| {
        tracks_freshness(phase)
            || (phase == SessionPhase::SessionClosed && retention != ClosedSessionRetention::Manual)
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

/// Whether the session is vouched for by its agent's desktop application, whose own end is then
/// the one fact to trust: Codex Desktop holds all its threads in one process and leaves helper
/// processes behind when it quits. Not Claude.app, which runs each session as a process of its own
/// and stops that process while staying open.
pub fn lives_in_its_app(session: &SessionSnapshot) -> bool {
    session.source() == AgentSource::Codex
        && session.client_kind == Some(SessionClientKind::Desktop)
}

/// The process a row is watched by, for when it exits: the agent's, for every Claude session
/// and for a Codex thread in a terminal or a headless run. A Codex thread in the desktop app is
/// watched through the app instead, which hosts many threads in one process. A thread that runs
/// in a server apart from the app ends with the server.
pub fn watched_process(session: &SessionSnapshot) -> Option<i32> {
    let watched = session.source() == AgentSource::Claude
        || matches!(
            session.client_kind,
            Some(SessionClientKind::Headless | SessionClientKind::Cli)
        );
    watched.then(|| session.living_process_id()).flatten()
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
/// when that agent's desktop app vouches for nothing — and otherwise its agent's process or the
/// server that holds it.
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
    session.living_process_id().is_some_and(|process_id| {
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
    /// process says nothing about which session it runs — and names one. Claude Code only: no
    /// search finds a Codex process, so its pair would be forgotten by the next one and written
    /// to the file again by the next hook. `started_at` is asked only when the pair is new.
    /// Answers whether anything changed.
    pub fn remember(
        &mut self,
        session: &SessionSnapshot,
        started_at: impl FnOnce(i32) -> Option<Moment>,
    ) -> bool {
        let Some(process_id) = self.new_pair(session) else {
            return false;
        };
        let label = session.session_label();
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

    /// The process `remember` would pair the session with, `None` when there is nothing new.
    pub fn new_pair(&self, session: &SessionSnapshot) -> Option<i32> {
        if session.source() != AgentSource::Claude || session.discovered_process.is_some() {
            return None;
        }
        let process_id = session.agent_process_id?;
        self.by_process
            .get(&process_id)
            .is_none_or(|pair| pair.session_label != session.session_label())
            .then_some(process_id)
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
pub fn heard_folder(request: &HookIngressRequest, default_folder: &str) -> HeardFolder {
    heard_folder_of(request.agent_folder_label.as_deref(), default_folder)
}

/// The same, from the folder label the request carries, or `None` when it carries none.
pub fn heard_folder_of(folder_label_sent: Option<&str>, default_folder: &str) -> HeardFolder {
    match sanitized_folder_label(folder_label_sent) {
        Some(label) if label != folder_label(default_folder) => HeardFolder::Listed {
            label: label.to_owned(),
        },
        _ => HeardFolder::Default,
    }
}
