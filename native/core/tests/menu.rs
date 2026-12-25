//! What the status menu says, asked as answers rather than of a built menu.
//!
//! The cases named as in Swift are `MenuBarSummaryTextTests`, `MenuSessionLinesTests` and the
//! cases of `StatusMenuTests` that read a line's words. Swift hands the session lines the
//! session's whole reach and the case here answers only whether something can end the agent:
//! how it ends — discarding a terminal's output or hanging up — is the shell's, and two Swift
//! cases differ only in that. `StatusMenuTests` asks the menu it built, and the case here asks for
//! the line it was built from. The cases after them exist only here.

mod support;

use std::cell::RefCell;

use agent_watch_core::menu::{
    MenuDetailLine, MenuSessionLine, NO_ACTIVE_SESSIONS, attention_name, machine_line,
    menu_session_lines, summary_line, usage_line, widget_line_title,
};
use agent_watch_core::widget_text::{ClockText, NO_NAME_YET};
use agent_watch_core::{
    AgentSource, AgentUsageLimits, MachineFigure, MemoryPressure, Moment, ResourceFigure,
    SessionAttention, SessionAttentionCounts, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot, UsageWindow,
};
use support::{moment, session_at_index};

const GIGABYTE: u64 = 1 << 30;

fn counts(
    needs_person: usize,
    working: usize,
    done: usize,
    quiet: usize,
) -> SessionAttentionCounts {
    SessionAttentionCounts {
        needs_person,
        working,
        done,
        quiet,
    }
}

// MARK: - The summary

#[test]
fn every_cell_that_holds_something_is_named() {
    assert_eq!(
        summary_line(counts(2, 3, 1, 4)),
        "2 need you · 3 working · 1 done · 4 idle"
    );
}

/// The icon shows a zero to hold the cell's place; a sentence has no places to hold.
#[test]
fn a_cell_holding_nothing_is_left_out() {
    assert_eq!(summary_line(counts(0, 2, 0, 0)), "2 working");
}

#[test]
fn one_session_waiting_is_said_in_the_singular() {
    assert_eq!(summary_line(counts(1, 0, 0, 0)), "1 needs you");
}

/// The same words the widget uses with nothing to show, so the two cannot disagree about what
/// "nothing" is called.
#[test]
fn nothing_running_is_said_the_way_the_widget_says_it() {
    assert_eq!(
        summary_line(SessionAttentionCounts::EMPTY),
        "No active sessions"
    );
    assert_eq!(NO_ACTIVE_SESSIONS, "No active sessions");
}

/// `StatusMenuTests`: the summary and the widget's line, as the menu shows them on opening.
#[test]
fn opening_the_menu_shows_what_is_going_on() {
    assert_eq!(summary_line(counts(1, 2, 0, 0)), "1 needs you · 2 working");
    assert_eq!(widget_line_title(true), "Hide Widget");
}

/// One line in one place, whether the widget is shown or not: only its title follows.
#[test]
fn the_widget_line_stays_and_says_what_its_click_does() {
    assert_eq!(widget_line_title(true), "Hide Widget");
    assert_eq!(widget_line_title(false), "Show Widget");
}

#[test]
fn every_state_has_its_name_where_a_person_chooses_it() {
    assert_eq!(
        SessionAttention::ALL.map(attention_name),
        ["Needs You", "Working", "Done", "Idle", "Closed"]
    );
}

// MARK: - The session lines

fn now() -> Moment {
    moment(1_000)
}

fn session(index: i64, phase: SessionPhase) -> SessionSnapshot {
    session_at_index(
        index,
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        now(),
    )
}

fn titled(index: i64, title: Option<&str>, project: Option<&str>) -> SessionSnapshot {
    let mut session = session(index, SessionPhase::Completed);
    session.title = title.map(str::to_owned);
    session.project_name = project.map(str::to_owned);
    session
}

fn left_behind() -> SessionSnapshot {
    let mut session = session(0, SessionPhase::TerminalClosed);
    session.title = Some("Left behind".to_owned());
    session
}

fn id(index: i64) -> String {
    format!("claude:session-{index}")
}

fn ids(lines: &[MenuSessionLine]) -> Vec<String> {
    lines.iter().map(|line| line.session_id.clone()).collect()
}

