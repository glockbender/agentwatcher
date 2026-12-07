//! What a click on a row can do, and the app's other decisions about live sessions outside the
//! engine. The cases named after `SessionSupervisorTests`, `ClaudeUsageFeedTests`,
//! `SessionHostLivenessTests`, `ClosedTerminalRowTests` and `HeadlessRunRowTests` are the part
//! of those cases that is a rule; the supervisor, the registry, the click and the signals are
//! the caller's, played here by a fake that answers questions about processes.

mod support;

use std::collections::{BTreeSet, VecDeque};

use agent_watch_core::agent_folders::folder_label;
use agent_watch_core::agents_heard::HeardFolder;
use agent_watch_core::session_reach::{
    AgentEnding, AgentProcessFacts, AgentProcessPairs, EndAgentReason, MAINTENANCE_INTERVAL,
    SessionReach, TerminalState, claude_is_working, closed_terminal_ending, end_agent_name,
    end_agent_question_holds, has_lost_its_terminal, has_maintenance_work, headless_run_ending,
    is_host_alive, is_still_the_agent, reach, reporting_folder, verified_agent, watched_process,
};
use agent_watch_core::widget_settings::ClosedSessionRetention;
use agent_watch_core::{
    AgentSource, DiscoveredAgentProcess, HookIngressRequest, JsonValue, Moment,
    RememberedAgentProcess, SessionClientKind, SessionMode, SessionPhase, SessionSnapshot,
};
use support::{moment, seconds};

const AGENT: i32 = 52_671;
const SHELL: i32 = 52_482;
const LOGIN: i32 = 52_480;
const DEVICE: &str = "/dev/ttys004";

fn now() -> Moment {
    moment(1_700_000_000)
}

/// `testSession` of the Swift package.
fn session(
    source: AgentSource,
    phase: SessionPhase,
    client_kind: Option<SessionClientKind>,
) -> SessionSnapshot {
    let mut session = support::session(source, SessionMode::Unknown, phase, now());
    session.client_kind = client_kind;
    session
}

/// A session spoken for by its agent process `AGENT`.
fn with_agent(mut session: SessionSnapshot) -> SessionSnapshot {
    session.agent_process_id = Some(AGENT);
    session
}

fn terminal(phase: SessionPhase) -> SessionSnapshot {
    with_agent(session(
        AgentSource::Claude,
        phase,
        Some(SessionClientKind::Cli),
    ))
}

fn headless_run(phase: SessionPhase) -> SessionSnapshot {
    with_agent(session(
        AgentSource::Codex,
        phase,
        Some(SessionClientKind::Headless),
    ))
}

/// The kernel as the supervisor's closures answer it, with every question written down.
struct Kernel {
    /// The answers to `started_at`, one per question; the last one repeats.
    started: VecDeque<Option<Moment>>,
    terminal: Option<TerminalState>,
    device: Option<String>,
    chain: Vec<i32>,
    asked: Vec<String>,
}

impl Kernel {
    /// An agent that started a minute before the row last heard from it, in a terminal it
    /// still holds.
    fn new(terminal: Option<TerminalState>) -> Self {
        Self {
            started: VecDeque::from([Some(now().before(seconds(60)))]),
            terminal,
            device: Some(DEVICE.to_owned()),
            chain: vec![AGENT, SHELL, LOGIN],
            asked: Vec::new(),
        }
    }

    fn started(mut self, answers: &[Option<Moment>]) -> Self {
        self.started = answers.iter().copied().collect();
        self
    }
}

impl AgentProcessFacts for Kernel {
    fn started_at(&mut self, process_id: i32) -> Option<Moment> {
        self.asked.push(format!("started {process_id}"));
        if self.started.len() > 1 {
            self.started.pop_front().flatten()
        } else {
            self.started.front().copied().flatten()
        }
    }

    fn terminal_state(&mut self, process_id: i32) -> Option<TerminalState> {
        self.asked.push(format!("terminal {process_id}"));
        self.terminal
    }

