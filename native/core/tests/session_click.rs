//! What a click on a row does, what a yes sends, and the card's line about the click. The cases
//! named after `ClosedTerminalRowTests`, `HeadlessRunRowTests` and `HUDRowLayoutTests` are those
//! cases; the supervisor around the click is played by `Host`, which marks rows, answers for the
//! kernel and the terminal app, and writes down every line of the log. Sending the ending is the
//! caller's: a case that checks what was sent checks what `end_agent` hands it.

use crate::support::{moment, seconds};
use agent_watch_core::session_reach::{
    AgentEnding, AgentProcessFacts, ClickHost, FocusOutcome, SessionClick, SessionReach,
    TabFocusAttempt, TerminalState, click, end_agent, menu_click, reach, viewer_worth_asking,
};
use agent_watch_core::widget_card::{focus_hint, hover_card_text};
use agent_watch_core::widget_row::RowLayout;
use agent_watch_core::{
    AgentSource, DiscoveredAgentProcess, Moment, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot,
};

const AGENT: i32 = 52_671;
const SHELL: i32 = 52_482;
const LOGIN: i32 = 52_480;
const DEVICE: &str = "/dev/ttys004";

fn now() -> Moment {
    moment(1_700_000_000)
}

fn row(phase: SessionPhase, client_kind: SessionClientKind) -> SessionSnapshot {
    let mut session =
        crate::support::session(AgentSource::Claude, SessionMode::Unknown, phase, now());
    session.client_kind = Some(client_kind);
    session.agent_process_id = Some(AGENT);
    session
}

/// A terminal session that spoke: `testRequest(event: "SessionStart", … clientKind: .cli)`.
fn terminal_session() -> SessionSnapshot {
    row(SessionPhase::Idle, SessionClientKind::Cli)
}

fn headless_run() -> SessionSnapshot {
    row(SessionPhase::Executing, SessionClientKind::Headless)
}

/// The supervisor's collaborators, as `makeSupervisor` of the Swift tests sets them up.
struct Host {
    rows: Vec<SessionSnapshot>,
    started: Option<Moment>,
    terminal: Option<TerminalState>,
    chain: Vec<i32>,
    focus: FocusOutcome,
    tab_is_gone: bool,
    focused: usize,
    notes: Vec<String>,
}

impl Host {
    fn new(row: &SessionSnapshot, terminal: Option<TerminalState>) -> Self {
        Self {
            rows: vec![row.clone()],
            started: Some(now().before(seconds(60))),
            terminal,
            chain: vec![AGENT, SHELL, LOGIN],
            focus: FocusOutcome {
                raised: false,
                tab: TabFocusAttempt::Unaddressable,
            },
            tab_is_gone: false,
            focused: 0,
            notes: Vec::new(),
        }
    }

    /// Ghostty answers that the tab is gone and the terminal kept.
    fn tab_gone(mut self) -> Self {
        self.focus = FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Gone("Ghostty has no tab for it".to_owned()),
        };
        self
    }

    fn first(&self) -> SessionSnapshot {
        self.rows.first().cloned().expect("a row")
    }

    fn noted(&self, words: &str) -> bool {
        self.notes.iter().any(|note| note.contains(words))
    }
}

impl AgentProcessFacts for Host {
    fn started_at(&mut self, _: i32) -> Option<Moment> {
        self.started
    }

    fn terminal_state(&mut self, _: i32) -> Option<TerminalState> {
        self.terminal
    }

    fn terminal_device_path(&mut self, _: i32) -> Option<String> {
        Some(DEVICE.to_owned())
    }

    fn terminal_process_chain(&mut self, _: i32) -> Vec<i32> {
        self.chain.clone()
    }
}

impl ClickHost for Host {
    fn mark_terminal_closed(&mut self, session_id: &str) -> Option<SessionSnapshot> {
        let row = self
            .rows
            .iter_mut()
            .find(|row| row.id() == session_id && row.phase != SessionPhase::TerminalClosed)?;
        row.phase = SessionPhase::TerminalClosed;
        Some(row.clone())
    }

    fn focus_host(&mut self, _: &SessionSnapshot) -> FocusOutcome {
        self.focused += 1;
        self.focus.clone()
    }

    fn tab_is_gone_with_terminal_kept(&mut self, _: &SessionSnapshot) -> bool {
        self.tab_is_gone
    }