fn titles(lines: &[MenuSessionLine]) -> Vec<&str> {
    lines.iter().map(|line| line.title.as_str()).collect()
}

fn enabled(lines: &[MenuSessionLine]) -> Vec<bool> {
    lines.iter().map(|line| line.is_enabled).collect()
}

fn questions(lines: &[MenuSessionLine]) -> Vec<bool> {
    lines.iter().map(|line| line.leads_to_question).collect()
}

#[test]
fn only_the_chosen_states_are_listed() {
    let lines = menu_session_lines(
        &[
            session(0, SessionPhase::WaitingForUser),
            session(1, SessionPhase::Executing),
            session(2, SessionPhase::Completed),
            session(3, SessionPhase::Idle),
        ],
        &[SessionAttention::NeedsPerson, SessionAttention::Done],
        |_| true,
    );

    assert_eq!(ids(&lines), [id(0), id(2)]);
    assert_eq!(
        lines.iter().map(|line| line.attention).collect::<Vec<_>>(),
        [SessionAttention::NeedsPerson, SessionAttention::Done]
    );
}

/// The order is the widget's, handed over already made: the lines add none of their own.
#[test]
fn lines_keep_the_order_they_are_handed() {
    let sessions = [
        session(2, SessionPhase::Completed),
        session(0, SessionPhase::Failed),
        session(1, SessionPhase::WaitingForUser),
    ];

    let lines = menu_session_lines(&sessions, &SessionAttention::COUNTED, |_| false);

    assert_eq!(ids(&lines), [id(2), id(0), id(1)]);
}

/// ADR-0002: over is over. Not even a hand-edited setting that names `closed` lists one.
#[test]
fn a_closed_session_is_never_listed() {
    let lines = menu_session_lines(
        &[
            session(0, SessionPhase::SessionClosed),
            session(1, SessionPhase::Completed),
        ],
        &SessionAttention::ALL,
        |_| true,
    );

    assert_eq!(ids(&lines), [id(1)]);
}

#[test]
fn nothing_chosen_lists_nothing() {
    assert_eq!(
        menu_session_lines(&[session(0, SessionPhase::WaitingForUser)], &[], |_| true),
        []
    );
}

/// The name the widget's row would show, falling back the way the row does.
#[test]
fn a_line_is_named_the_way_the_row_is() {
    let lines = menu_session_lines(
        &[
            titled(0, Some("Port the probe"), None),
            titled(1, None, Some("agent-watch")),
            titled(2, Some(""), None),
        ],
        &[SessionAttention::Done],
        |_| true,
    );

    assert_eq!(
        titles(&lines),
        [
            "Port the probe",
            &format!("{NO_NAME_YET} in agent-watch"),
            NO_NAME_YET
        ]
    );
    assert_eq!(enabled(&lines), [true, true, true]);
}

/// The one click in the app that can end something, and it asks first, in the menu itself. The
/// line says a question follows, the way a menu does: with an ellipsis.
#[test]
fn a_line_whose_click_asks_to_end_the_agent_says_so() {
    let lines = menu_session_lines(&[left_behind()], &[SessionAttention::NeedsPerson], |_| true);

    assert_eq!(
        titles(&lines),
        ["Left behind — terminal closed; end its agent…"]
    );
    assert_eq!(enabled(&lines), [true]);
    assert_eq!(questions(&lines), [true]);
}

/// Nothing to end it with, so the click would do nothing: the line stays, greyed, and says why
/// rather than disappearing.
#[test]
fn a_line_whose_click_could_do_nothing_is_greyed_and_says_why() {
    let lines = menu_session_lines(&[left_behind()], &[SessionAttention::NeedsPerson], |_| {
        false
    });

    assert_eq!(
        titles(&lines),
        ["Left behind — terminal closed, nothing here can end it"]
    );
    assert_eq!(enabled(&lines), [false]);
    assert_eq!(questions(&lines), [false]);
}

/// Asking where a session is walks the process tree, and the menu opens often. Only a closed
/// terminal changes what a line says, so only that session is asked about.
#[test]
fn only_a_closed_terminal_is_asked_where_it_is() {
    let asked = RefCell::new(Vec::new());

    menu_session_lines(
        &[
            session(0, SessionPhase::WaitingForUser),
            session(1, SessionPhase::TerminalClosed),
            session(2, SessionPhase::Completed),
        ],
        &SessionAttention::COUNTED,
        |snapshot| {
            asked.borrow_mut().push(snapshot.id().to_owned());
            true
        },
    );

    assert_eq!(asked.into_inner(), [id(1)]);
}