    fn terminal_device_path(&mut self, process_id: i32) -> Option<String> {
        self.asked.push(format!("device {process_id}"));
        self.device.clone()
    }

    fn terminal_process_chain(&mut self, process_id: i32) -> Vec<i32> {
        self.asked.push(format!("chain {process_id}"));
        self.chain.clone()
    }
}

fn reach_of(session: &SessionSnapshot, kernel: &mut Kernel) -> SessionReach {
    reach(session, kernel, |_| {
        panic!("a broken row or a run asks no application")
    })
}

fn has_work(phases: &[SessionPhase], retention: ClosedSessionRetention) -> bool {
    let sessions: Vec<SessionSnapshot> = phases
        .iter()
        .map(|&phase| session(AgentSource::Claude, phase, None))
        .collect();
    has_maintenance_work(&sessions, retention)
}

// MARK: - SessionSupervisorTests

#[test]
fn a_working_session_is_worth_sweeping_for() {
    assert!(has_work(
        &[SessionPhase::Executing],
        ClosedSessionRetention::Manual
    ));
    assert!(has_work(
        &[SessionPhase::Planning],
        ClosedSessionRetention::Manual
    ));
    assert!(has_work(
        &[SessionPhase::WaitingForChildren],
        ClosedSessionRetention::Manual
    ));
}

#[test]
fn a_resting_session_is_not_worth_waking_up_for() {
    for phase in [
        SessionPhase::Completed,
        SessionPhase::Idle,
        SessionPhase::WaitingForUser,
        SessionPhase::Failed,
    ] {
        assert!(
            !has_work(&[phase], ClosedSessionRetention::After(120.0)),
            "{phase:?}"
        );
    }
}

#[test]
fn a_disconnected_session_needs_no_further_sweeping() {
    assert!(!has_work(
        &[SessionPhase::Disconnected],
        ClosedSessionRetention::After(120.0)
    ));
}

#[test]
fn a_closed_session_is_swept_only_while_automatic_removal_is_on() {
    assert!(has_work(
        &[SessionPhase::SessionClosed],
        ClosedSessionRetention::After(120.0)
    ));
    assert!(!has_work(
        &[SessionPhase::SessionClosed],
        ClosedSessionRetention::Manual
    ));
}

#[test]
fn one_working_session_among_resting_ones_is_enough() {
    assert!(has_work(
        &[
            SessionPhase::Completed,
            SessionPhase::Idle,
            SessionPhase::Executing
        ],
        ClosedSessionRetention::Manual
    ));
}

#[test]
fn no_sessions_means_no_sweep() {
    assert!(!has_work(&[], ClosedSessionRetention::After(120.0)));
}

// MARK: - ClaudeUsageFeedTests

#[test]
fn only_a_persons_working_claude_session_counts() {
    let working = |source, phase, kind| claude_is_working(&[session(source, phase, Some(kind))]);
    assert!(working(
        AgentSource::Claude,
        SessionPhase::Executing,
        SessionClientKind::Cli
    ));
    assert!(!working(
        AgentSource::Claude,
        SessionPhase::Executing,
        SessionClientKind::Headless
    ));
    assert!(!working(
        AgentSource::Codex,
        SessionPhase::Executing,
        SessionClientKind::Cli
    ));
    assert!(!working(
        AgentSource::Claude,
        SessionPhase::Completed,
        SessionClientKind::Cli
    ));
}

// MARK: - SessionHostLivenessTests

#[test]
fn a_desktop_session_is_vouched_for_by_its_application() {
    let desktop = with_agent(session(
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
    ));
    let older = |_| Some(now().before(seconds(60)));

    assert!(is_host_alive(&desktop, older, |_| Some(true)));
    assert!(
        !is_host_alive(&desktop, older, |_| Some(false)),
        "a live helper process must not vouch for an application that has quit"
    );
}