    fn note(&mut self, line: String) {
        self.notes.push(line);
    }
}

fn reach_now(host: &mut Host) -> SessionReach {
    let session = host.first();
    reach(&session, host, |_| false)
}

/// The commands the Swift app prints, as `ClosedTerminal` and `HeadlessRun` spell them.
fn by_hand(ending: &AgentEnding) -> String {
    match ending {
        AgentEnding::DiscardOutput { device_path } => format!(
            "perl -MPOSIX -e 'open(my $t, \">\", $ARGV[0]) or die $!; tcflush(fileno($t), TCOFLUSH) or die $!' {device_path}"
        ),
        AgentEnding::HangUp { process_ids } => format!(
            "kill -HUP {}",
            process_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        ),
        AgentEnding::Terminate { process_id } => format!("kill {process_id}"),
    }
}

fn card(session: &SessionSnapshot, reach: Option<&SessionReach>) -> String {
    let runs_without_a_window = session.host_kind() == Some(SessionClientKind::Background);
    let focus = focus_hint(reach, runs_without_a_window, by_hand);
    hover_card_text(
        session,
        now(),
        &RowLayout::standard(),
        focus.as_deref(),
        None,
    )
}

fn discard() -> AgentEnding {
    AgentEnding::DiscardOutput {
        device_path: DEVICE.to_owned(),
    }
}

// MARK: - ClosedTerminalRowTests

#[test]
fn the_card_says_a_click_ends_it_and_how_to_do_it_by_hand() {
    let row = row(SessionPhase::TerminalClosed, SessionClientKind::Cli);

    let card = card(&row, Some(&SessionReach::ClosedTerminal(Some(discard()))));

    assert!(card.contains("terminal closed"), "{card}");
    assert!(card.contains("A click asks to end it"), "{card}");
    assert!(card.contains(&by_hand(&discard())), "{card}");
}

#[test]
fn with_no_device_the_card_promises_nothing() {
    let row = row(SessionPhase::TerminalClosed, SessionClientKind::Cli);

    let card = card(&row, Some(&SessionReach::ClosedTerminal(None)));

    assert!(!card.contains("A click asks to end it"), "{card}");
    assert!(!card.contains("perl"), "{card}");
}

#[test]
fn a_click_on_a_marked_row_asks_and_only_the_yes_ends_the_agent() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Lost));
    let marked = host.mark_terminal_closed(terminal_session().id());
    let row = marked.expect("marked by the scan");
    assert_eq!(
        reach_now(&mut host),
        SessionReach::ClosedTerminal(Some(discard()))
    );

    assert_eq!(
        click(&row, &mut host),
        SessionClick::AsksToEndAgent(discard())
    );

    assert_eq!(
        end_agent(row.id(), Some(&host.first()), &mut host),
        Some(discard())
    );
}

#[test]
fn the_first_click_on_a_row_not_marked_yet_marks_it_and_asks() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached));
    host.terminal = Some(TerminalState::Lost);

    assert_eq!(
        click(&terminal_session(), &mut host),
        SessionClick::AsksToEndAgent(discard()),
        "the IDE is not raised either"
    );

    assert_eq!(host.first().phase, SessionPhase::TerminalClosed);
    assert_eq!(host.focused, 0);
}

#[test]
fn with_no_way_to_end_the_agent_the_click_asks_nothing() {
    let mut marked = terminal_session();
    marked.phase = SessionPhase::TerminalClosed;
    let mut host = Host::new(&marked, Some(TerminalState::NeverHad));

    assert_eq!(click(&marked, &mut host), SessionClick::NothingRaised);
}

#[test]
fn the_card_of_a_row_whose_tab_is_gone_offers_a_hang_up() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached)).tab_gone();
    click(&terminal_session(), &mut host);
    let row = host.first();

    let reach = reach_now(&mut host);
    let card = card(&row, Some(&reach));

    assert_eq!(
        reach,
        SessionReach::ClosedTerminal(Some(AgentEnding::HangUp {
            process_ids: vec![AGENT, SHELL, LOGIN]
        }))
    );
    assert!(
        card.contains("A click asks to end it and its shell"),
        "{card}"
    );
    assert!(
        card.contains(&format!("kill -HUP {AGENT} {SHELL} {LOGIN}")),
        "{card}"
    );
}

