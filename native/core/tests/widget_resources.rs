//! A session's memory and processor in its widget row and its hover card.
//!
//! The cases named as in Swift are the half of `RowResourcesTests` that asks no window: which
//! rows draw the part, what a reading gives a row and a card, and what the card says. The other
//! half — figures restated in a row already on screen, the width the column keeps — is drawing.
//! The cases after them exist only here.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::resource_attribution;
use agent_watch_core::widget_card::{
    CardMemory, hover_card_text, resource_card_lines, resource_card_lines_counting,
};
use agent_watch_core::widget_row::{
    CardResources, ResourceStyle, RowLayout, RowLayoutChange, RowModel, RowPart, WidgetResources,
};
use agent_watch_core::{
    AgentSource, DesktopApplication, Moment, ProcessTable, ResourceFigure, ResourcePart,
    ResourceReport, ResourceUsage, SampledProcess, SessionClientKind, SessionMode, SessionPhase,
    SessionResources, SessionSnapshot, SharedAgentHost,
};
use support::{moment, session, session_at_index};

const MEGABYTE: u64 = 1 << 20;

fn now() -> Moment {
    moment(1_000_000)
}

/// The standard template with the figures added, in `style`.
fn layout(style: ResourceStyle) -> RowLayout {
    let mut parts = RowLayout::standard().parts().to_vec();
    parts.push(RowPart::Resources);
    RowLayout::new(&parts).changing(RowLayoutChange {
        resource_style: Some(style),
        ..RowLayoutChange::default()
    })
}

/// `measuredSession(processID:)`: a Claude session at work whose agent runs as `process_id`.
fn measured_session(process_id: i32) -> SessionSnapshot {
    let mut session = session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Executing,
        now(),
    );
    session.title = Some("меряем".to_owned());
    session.agent_process_id = Some(process_id);
    session
}

/// A second session, which no reading here holds.
fn another_session() -> SessionSnapshot {
    let mut session = session_at_index(
        1,
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Executing,
        now(),
    );
    session.agent_process_id = Some(200);
    session
}

/// A reading in which process 100, `claude`, holds `footprint` bytes.
fn report(footprint: u64, cpu_time: f64, sessions: &[SessionSnapshot]) -> ResourceReport {
    let process = SampledProcess {
        footprint,
        cpu_time,
        ..SampledProcess::new(100, 1, "claude")
    };
    resource_attribution::report(&ProcessTable::new(now(), vec![process]), sessions, None)
}

fn usage(footprint_megabytes: u64, resident_megabytes: u64) -> ResourceUsage {
    ResourceUsage {
        footprint: footprint_megabytes * MEGABYTE,
        resident: resident_megabytes * MEGABYTE,
        ..ResourceUsage::ZERO
    }
}

fn resources(
    id: &str,
    parts: Vec<(ResourcePart, ResourceUsage)>,
    total: ResourceUsage,
    cpu_load: Option<f64>,
) -> SessionResources {
    SessionResources {
        parts: parts.into_iter().collect::<BTreeMap<_, _>>(),
        total,
        cpu_load,
        ..SessionResources::new(id)
    }
}

fn measured(session: SessionResources, source: AgentSource) -> CardResources {
    CardResources::Measured {
        session,
        source,
        application: None,
    }
}

fn watching(shows_in_card: bool, report: Option<ResourceReport>) -> WidgetResources {
    WidgetResources {
        is_watching: true,
        shows_in_card,
        report,
        leaves_app_threads_out: false,
    }
}

fn app_thread() -> SessionSnapshot {
    let mut thread = session(
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Executing,
        now(),
    );
    thread.client_kind = Some(SessionClientKind::Desktop);
    thread.agent_process_id = None;
    thread
}

// MARK: - RowResourcesTests

#[test]
fn only_a_row_with_a_process_and_the_part_draws_it() {
    let template = layout(ResourceStyle::Memory);
    let no_process = session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now(),
    );
    let mut closed = measured_session(100);
    closed.phase = SessionPhase::SessionClosed;
    let shows = |session: SessionSnapshot, layout: &RowLayout| {
        RowModel::new(session, now(), layout.clone(), true).shows_resources()
    };

    assert!(!shows(no_process, &template));
    assert!(!shows(closed, &template));
    assert!(!shows(measured_session(100), &RowLayout::standard()));
    assert!(shows(measured_session(100), &template));
}