#[test]
fn a_process_is_only_evidence_if_it_is_older_than_the_last_thing_heard() {
    let cli = with_agent(session(
        AgentSource::Claude,
        SessionPhase::Idle,
        Some(SessionClientKind::Cli),
    ));
    let no_app = |_| Some(false);

    assert!(is_host_alive(
        &cli,
        |_| Some(now().before(seconds(3_600))),
        no_app
    ));
    assert!(
        !is_host_alive(&cli, |_| Some(now().after(seconds(1))), no_app),
        "a process younger than the session's own last event is somebody else's"
    );
    assert!(
        !is_host_alive(&cli, |_| None, no_app),
        "and a process the kernel will not name is gone"
    );
}

#[test]
fn a_codex_thread_in_a_terminal_is_vouched_for_by_its_process() {
    let thread = with_agent(session(
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Cli),
    ));

    assert!(is_host_alive(
        &thread,
        |_| Some(now().before(seconds(3_600))),
        |_| Some(false)
    ));
    assert!(
        !is_host_alive(&thread, |_| None, |_| Some(true)),
        "the desktop application running says nothing about a thread in a terminal"
    );
}

#[test]
fn a_session_with_nothing_to_vouch_for_it_is_not_restored() {
    let cli = session(
        AgentSource::Claude,
        SessionPhase::Idle,
        Some(SessionClientKind::Cli),
    );

    assert!(!is_host_alive(
        &cli,
        |_| Some(now().before(seconds(3_600))),
        |_| Some(true)
    ));
}

/// What the registry's `associate` declines: a Codex thread in the desktop app has no process of
/// its own to watch.
#[test]
fn hovering_a_session_the_registry_declined_does_not_give_it_a_watch_it_does_not_have() {
    let desktop = with_agent(session(
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
    ));

    assert_eq!(watched_process(&desktop), None);
}

#[test]
fn whether_the_number_is_still_the_agent_is_one_rule_both_paths_ask() {
    assert!(is_still_the_agent(AGENT, now(), |_| Some(
        now().before(seconds(3_600))
    )));
    assert!(
        !is_still_the_agent(AGENT, now(), |_| Some(now().after(seconds(1)))),
        "a process younger than the session's last event is a reused number"
    );
    assert!(
        !is_still_the_agent(AGENT, now(), |_| None),
        "and a number the kernel will not name holds nothing"
    );
}

/// The watch, which is the rule; that the registry finds no application above the run is the
/// caller's walk.
#[test]
fn a_headless_codex_run_is_watched_by_its_process_and_reaches_no_application() {
    assert_eq!(
        watched_process(&headless_run(SessionPhase::Executing)),
        Some(AGENT)
    );
}

#[test]
fn a_codex_thread_in_a_terminal_is_watched_by_its_process() {
    let thread = with_agent(session(
        AgentSource::Codex,
        SessionPhase::Idle,
        Some(SessionClientKind::Cli),
    ));

    assert_eq!(watched_process(&thread), Some(AGENT));
}

// MARK: - ClosedTerminalRowTests

/// The scan's half: the row is marked once the kernel says its terminal is gone.
#[test]
fn a_session_that_spoke_is_marked_by_the_next_scan_after_its_terminal_went() {
    let row = terminal(SessionPhase::Idle);

    assert!(!has_lost_its_terminal(&row, |_| Some(
        TerminalState::Attached
    )));
    assert!(has_lost_its_terminal(&row, |_| Some(TerminalState::Lost)));
}

#[test]
fn with_no_way_to_end_the_agent_the_click_asks_nothing() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::NeverHad));

    assert_eq!(
        reach_of(&marked, &mut kernel),
        SessionReach::ClosedTerminal(None)
    );
}

#[test]
fn a_yes_discards_no_output_after_the_process_number_was_reused() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::Lost));
    assert_eq!(
        reach_of(&marked, &mut kernel),
        SessionReach::ClosedTerminal(Some(AgentEnding::DiscardOutput {
            device_path: DEVICE.to_owned()
        }))
    );

    let mut reused =
        Kernel::new(Some(TerminalState::Lost)).started(&[Some(now().after(seconds(60)))]);

    assert_eq!(
        reach_of(&marked, &mut reused),
        SessionReach::ClosedTerminal(None)
    );
}