/// Every other line raises its session's window, so it leads to no question — whatever the
/// session's state, and without asking whether anything could end its agent.
#[test]
fn an_ordinary_line_is_a_click_and_never_a_question() {
    let lines = menu_session_lines(
        &[
            session(0, SessionPhase::WaitingForUser),
            session(1, SessionPhase::Executing),
            session(2, SessionPhase::Failed),
        ],
        &SessionAttention::COUNTED,
        |_| true,
    );

    assert_eq!(enabled(&lines), [true, true, true]);
    assert_eq!(questions(&lines), [false, false, false]);
}

fn headless(index: i64, phase: SessionPhase) -> SessionSnapshot {
    let mut session = session(index, phase);
    session.title = Some("Nightly".to_owned());
    session.client_kind = Some(SessionClientKind::Headless);
    session
}

/// A headless run has no window to raise, so its line offers to end the run — or, with
/// nothing here able to, says so greyed. Asked whatever its phase: a run that is working has a
/// process to end as much as one that stopped.
#[test]
fn a_headless_run_is_asked_about_and_its_line_says_what_its_click_does() {
    let asked = RefCell::new(Vec::new());
    let sessions = [
        headless(0, SessionPhase::Executing),
        headless(1, SessionPhase::TerminalClosed),
    ];

    let lines = menu_session_lines(&sessions, &SessionAttention::COUNTED, |snapshot| {
        asked.borrow_mut().push(snapshot.id().to_owned());
        snapshot.id() == id(0)
    });

    assert_eq!(asked.into_inner(), [id(0), id(1)]);
    assert_eq!(
        titles(&lines),
        [
            "Nightly — headless run; end it…",
            "Nightly — headless run, nothing here can end it"
        ]
    );
    assert_eq!(enabled(&lines), [true, false]);
    assert_eq!(questions(&lines), [true, false]);
    assert_eq!(
        lines.iter().map(|line| line.phase).collect::<Vec<_>>(),
        [SessionPhase::Executing, SessionPhase::TerminalClosed]
    );
}

// MARK: - The account's limits

/// 14:05 UTC on a Friday.
const NOW: i64 = 1_795_183_500;

/// Writes a moment in UTC: the time of day, or the weekday's number from Thursday, 1 January
/// 1970.
fn utc_clock(at: Moment, kind: ClockText) -> String {
    let seconds = at.unix_nanoseconds() / 1_000_000_000;
    match kind {
        ClockText::TimeOfDay => format!(
            "{:02}:{:02}",
            seconds.rem_euclid(86_400) / 3_600,
            seconds.rem_euclid(3_600) / 60
        ),
        ClockText::Weekday => format!("day {}", seconds.div_euclid(86_400).rem_euclid(7)),
    }
}

fn window(percentage: f64, resets_at: Option<i64>) -> UsageWindow {
    UsageWindow {
        used_percentage: percentage,
        resets_at: resets_at.map(moment),
    }
}

#[test]
fn expired_codex_window_keeps_its_historical_percentage_in_the_tooltip() {
    let limits = AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: Some(window(31.0, Some(NOW - 60))),
        seven_day: Some(window(12.0, Some(NOW + 3 * 86_400))),
        observed_at: moment(NOW - 600),
    };

    let line = usage_line(&[limits], moment(NOW), &utc_clock).expect("a line for the limits");

    assert_eq!(line.title, "Codex 5h expired · 7d 12%");
    assert!(line.tooltip.contains("5h 31%"), "{}", line.tooltip);
}

#[test]
fn codex_window_without_a_reset_goes_stale_after_its_duration() {
    let observed = NOW - 6 * 3_600;
    let limits = AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: Some(window(31.0, Some(observed))),
        seven_day: Some(window(12.0, None)),
        observed_at: moment(observed),
    };

    let line = usage_line(&[limits], moment(NOW), &utc_clock).expect("a line for the limits");

    assert_eq!(line.title, "Codex 5h stale · 7d 12%");
}