#[test]
fn a_yes_hangs_up_the_agent_while_its_tab_is_still_gone() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached)).tab_gone();
    host.tab_is_gone = true;
    let hang_up = AgentEnding::HangUp {
        process_ids: vec![AGENT, SHELL, LOGIN],
    };
    assert_eq!(
        click(&terminal_session(), &mut host),
        SessionClick::AsksToEndAgent(hang_up.clone())
    );
    assert_eq!(
        click(&host.first(), &mut host),
        SessionClick::AsksToEndAgent(hang_up.clone()),
        "a second click asks again, and still ends nothing"
    );

    let answer = end_agent(host.first().id(), Some(&host.first()), &mut host);

    assert_eq!(
        answer,
        Some(hang_up),
        "the agent first, then what its closed tab ran it in"
    );
}

#[test]
fn a_yes_sends_nothing_once_the_tab_is_no_longer_missing() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached)).tab_gone();
    click(&terminal_session(), &mut host);

    let answer = end_agent(host.first().id(), Some(&host.first()), &mut host);

    assert_eq!(answer, None);
    assert!(host.noted("its tab is no longer missing from Ghostty; nothing was sent"));
}

#[test]
fn a_yes_sends_nothing_to_a_process_newer_than_the_row() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached)).tab_gone();
    host.started = Some(now().after(seconds(60)));
    host.tab_is_gone = true;
    click(&terminal_session(), &mut host);

    let answer = end_agent(host.first().id(), Some(&host.first()), &mut host);

    assert_eq!(answer, None);
}

#[test]
fn a_yes_discards_no_output_after_the_process_number_was_reused() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Lost));
    let row = host
        .mark_terminal_closed(terminal_session().id())
        .expect("marked by the scan");
    assert_eq!(
        click(&row, &mut host),
        SessionClick::AsksToEndAgent(discard())
    );

    host.started = Some(now().after(seconds(60)));
    let answer = end_agent(row.id(), Some(&row), &mut host);

    assert_eq!(answer, None);
    assert_eq!(reach_now(&mut host), SessionReach::ClosedTerminal(None));
}

#[test]
fn an_agent_with_no_terminal_left_is_not_asked_about() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Attached)).tab_gone();
    host.chain = Vec::new();

    assert_eq!(
        click(&terminal_session(), &mut host),
        SessionClick::NothingRaised
    );
    assert_eq!(reach_now(&mut host), SessionReach::ClosedTerminal(None));
}

#[test]
fn a_yes_to_a_question_that_no_longer_holds_ends_nothing() {
    let mut host = Host::new(&terminal_session(), Some(TerminalState::Lost));
    let marked = host
        .mark_terminal_closed(terminal_session().id())
        .expect("marked by the scan");

    let back = terminal_session();
    assert_eq!(end_agent(marked.id(), Some(&back), &mut host), None);
    assert_eq!(end_agent(marked.id(), None, &mut host), None);

    assert!(host.noted("no longer without its terminal; nothing was done"));
    assert!(host.noted("the session was gone before the answer"));
}

// MARK: - HeadlessRunRowTests

#[test]
fn a_click_on_a_run_asks_to_end_it_and_sends_nothing() {
    let run = headless_run();
    let mut host = Host::new(&run, None);
    let terminate = AgentEnding::Terminate { process_id: AGENT };

    assert_eq!(
        reach_now(&mut host),
        SessionReach::HeadlessRun(Some(terminate.clone()))
    );
    assert_eq!(
        click(&run, &mut host),
        SessionClick::AsksToEndAgent(terminate)
    );
}

/// The yes's half: what goes to the run's process. The row's going with the run's end is the
/// engine's.
#[test]
fn yes_asks_the_run_to_stop_and_its_row_goes_with_its_end() {
    let run = headless_run();
    let mut host = Host::new(&run, None);

    assert_eq!(
        end_agent(run.id(), Some(&run), &mut host),
        Some(AgentEnding::Terminate { process_id: AGENT })
    );
}

#[test]
fn a_run_whose_process_is_somebody_elses_offers_nothing() {
    let run = headless_run();
    let mut host = Host::new(&run, None);
    host.started = Some(now().after(seconds(60)));

    assert_eq!(reach_now(&mut host), SessionReach::HeadlessRun(None));
    assert_eq!(click(&run, &mut host), SessionClick::NothingRaised);
    assert_eq!(end_agent(run.id(), Some(&run), &mut host), None);

    assert!(host.noted("nothing here can end it"), "{:?}", host.notes);
}