#[test]
fn the_card_offers_no_hang_up_once_its_number_is_another_processs() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel =
        Kernel::new(Some(TerminalState::Attached)).started(&[Some(now().after(seconds(60)))]);

    assert_eq!(
        reach_of(&marked, &mut kernel),
        SessionReach::ClosedTerminal(None)
    );
}

#[test]
fn an_agent_with_no_terminal_left_is_not_asked_about() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::Attached));
    kernel.chain = Vec::new();

    assert_eq!(
        reach_of(&marked, &mut kernel),
        SessionReach::ClosedTerminal(None)
    );
}

// MARK: - HeadlessRunRowTests

#[test]
fn a_click_on_a_run_asks_to_end_it_and_sends_nothing() {
    let mut kernel = Kernel::new(None);

    assert_eq!(
        reach_of(&headless_run(SessionPhase::Executing), &mut kernel),
        SessionReach::HeadlessRun(Some(AgentEnding::Terminate { process_id: AGENT }))
    );
}

#[test]
fn a_run_whose_process_is_somebody_elses_offers_nothing() {
    let mut kernel = Kernel::new(None).started(&[Some(now().after(seconds(60)))]);

    assert_eq!(
        reach_of(&headless_run(SessionPhase::Executing), &mut kernel),
        SessionReach::HeadlessRun(None)
    );
}

// Only on this side

/// A kept terminal is hung up through the chain that holds it, the agent first.
#[test]
fn a_kept_terminal_is_hung_up_agent_first() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::Attached));

    assert_eq!(
        reach_of(&marked, &mut kernel),
        SessionReach::ClosedTerminal(Some(AgentEnding::HangUp {
            process_ids: vec![AGENT, SHELL, LOGIN]
        }))
    );
    assert_eq!(
        kernel.asked,
        [
            format!("started {AGENT}"),
            format!("terminal {AGENT}"),
            format!("chain {AGENT}"),
            format!("started {AGENT}"),
        ]
    );
}

/// A chain that starts with another process is somebody else's terminal.
#[test]
fn a_chain_that_does_not_start_with_the_agent_is_not_hung_up() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::Attached));
    kernel.chain = vec![SHELL, AGENT, LOGIN];

    assert_eq!(closed_terminal_ending(&marked, &mut kernel), None);
}

/// The start time is asked again after the terminal: a number handed to another process
/// between the two answers offers nothing, whichever ending it would have been.
#[test]
fn a_number_reused_while_the_terminal_was_read_offers_nothing() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let first = Some(now().before(seconds(60)));
    for state in [TerminalState::Lost, TerminalState::Attached] {
        let mut kernel =
            Kernel::new(Some(state)).started(&[first, Some(now().before(seconds(30)))]);
        assert_eq!(
            closed_terminal_ending(&marked, &mut kernel),
            None,
            "{state:?}"
        );

        let mut gone = Kernel::new(Some(state)).started(&[first, None]);
        assert_eq!(
            closed_terminal_ending(&marked, &mut gone),
            None,
            "{state:?}"
        );
    }
}

/// Nothing is asked about a terminal once the number is somebody else's, and nothing at all for
/// a row with no process.
#[test]
fn a_stranger_or_no_process_asks_nothing_about_the_terminal() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut reused =
        Kernel::new(Some(TerminalState::Lost)).started(&[Some(now().after(seconds(1)))]);
    assert_eq!(closed_terminal_ending(&marked, &mut reused), None);
    assert_eq!(reused.asked, [format!("started {AGENT}")]);

    let mut orphan = marked.clone();
    orphan.agent_process_id = None;
    let mut kernel = Kernel::new(Some(TerminalState::Lost));
    assert_eq!(closed_terminal_ending(&orphan, &mut kernel), None);
    assert!(kernel.asked.is_empty());
}