#[test]
fn a_thread_in_the_app_is_measured_without_a_process_of_its_own() {
    let thread = app_thread();
    let template = layout(ResourceStyle::Memory);
    let reading = report(MEGABYTE, 0.0, &[measured_session(100)]);
    let resources = watching(true, Some(reading));

    assert!(RowModel::new(thread.clone(), now(), template, true).shows_resources());
    assert_eq!(
        resources.figure(&thread),
        Some(ResourceFigure {
            footprint: 0,
            cpu_load: None
        })
    );
    let Some(CardResources::Measured { session, .. }) = resources.card(&thread) else {
        panic!("a reading that does not hold the thread says it runs nothing");
    };
    assert_eq!(
        resource_card_lines(&measured(session, AgentSource::Codex)).first(),
        Some(&"Commands only: memory 0 MB".to_owned())
    );
}

#[test]
fn the_card_names_the_total_and_the_heaviest_parts() {
    let claude = resources(
        "claude:a",
        vec![
            (ResourcePart::Agent, usage(237, 0)),
            (ResourcePart::Helper("plata-mcp".to_owned()), usage(238, 0)),
            (ResourcePart::Commands, usage(6, 0)),
            (ResourcePart::Orphans, usage(1, 0)),
        ],
        usage(482, 300),
        Some(0.25),
    );

    assert_eq!(
        resource_card_lines(&measured(claude.clone(), AgentSource::Claude)),
        [
            "Memory 482 MB (300 MB in RAM) · CPU 25%",
            "plata-mcp 238 MB · agent 237 MB · commands 6 MB",
            "Subagents run inside the agent and count with it",
        ]
    );
    assert_eq!(
        resource_card_lines(&measured(claude, AgentSource::Codex)).len(),
        2,
        "Codex's subagents are threads of their own, with rows of their own"
    );

    let alone = resources(
        "codex:b",
        vec![(ResourcePart::Agent, usage(200, 0))],
        usage(200, 150),
        None,
    );
    assert_eq!(
        resource_card_lines(&measured(alone, AgentSource::Codex)),
        ["Memory 200 MB (150 MB in RAM)"],
        "one part is the total again, and no reading yet has a load"
    );
}

/// Windows only: the private working set is memory in RAM itself, so nothing in RAM stands beside
/// it (ADR-0054).
#[test]
fn on_windows_the_card_names_the_memory_without_a_figure_in_ram() {
    let claude = resources(
        "claude:a",
        vec![
            (ResourcePart::Agent, usage(237, 0)),
            (ResourcePart::Commands, usage(6, 0)),
        ],
        usage(243, 300),
        Some(0.25),
    );
    assert_eq!(
        resource_card_lines_counting(
            &measured(claude, AgentSource::Claude),
            CardMemory::PrivateWorkingSet
        ),
        [
            "Memory 243 MB · CPU 25%",
            "agent 237 MB · commands 6 MB",
            "Subagents run inside the agent and count with it",
        ]
    );
}

#[test]
fn a_codex_thread_in_the_app_says_it_holds_only_its_commands() {
    let thread = resources(
        "codex:t",
        vec![(ResourcePart::Commands, usage(43, 0))],
        usage(43, 0),
        Some(0.03),
    );

    assert_eq!(
        resource_card_lines(&measured(thread, AgentSource::Codex)),
        [
            "Commands only: memory 43 MB · CPU 3%",
            "The agent itself runs inside the app"
        ]
    );
    assert_eq!(
        resource_card_lines(&CardResources::NotRead),
        ["Memory and CPU: not read yet"]
    );
}