#[test]
fn the_card_says_a_click_asks_and_how_to_do_it_by_hand() {
    let run = headless_run();

    let card = card(
        &run,
        Some(&SessionReach::HeadlessRun(Some(AgentEnding::Terminate {
            process_id: 7220,
        }))),
    );

    assert!(card.contains("Headless"), "{card}");
    assert!(card.contains("A click asks to end it"), "{card}");
    assert!(card.contains("kill 7220"), "{card}");
    assert!(
        !self::card(&run, Some(&SessionReach::HeadlessRun(None)))
            .contains("A click asks to end it")
    );
}

// MARK: - HUDRowLayoutTests

#[test]
fn the_card_speaks_about_the_click_only_when_it_will_not_do_the_ordinary_thing() {
    let live = crate::support::session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Executing,
        now(),
    );

    assert!(card(&live, Some(&SessionReach::Nowhere)).contains("No window to bring forward"));
    assert!(
        !card(&live, Some(&SessionReach::AnApplication))
            .to_lowercase()
            .contains("click"),
        "a click that simply brings the session forward needs no line"
    );
}

// Only on this side

/// Every line the card can say about a click, in full.
#[test]
fn the_card_says_each_click_in_its_own_words() {
    let hint =
        |reach: Option<&SessionReach>, background: bool| focus_hint(reach, background, by_hand);

    assert_eq!(hint(None, false), None, "nobody asked");
    assert_eq!(hint(None, true), None);
    assert_eq!(hint(Some(&SessionReach::AnApplication), true), None);
    assert_eq!(
        hint(Some(&SessionReach::Nowhere), true).as_deref(),
        Some(
            "Click opens it in a new Ghostty tab with `claude attach` — a background session has no window of its own"
        )
    );
    assert_eq!(
        hint(Some(&SessionReach::ClosedTerminal(None)), false).as_deref(),
        Some("Nothing here can end it: none of the agent's descriptors names its terminal")
    );
    assert_eq!(
        hint(Some(&SessionReach::ClosedTerminal(Some(discard()))), false),
        Some(format!(
            "A click asks to end it: the agent is waiting for its closed terminal to take its last output, and discarding that output lets it exit.\nBy hand:\n{}",
            by_hand(&discard())
        ))
    );
    assert_eq!(
        hint(
            Some(&SessionReach::ClosedTerminal(Some(AgentEnding::HangUp {
                process_ids: vec![AGENT, SHELL]
            }))),
            false
        )
        .as_deref(),
        Some(
            "A click asks to end it and its shell: Ghostty closed the tab but kept the terminal, and both run on there.\nBy hand:\nkill -HUP 52671 52482"
        )
    );
    let terminate = Some(AgentEnding::Terminate { process_id: 7 });
    let run_hint =
        "A click asks to end it: a headless run has no window to bring forward.\nBy hand:\nkill 7";
    assert_eq!(
        hint(Some(&SessionReach::HeadlessRun(terminate.clone())), false).as_deref(),
        Some(run_hint)
    );
    assert_eq!(
        hint(Some(&SessionReach::ClosedTerminal(terminate)), false).as_deref(),
        Some(run_hint),
        "a closed terminal ended as a run is said as a run"
    );
    assert_eq!(
        hint(Some(&SessionReach::HeadlessRun(Some(discard()))), false).as_deref(),
        Some("Nothing here can end it: the run's process is not known, or has gone")
    );
}

/// What the log says about each click that raised nothing, or raised a window only.
#[test]
fn a_click_that_reached_nothing_says_why() {
    let session = terminal_session();
    let label = format!("Claude · {}", session.id());
    let say = |focus: FocusOutcome| {
        let mut host = Host::new(&session, Some(TerminalState::Attached));
        host.focus = focus;
        let answer = click(&session, &mut host);
        (answer, host.notes)
    };

    assert_eq!(
        say(FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Missing("no record".to_owned())
        }),
        (
            SessionClick::NothingRaised,
            vec![format!("{label} · no record; nothing to bring forward")]
        )
    );
    assert_eq!(
        say(FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Asked
        }),
        (
            SessionClick::NothingRaised,
            vec![format!("{label} · nothing to bring forward")]
        )
    );
    assert_eq!(
        say(FocusOutcome {
            raised: true,
            tab: TabFocusAttempt::Missing("no tab".to_owned())
        }),
        (
            SessionClick::Raised,
            vec![format!("{label} · no tab; window only")]
        )
    );
    assert_eq!(
        say(FocusOutcome {
            raised: true,
            tab: TabFocusAttempt::Unaddressable
        }),
        (SessionClick::Raised, Vec::new())
    );
}