/// A lost terminal whose device the agent no longer holds, or a terminal nobody could ask
/// about, offers nothing.
#[test]
fn a_lost_terminal_without_its_device_offers_nothing() {
    let marked = terminal(SessionPhase::TerminalClosed);
    let mut kernel = Kernel::new(Some(TerminalState::Lost));
    kernel.device = None;
    assert_eq!(closed_terminal_ending(&marked, &mut kernel), None);

    let mut unknown = Kernel::new(None);
    assert_eq!(closed_terminal_ending(&marked, &mut unknown), None);
}

/// The moment the row last heard counts as the agent's own: the same second is not a stranger.
#[test]
fn a_process_started_at_the_last_thing_heard_is_still_the_agent() {
    let row = terminal(SessionPhase::Idle);
    let mut kernel = Kernel::new(None).started(&[Some(now())]);

    assert_eq!(verified_agent(&row, &mut kernel), Some((AGENT, now())));
    assert!(is_still_the_agent(AGENT, now(), |_| Some(now())));
}

/// A closed terminal comes before a headless run, and a run before its application; anything
/// else is reached through the application the caller finds.
#[test]
fn a_click_reaches_a_broken_row_then_a_run_then_an_application() {
    let mut kernel = Kernel::new(Some(TerminalState::Lost));
    let broken_run = headless_run(SessionPhase::TerminalClosed);
    assert!(matches!(
        reach(&broken_run, &mut kernel, |_| true),
        SessionReach::ClosedTerminal(_)
    ));

    let mut kernel = Kernel::new(None);
    assert!(matches!(
        reach(&headless_run(SessionPhase::Idle), &mut kernel, |_| true),
        SessionReach::HeadlessRun(_)
    ));

    let row = terminal(SessionPhase::Idle);
    let mut kernel = Kernel::new(Some(TerminalState::Lost));
    assert_eq!(
        reach(&row, &mut kernel, |_| true),
        SessionReach::AnApplication
    );
    assert_eq!(reach(&row, &mut kernel, |_| false), SessionReach::Nowhere);
    assert!(
        kernel.asked.is_empty(),
        "an ordinary row asks the kernel nothing"
    );
}

/// A background session shown in a terminal is reached as a terminal session, and one with no
/// terminal is not a run: neither is asked to end.
#[test]
fn a_background_session_is_neither_a_run_nor_asked_to_end() {
    let mut background = with_agent(session(
        AgentSource::Claude,
        SessionPhase::Idle,
        Some(SessionClientKind::Background),
    ));
    let mut kernel = Kernel::new(None);
    assert_eq!(
        reach(&background, &mut kernel, |_| false),
        SessionReach::Nowhere
    );
    assert_eq!(
        EndAgentReason::of(&background),
        EndAgentReason::ClosedTerminal
    );

    background.viewer_process_id = Some(SHELL);
    assert_eq!(
        reach(&background, &mut kernel, |_| true),
        SessionReach::AnApplication
    );
}

/// A run that has ended offers no ending, and asks nothing to find that out.
#[test]
fn an_ended_run_offers_nothing() {
    let mut kernel = Kernel::new(None);

    assert_eq!(
        headless_run_ending(&headless_run(SessionPhase::SessionClosed), &mut kernel),
        None
    );
    assert!(kernel.asked.is_empty());
}