#[test]
fn the_card_says_nothing_unless_watching_and_its_switch_are_on() {
    let session = measured_session(100);
    let reading = report(612 * MEGABYTE, 1.0, std::slice::from_ref(&session));
    let off = WidgetResources {
        is_watching: false,
        ..watching(true, Some(reading.clone()))
    };
    let no_process = support::session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now(),
    );

    assert_eq!(off.card(&session), None);
    assert_eq!(watching(false, Some(reading.clone())).card(&session), None);
    assert_eq!(
        watching(true, Some(reading.clone())).card(&no_process),
        None,
        "no process, nothing to read"
    );
    assert_eq!(
        watching(true, None).card(&session),
        Some(CardResources::NotRead)
    );
    let card = watching(true, Some(reading)).card(&session);
    assert!(
        matches!(card, Some(CardResources::Measured { .. })),
        "a reading that holds the session is its card's"
    );
    let text = hover_card_text(&session, now(), &RowLayout::standard(), None, card.as_ref());
    assert!(text.contains("Memory 612 MB"), "{text}");
}

// MARK: - Only here

/// A reading in which Codex's app holds `footprint` bytes in its window and as much in the
/// server its chats run in.
fn report_of_the_app(footprint: u64, sessions: &[SessionSnapshot]) -> ResourceReport {
    let sized = |process_id, parent, name: &str| SampledProcess {
        footprint,
        ..SampledProcess::new(process_id, parent, name)
    };
    let table = ProcessTable {
        hosts: vec![SharedAgentHost {
            process_id: 501,
            source: AgentSource::Codex,
            in_application: true,
        }],
        applications: vec![DesktopApplication::new(500, "ChatGPT")],
        ..ProcessTable::new(
            now(),
            vec![sized(500, 1, "ChatGPT"), sized(501, 500, "codex")],
        )
    };
    resource_attribution::report(&table, sessions, None)
}

/// A thread's own share cannot be known there, but the whole app's can.
#[test]
fn the_card_of_a_thread_in_the_app_ends_with_what_the_whole_app_uses() {
    let thread = app_thread();
    let own = measured_session(100);
    let sessions = [thread.clone(), own.clone()];
    let macos = watching(true, Some(report_of_the_app(300 * MEGABYTE, &sessions)));
    let windows = WidgetResources {
        leaves_app_threads_out: true,
        ..macos.clone()
    };
    let whole = "The app with all its chats: memory 600 MB";

    let lines = |resources: &WidgetResources| {
        resource_card_lines(&resources.card(&thread).expect("the app runs"))
    };
    assert_eq!(
        lines(&macos),
        [
            "Commands only: memory 0 MB",
            "The agent itself runs inside the app",
            whole
        ]
    );
    assert_eq!(lines(&windows), [whole]);
    assert_eq!(windows.figure(&thread), None, "the row keeps silent");

    let unread = WidgetResources {
        report: None,
        ..windows.clone()
    };
    assert_eq!(unread.card(&thread), Some(CardResources::NotRead));
    let switched_off = WidgetResources {
        shows_in_card: false,
        ..windows
    };
    assert_eq!(switched_off.card(&thread), None);
}

/// A terminal's thread in the server terminals share: its commands are its own, and the desktop
/// application's figure is none of its business.
#[test]
fn the_card_of_a_thread_in_the_shared_server_speaks_of_the_server_and_no_app() {
    let mut thread = app_thread();
    thread.client_kind = Some(SessionClientKind::Cli);
    thread.shared_host_process_id = Some(897);
    let macos = watching(
        true,
        Some(report_of_the_app(
            300 * MEGABYTE,
            std::slice::from_ref(&thread),
        )),
    );
    let windows = WidgetResources {
        leaves_app_threads_out: true,
        ..macos.clone()
    };

    assert_eq!(
        resource_card_lines(&macos.card(&thread).expect("a reading was taken")),
        [
            "Commands only: memory 0 MB",
            "The agent itself runs in Codex's shared server"
        ]
    );
    assert_eq!(
        macos.figure(&thread),
        Some(ResourceFigure {
            footprint: 0,
            cpu_load: None
        })
    );
    assert_eq!(windows.card(&thread), None);
    assert_eq!(windows.figure(&thread), None);
}

/// Windows names no session for a command (ADR-0040), so nothing would be a false zero there.
#[test]
fn a_system_that_leaves_app_threads_out_says_nothing_of_them() {
    let session = measured_session(100);
    let reading = report(612 * MEGABYTE, 1.0, std::slice::from_ref(&session));
    let windows = WidgetResources {
        leaves_app_threads_out: true,
        ..watching(true, Some(reading.clone()))
    };
    let macos = watching(true, Some(reading));
    let thread = app_thread();

    assert!(macos.can_measure(&thread) && macos.figure(&thread).is_some());
    assert!(!windows.can_measure(&thread));
    assert_eq!(windows.figure(&thread), None);
    assert_eq!(windows.card(&thread), None);
    assert!(windows.can_measure(&session) && windows.figure(&session).is_some());
}