/// A tab gone on a row the engine will not mark — a closed one — raises nothing, and says so.
#[test]
fn a_tab_gone_on_a_row_that_cannot_be_marked_raises_nothing() {
    let session = terminal_session();
    let mut host = Host::new(&session, Some(TerminalState::Attached)).tab_gone();
    host.rows.clear();

    assert_eq!(click(&session, &mut host), SessionClick::NothingRaised);
    assert_eq!(
        host.notes,
        [format!(
            "Claude · {} · Ghostty has no tab for it; nothing to bring forward",
            session.id()
        )]
    );
}

/// The lines of a marked click and a broken row with no way to end it.
#[test]
fn a_marked_click_says_the_terminal_closed_then_asks() {
    let session = terminal_session();
    let label = format!("Claude · {}", session.id());

    let mut lost = Host::new(&session, Some(TerminalState::Lost));
    click(&session, &mut lost);
    assert_eq!(
        lost.notes,
        [format!(
            "{label} · terminal closed; its agent hangs without it"
        )]
    );

    let mut gone = Host::new(&session, Some(TerminalState::Attached)).tab_gone();
    gone.chain = Vec::new();
    click(&session, &mut gone);
    assert_eq!(
        gone.notes,
        [
            format!("{label} · its tab is gone and the terminal kept: Ghostty has no tab for it"),
            format!("{label} · terminal closed, and nothing here can end its agent"),
        ]
    );
}

/// A row the engine refuses to mark is focused like any other.
#[test]
fn a_lost_terminal_the_engine_will_not_mark_is_focused() {
    let session = terminal_session();
    let mut host = Host::new(&session, Some(TerminalState::Lost));
    host.rows.clear();
    host.focus.raised = true;

    assert_eq!(click(&session, &mut host), SessionClick::Raised);
    assert_eq!(host.focused, 1);
}

/// A menu line answers from the session as it is now.
#[test]
fn a_menu_click_on_a_session_gone_or_ended_does_nothing() {
    let session = terminal_session();
    let mut host = Host::new(&session, Some(TerminalState::Attached));
    host.focus.raised = true;

    assert_eq!(menu_click(None, &mut host), SessionClick::NothingRaised);
    let mut closed = session.clone();
    closed.phase = SessionPhase::SessionClosed;
    assert_eq!(
        menu_click(Some(&closed), &mut host),
        SessionClick::NothingRaised
    );
    assert_eq!(
        host.notes,
        [
            "Menu · the session was gone before the click; nothing to bring forward",
            "Menu · the session ended while the menu was open; nothing was done",
        ]
    );
    assert_eq!(host.focused, 0);

    assert_eq!(menu_click(Some(&session), &mut host), SessionClick::Raised);
}

/// What a yes says when it sends nothing.
#[test]
fn a_yes_that_sends_nothing_says_why() {
    let label = |session: &SessionSnapshot| format!("Claude · {}", session.id());

    let run = row(SessionPhase::SessionClosed, SessionClientKind::Headless);
    let mut host = Host::new(&run, None);
    assert_eq!(end_agent(run.id(), Some(&run), &mut host), None);
    assert_eq!(
        host.notes,
        [format!(
            "{} · the run has ended or its process is gone; nothing was sent",
            label(&run)
        )]
    );

    let marked = row(SessionPhase::TerminalClosed, SessionClientKind::Cli);
    let mut host = Host::new(&marked, Some(TerminalState::NeverHad));
    assert_eq!(end_agent(marked.id(), Some(&marked), &mut host), None);
    assert_eq!(
        host.notes,
        [format!(
            "{} · its agent no longer hangs without a terminal; nothing was done",
            label(&marked)
        )]
    );

    let mut host = Host::new(&marked, None);
    assert_eq!(end_agent("codex:gone", None, &mut host), None);
    assert_eq!(
        host.notes,
        ["Codex · codex:gone · the session was gone before the answer; nothing was done"]
    );
}