/// The question holds while its yes could still do something: a broken row still broken, a
/// run not ended, and an ending to carry out.
#[test]
fn the_question_holds_only_while_a_yes_could_end_the_agent() {
    let ending = AgentEnding::DiscardOutput {
        device_path: DEVICE.to_owned(),
    };
    let broken = terminal(SessionPhase::TerminalClosed);
    let closed = |ending: Option<AgentEnding>| {
        move |_: &SessionSnapshot| SessionReach::ClosedTerminal(ending)
    };

    assert!(end_agent_question_holds(
        Some(&broken),
        closed(Some(ending.clone()))
    ));
    assert!(!end_agent_question_holds(Some(&broken), closed(None)));
    assert!(!end_agent_question_holds(
        None,
        closed(Some(ending.clone()))
    ));
    assert!(
        !end_agent_question_holds(Some(&terminal(SessionPhase::Idle)), closed(Some(ending))),
        "it came back to its terminal"
    );

    let run = AgentEnding::Terminate { process_id: AGENT };
    let headless =
        |ending: Option<AgentEnding>| move |_: &SessionSnapshot| SessionReach::HeadlessRun(ending);
    assert!(end_agent_question_holds(
        Some(&headless_run(SessionPhase::Completed)),
        headless(Some(run.clone()))
    ));
    assert!(!end_agent_question_holds(
        Some(&headless_run(SessionPhase::SessionClosed)),
        headless(Some(run.clone()))
    ));
    assert!(!end_agent_question_holds(
        Some(&headless_run(SessionPhase::Executing)),
        headless(None)
    ));
    for other in [SessionReach::AnApplication, SessionReach::Nowhere] {
        assert!(!end_agent_question_holds(Some(&broken), move |_| other));
    }
}

#[test]
fn the_question_names_the_session_or_its_project() {
    let mut row = terminal(SessionPhase::TerminalClosed);
    row.project_name = Some("devx".to_owned());
    assert_eq!(end_agent_name(&row), Some("Session"));

    row.title = Some(String::new());
    assert_eq!(end_agent_name(&row), Some("devx"));

    row.title = None;
    row.project_name = Some(String::new());
    assert_eq!(end_agent_name(&row), None);
}

#[test]
fn the_question_says_why_by_how_the_session_is_hosted() {
    assert_eq!(
        EndAgentReason::of(&headless_run(SessionPhase::Executing)),
        EndAgentReason::HeadlessRun
    );
    assert_eq!(
        EndAgentReason::of(&terminal(SessionPhase::TerminalClosed)),
        EndAgentReason::ClosedTerminal
    );
}

/// Only a terminal session not marked yet, with a process, is asked about.
#[test]
fn only_an_unmarked_terminal_session_with_a_process_is_marked() {
    let lost = |_| Some(TerminalState::Lost);
    assert!(!has_lost_its_terminal(
        &terminal(SessionPhase::TerminalClosed),
        lost
    ));

    let mut no_process = terminal(SessionPhase::Idle);
    no_process.agent_process_id = None;
    assert!(!has_lost_its_terminal(&no_process, lost));

    for kind in [
        SessionClientKind::Desktop,
        SessionClientKind::Headless,
        SessionClientKind::Background,
    ] {
        let row = with_agent(session(AgentSource::Claude, SessionPhase::Idle, Some(kind)));
        assert!(!has_lost_its_terminal(&row, lost), "{kind:?}");
    }
    assert!(!has_lost_its_terminal(
        &terminal(SessionPhase::Idle),
        |_| None
    ));
    assert!(!has_lost_its_terminal(
        &terminal(SessionPhase::Idle),
        |_| Some(TerminalState::NeverHad)
    ));
}

/// Every Claude session is watched by its process; a Codex thread only in a terminal or a run;
/// nothing without a process.
#[test]
fn which_process_watches_a_row() {
    for kind in [
        None,
        Some(SessionClientKind::Desktop),
        Some(SessionClientKind::Background),
    ] {
        let claude = with_agent(session(AgentSource::Claude, SessionPhase::Idle, kind));
        assert_eq!(watched_process(&claude), Some(AGENT), "{kind:?}");
    }
    for kind in [None, Some(SessionClientKind::Background)] {
        let codex = with_agent(session(AgentSource::Codex, SessionPhase::Idle, kind));
        assert_eq!(watched_process(&codex), None, "{kind:?}");
    }
    assert_eq!(
        watched_process(&session(AgentSource::Claude, SessionPhase::Idle, None)),
        None
    );
}