/// Every agent's limits in one line, in the order of their names whatever order they came in,
/// and each in full on a line of its own in the tooltip. Unlike the widget, the menu has room
/// for every one.
#[test]
fn the_usage_line_joins_the_agents_in_order_and_the_tooltip_gives_each_in_full() {
    let codex = AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: Some(window(31.0, None)),
        seven_day: None,
        observed_at: moment(NOW - 60),
    };
    let claude = AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour: Some(window(23.0, Some(NOW + 3_600))),
        seven_day: None,
        observed_at: moment(NOW - 60),
    };

    let line =
        usage_line(&[codex, claude], moment(NOW), &utc_clock).expect("a line for the limits");

    assert_eq!(
        line,
        MenuDetailLine {
            title: "Claude 5h 23%  |  Codex 5h 31%".to_owned(),
            tooltip: "Claude  ·  5h 23% till 15:05  ·  upd 14:04\nCodex  ·  5h 31%  ·  upd 14:04"
                .to_owned(),
        }
    );
    let three = [
        AgentUsageLimits {
            source: AgentSource::Codex,
            ..codex_at(1)
        },
        codex_at(2),
        AgentUsageLimits {
            source: AgentSource::Claude,
            ..codex_at(3)
        },
    ];
    let title = usage_line(&three, moment(NOW), &utc_clock)
        .expect("a line for the limits")
        .title;
    assert_eq!(title.matches("  |  ").count(), 2, "{title}");
}

fn codex_at(observed: i64) -> AgentUsageLimits {
    AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: None,
        seven_day: None,
        observed_at: moment(observed),
    }
}

#[test]
fn without_limits_the_menu_has_no_usage_line() {
    assert_eq!(usage_line(&[], moment(NOW), &utc_clock), None);
}

// MARK: - The machine

fn machine(cores: Option<u32>, load: Option<f64>) -> MachineFigure {
    let nothing = ResourceFigure {
        footprint: 0,
        cpu_load: None,
    };
    MachineFigure {
        physical: 48 * GIGABYTE,
        used: 10 * GIGABYTE,
        swap_used: 0,
        pressure: None,
        cores,
        load,
        agents: nothing,
        applications: nothing,
        agent_watch: None,
        left_behind: nothing,
        everything_else: nothing,
    }
}

/// The machine's load is shared out over its cores: two of eight busy is a quarter.
#[test]
fn the_machine_line_gives_memory_and_the_load_per_core() {
    assert_eq!(
        machine_line("Mac", &machine(Some(8), Some(2.0))),
        MenuDetailLine {
            title: "Mac · 10.0 GB RAM · 25% CPU".to_owned(),
            tooltip: "10.0 GB of 48.0 GB".to_owned(),
        }
    );
}

/// Without a number of cores — or with none — there is nothing to share the load over, and the
/// line keeps to memory.
#[test]
fn without_cores_the_machine_line_keeps_to_memory() {
    for figure in [
        machine(None, Some(2.0)),
        machine(Some(0), Some(2.0)),
        machine(Some(8), None),
    ] {
        assert_eq!(machine_line("PC", &figure).title, "PC · 10.0 GB RAM");
    }
}

/// The tooltip adds swap once some is in use and pressure once it is above normal.
#[test]
fn the_machine_lines_tooltip_says_what_presses_on_the_memory() {
    let line = |physical, used, swap_used, pressure| {
        machine_line(
            "Mac",
            &MachineFigure {
                physical: physical * GIGABYTE,
                used,
                swap_used,
                pressure,
                ..machine(None, None)
            },
        )
        .tooltip
    };
    let megabyte = GIGABYTE / 1024;
    assert_eq!(
        line(
            16,
            900 * megabyte,
            GIGABYTE * 3 / 2,
            Some(MemoryPressure::Warning)
        ),
        "900 MB of 16.0 GB · 1.5 GB swap · pressure high"
    );
    assert_eq!(
        line(
            8,
            7 * GIGABYTE + 300 * megabyte,
            GIGABYTE,
            Some(MemoryPressure::Critical)
        ),
        "7.3 GB of 8.0 GB · 1.0 GB swap · pressure critical"
    );
    assert_eq!(
        line(32, 0, 0, Some(MemoryPressure::Normal)),
        "0 MB of 32.0 GB"
    );
    assert_eq!(
        line(64, 1023 * megabyte, megabyte, None),
        "1023 MB of 64.0 GB · 1 MB swap"
    );
}