/// The hang-up is asked again at the yes: the same process first in the chain, the same chain,
/// and the same start on both sides of it. A changed answer sends nothing, and says nothing.
#[test]
fn a_hang_up_is_checked_again_at_the_yes() {
    struct Shifting {
        host: Host,
        starts: Vec<Option<Moment>>,
        chains: Vec<Vec<i32>>,
    }
    impl AgentProcessFacts for Shifting {
        fn started_at(&mut self, process_id: i32) -> Option<Moment> {
            if self.starts.len() > 1 {
                self.starts.remove(0)
            } else {
                self.starts
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.host.started_at(process_id))
            }
        }
        fn terminal_state(&mut self, process_id: i32) -> Option<TerminalState> {
            self.host.terminal_state(process_id)
        }
        fn terminal_device_path(&mut self, process_id: i32) -> Option<String> {
            self.host.terminal_device_path(process_id)
        }
        fn terminal_process_chain(&mut self, _: i32) -> Vec<i32> {
            if self.chains.len() > 1 {
                self.chains.remove(0)
            } else {
                self.chains.first().cloned().unwrap_or_default()
            }
        }
    }
    impl ClickHost for Shifting {
        fn mark_terminal_closed(&mut self, id: &str) -> Option<SessionSnapshot> {
            self.host.mark_terminal_closed(id)
        }
        fn focus_host(&mut self, session: &SessionSnapshot) -> FocusOutcome {
            self.host.focus_host(session)
        }
        fn tab_is_gone_with_terminal_kept(&mut self, session: &SessionSnapshot) -> bool {
            self.host.tab_is_gone_with_terminal_kept(session)
        }
        fn note(&mut self, line: String) {
            self.host.note(line);
        }
    }

    let marked = row(SessionPhase::TerminalClosed, SessionClientKind::Cli);
    let early = Some(now().before(seconds(60)));
    let later = Some(now().before(seconds(30)));
    let chain = vec![AGENT, SHELL, LOGIN];
    let answer = |starts: Vec<Option<Moment>>, chains: Vec<Vec<i32>>| {
        let mut host = Host::new(&marked, Some(TerminalState::Attached));
        host.tab_is_gone = true;
        let mut shifting = Shifting {
            host,
            starts,
            chains,
        };
        let answer = end_agent(marked.id(), Some(&marked), &mut shifting);
        (answer, shifting.host.notes)
    };

    // The ending asks the start twice; the yes asks it three times more.
    assert_eq!(
        answer(vec![early], vec![chain.clone()]).0,
        Some(AgentEnding::HangUp {
            process_ids: chain.clone()
        })
    );
    let newer = Some(now().after(seconds(1)));
    for (at, starts) in [
        ("first look at the yes", vec![early, early, newer]),
        ("before the chain", vec![early, early, early, later]),
        ("after the chain", vec![early, early, early, early, later]),
    ] {
        assert_eq!(
            answer(starts, vec![chain.clone()]),
            (None, Vec::new()),
            "{at}"
        );
    }
    assert_eq!(
        answer(vec![early], vec![chain.clone(), vec![AGENT, SHELL]]),
        (None, Vec::new()),
        "another chain at the yes"
    );
}

/// Which background sessions are worth asking which terminal shows them.
#[test]
fn a_background_sessions_terminal_is_asked_for_while_unknown_or_on_restore() {
    let mut background = row(SessionPhase::Idle, SessionClientKind::Background);
    assert!(viewer_worth_asking(&background, false));

    background.viewer_process_id = Some(SHELL);
    assert!(!viewer_worth_asking(&background, false));
    assert!(viewer_worth_asking(&background, true), "on restore");

    let mut closed = background.clone();
    closed.phase = SessionPhase::SessionClosed;
    assert!(!viewer_worth_asking(&closed, true));

    let mut built = background.clone();
    built.discovered_process = Some(DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: AGENT,
        started_at: now(),
        project_name: None,
        known_session_label: None,
        client_kind: Some(SessionClientKind::Background),
    });
    assert!(!viewer_worth_asking(&built, true));

    assert!(!viewer_worth_asking(&terminal_session(), true));
}