/// A desktop thread whose application vouches for nothing falls back to its process.
#[test]
fn a_desktop_thread_nothing_vouches_for_is_judged_by_its_process() {
    let desktop = with_agent(session(
        AgentSource::Claude,
        SessionPhase::Idle,
        Some(SessionClientKind::Desktop),
    ));

    assert!(is_host_alive(&desktop, |_| Some(now()), |_| None));
    assert!(!is_host_alive(&desktop, |_| None, |_| None));
}

#[test]
fn the_sweep_runs_every_fifteen_seconds() {
    assert_eq!(MAINTENANCE_INTERVAL, seconds(15));
}

// Only on this side: which session a live process runs

fn spoken(label: &str) -> SessionSnapshot {
    let mut row = SessionSnapshot::new(
        &SessionSnapshot::id_for(AgentSource::Claude, label),
        AgentSource::Claude,
        0,
        now(),
    );
    row.agent_process_id = Some(AGENT);
    row
}

fn pair(process_id: i32, started_at: Moment, label: &str) -> RememberedAgentProcess {
    RememberedAgentProcess {
        source: AgentSource::Claude,
        process_id,
        started_at,
        session_label: label.to_owned(),
    }
}

fn process(process_id: i32, started_at: Moment) -> DiscoveredAgentProcess {
    DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id,
        started_at,
        project_name: Some("devx".to_owned()),
        known_session_label: None,
        client_kind: Some(SessionClientKind::Cli),
    }
}

#[test]
fn a_session_that_spoke_is_paired_with_its_process_once() {
    let started = now().before(seconds(60));
    let mut pairs = AgentProcessPairs::default();

    assert!(pairs.remember(&spoken("alpha"), |_| Some(started)));
    assert!(
        !pairs.remember(&spoken("alpha"), |_| panic!("a known pair asks nothing")),
        "the same pair again changes nothing"
    );
    assert!(pairs.remember(&spoken("beta"), |_| Some(started)));

    assert_eq!(
        pairs.records().cloned().collect::<Vec<_>>(),
        [pair(AGENT, started, "beta")]
    );
}

#[test]
fn a_row_built_from_a_process_or_without_one_pairs_nothing() {
    let mut pairs = AgentProcessPairs::default();
    let mut built = spoken("alpha");
    built.discovered_process = Some(process(AGENT, now()));
    assert!(!pairs.remember(&built, |_| Some(now())));

    let mut silent = spoken("alpha");
    silent.agent_process_id = None;
    assert!(!pairs.remember(&silent, |_| Some(now())));

    assert!(
        !pairs.remember(&spoken("alpha"), |_| None),
        "a process the kernel will not name is not paired"
    );
    assert_eq!(pairs.records().count(), 0);
}

#[test]
fn two_remembered_pairs_for_one_number_keep_the_first() {
    let pairs = AgentProcessPairs::remembered([
        pair(AGENT, now(), "alpha"),
        pair(SHELL, now(), "gamma"),
        pair(AGENT, now(), "beta"),
    ]);

    assert_eq!(
        pairs.records().cloned().collect::<Vec<_>>(),
        [pair(SHELL, now(), "gamma"), pair(AGENT, now(), "alpha")]
    );
}

#[test]
fn a_pair_is_forgotten_once_its_run_of_the_process_is_gone() {
    let started = now().before(seconds(60));
    let mut pairs = AgentProcessPairs::remembered([
        pair(AGENT, started, "alpha"),
        pair(SHELL, started, "beta"),
    ]);
    let live = BTreeSet::from([
        DiscoveredAgentProcess::process_label_for(AGENT, started),
        DiscoveredAgentProcess::process_label_for(SHELL, now()),
    ]);

    assert!(
        pairs.keep_live(&live),
        "the shell's number now runs something younger"
    );
    assert!(!pairs.keep_live(&live));
    assert_eq!(
        pairs.records().cloned().collect::<Vec<_>>(),
        [pair(AGENT, started, "alpha")]
    );
}