#[test]
fn a_row_has_a_figure_only_while_watched_and_read() {
    let session = measured_session(100);
    let reading = report(612 * MEGABYTE, 1.0, std::slice::from_ref(&session));

    assert_eq!(
        WidgetResources {
            is_watching: false,
            ..watching(true, Some(reading.clone()))
        }
        .figure(&session),
        None,
        "watching is off"
    );
    assert_eq!(
        watching(false, None).figure(&session),
        None,
        "no reading yet"
    );
    assert_eq!(
        watching(false, Some(reading.clone())).figure(&session),
        Some(ResourceFigure {
            footprint: 612 * MEGABYTE,
            cpu_load: None
        }),
        "the row's figure does not wait for the card's switch"
    );
    assert_eq!(
        watching(true, Some(reading)).figure(&another_session()),
        None,
        "a session the reading does not hold is unknown, not nothing"
    );
}

#[test]
fn a_session_the_reading_does_not_hold_is_not_read_unless_it_is_an_app_thread() {
    let reading = report(MEGABYTE, 0.0, &[measured_session(100)]);
    let resources = watching(true, Some(reading));

    assert_eq!(
        resources.card(&another_session()),
        Some(CardResources::NotRead)
    );
    assert_eq!(
        resources.card(&app_thread()),
        Some(measured(
            SessionResources::new(app_thread().id()),
            AgentSource::Codex
        ))
    );

    let Some(CardResources::Measured {
        session, source, ..
    }) = resources.card(&measured_session(100))
    else {
        panic!("a reading that holds the session is its card's");
    };
    assert_eq!(
        source,
        AgentSource::Claude,
        "the card speaks of the session's own agent"
    );
    assert_eq!(
        session.total.footprint, MEGABYTE,
        "with the reading's own figures"
    );

    let mut closed = app_thread();
    closed.phase = SessionPhase::SessionClosed;
    assert_eq!(
        resources.card(&closed),
        None,
        "a closed thread runs nothing"
    );
    assert_eq!(
        resources.figure(&closed),
        Some(ResourceFigure {
            footprint: 0,
            cpu_load: None
        }),
        "the row asks only whether it is a thread; the template decides whether it is drawn"
    );
}

#[test]
fn a_part_that_holds_nothing_is_not_among_the_heaviest() {
    let session = resources(
        "claude:a",
        vec![
            (ResourcePart::Agent, usage(300, 0)),
            (ResourcePart::FinishedCommands, usage(0, 0)),
        ],
        usage(300, 200),
        None,
    );

    assert_eq!(
        resource_card_lines(&measured(session, AgentSource::Codex)),
        ["Memory 300 MB (200 MB in RAM)"],
        "finished commands hold no memory, so the agent is the only part, and the total again"
    );
}

#[test]
fn the_heaviest_are_three_and_commands_alone_say_no_load_when_none_is_known() {
    let session = resources(
        "claude:a",
        vec![
            (ResourcePart::Agent, usage(100, 0)),
            (ResourcePart::Helper("a-mcp".to_owned()), usage(90, 0)),
            (ResourcePart::Helper("b-mcp".to_owned()), usage(80, 0)),
            (ResourcePart::Commands, usage(70, 0)),
        ],
        usage(340, 300),
        None,
    );
    let commands = resources(
        "codex:t",
        vec![(ResourcePart::Commands, usage(5, 0))],
        usage(5, 0),
        None,
    );

    assert_eq!(
        resource_card_lines(&measured(session, AgentSource::Codex))[1],
        "agent 100 MB · a-mcp 90 MB · b-mcp 80 MB"
    );
    assert_eq!(
        resource_card_lines(&measured(commands, AgentSource::Claude)),
        [
            "Commands only: memory 5 MB",
            "The agent itself runs inside the app"
        ],
        "a thread of the app holds no agent, so it says nothing of subagents either"
    );
}