#[test]
fn a_process_is_recognised_only_by_the_run_and_agent_a_pair_names() {
    let started = now().before(seconds(60));
    let pairs = AgentProcessPairs::remembered([pair(AGENT, started, "alpha")]);

    assert_eq!(
        pairs
            .recognised(&process(AGENT, started))
            .known_session_label
            .as_deref(),
        Some("alpha")
    );
    assert_eq!(
        pairs.recognised(&process(AGENT, now())),
        process(AGENT, now()),
        "the same number, another run"
    );
    let codex = DiscoveredAgentProcess {
        source: AgentSource::Codex,
        ..process(AGENT, started)
    };
    assert_eq!(
        pairs.recognised(&codex),
        codex,
        "the same run, another agent"
    );
    assert_eq!(
        pairs.recognised(&process(SHELL, started)),
        process(SHELL, started)
    );
}

#[test]
fn a_codex_sessions_pair_names_codex() {
    let mut thread = SessionSnapshot::new(
        &SessionSnapshot::id_for(AgentSource::Codex, "alpha"),
        AgentSource::Codex,
        0,
        now(),
    );
    thread.agent_process_id = Some(AGENT);
    let mut pairs = AgentProcessPairs::default();

    assert!(pairs.remember(&thread, |_| Some(now())));

    assert_eq!(
        pairs.records().map(|pair| pair.source).collect::<Vec<_>>(),
        [AgentSource::Codex]
    );
}

fn request_from(label: Option<&str>) -> HookIngressRequest {
    HookIngressRequest {
        agent_folder_label: label.map(str::to_owned),
        ..HookIngressRequest::new(AgentSource::Codex, "SessionStart", JsonValue::Null)
    }
}

// MARK: - DiscoveredProcessRowTests

/// The pair a hook stated is what names the process on the next launch.
#[test]
fn a_running_process_is_recognised_as_the_session_a_hook_said_it_was() {
    let started = now().before(seconds(60));
    let mut first_launch = AgentProcessPairs::default();
    first_launch.remember(&spoken("alpha"), |_| Some(started));

    let second_launch = AgentProcessPairs::remembered(first_launch.records().cloned());
    let recognised = second_launch.recognised(&process(AGENT, started));

    assert_eq!(recognised.known_session_label.as_deref(), Some("alpha"));
    assert_eq!(
        recognised.snapshot_id(),
        SessionSnapshot::id_for(AgentSource::Claude, "alpha"),
        "the same session, found by its process"
    );
}

#[test]
fn a_pairing_is_forgotten_once_its_process_is_gone() {
    let mut pairs = AgentProcessPairs::remembered([pair(AGENT, now(), "alpha")]);

    assert!(pairs.keep_live(&BTreeSet::new()));

    assert_eq!(
        pairs.records().count(),
        0,
        "nothing is running under that name any more, so nothing is remembered about it"
    );
}

// MARK: - SessionSupervisorTests: which folder an event came from

#[test]
fn an_event_is_heard_for_the_folder_it_came_from() {
    let home = "/Users/person/.codex";
    let work = folder_label("/Users/person/.codex-work");

    assert_eq!(
        reporting_folder(&request_from(Some(&work)), home),
        HeardFolder::Listed { label: work }
    );
    assert_eq!(
        reporting_folder(&request_from(Some(&folder_label(home))), home),
        HeardFolder::Default
    );
}

// Only on this side: which folder an event came from

#[test]
fn an_event_without_a_label_a_sender_writes_is_the_default_folders() {
    let default_folder = "/Users/person/.claude";
    assert_eq!(
        reporting_folder(&request_from(None), default_folder),
        HeardFolder::Default
    );
    assert_eq!(
        reporting_folder(&request_from(Some("id_0123456789ABCDEF")), default_folder),
        HeardFolder::Default,
        "no label a sender writes"
    );
}
