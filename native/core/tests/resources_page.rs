//! What the Resources page says.
//!
//! The cases of `ResourcesPaneTests` on the Swift side, under the same names, and the rules
//! those leave open; which case has no pair there is listed in `docs/rust-core-reads.md`.

mod support;

use agent_watch_core::resource_attribution::report;
use agent_watch_core::resources_page::{
    MACHINE_HEADER, MACHINE_NOTE, TITLES, lines, machine_header, machine_note, show_note,
};
use agent_watch_core::settings_pages::IconHome;
use agent_watch_core::{
    DesktopApplication, MachineMemory, MemoryPressure, ProcessTable, ProcessorTicks,
    ResourceReport, ResourceUsage,
};
use support::resources::{MEGABYTE, Sampled, after, marker, process, row, start, table};

const GIGABYTE: u64 = 1 << 30;

fn values(report: Option<&ResourceReport>, is_on: bool, is_reading: bool) -> Vec<String> {
    lines(report, is_on, is_reading)
        .into_iter()
        .map(|line| line.value)
        .collect()
}

fn titles(report: Option<&ResourceReport>, is_on: bool, is_reading: bool) -> Vec<&'static str> {
    lines(report, is_on, is_reading)
        .into_iter()
        .map(|line| line.title)
        .collect()
}

/// A Claude agent of 300 MB, Agent Watch with 83 MB, on a machine of 48 GB with 10 GB in use
/// and four cores; `applications` run beside them.
fn machine_table(
    seconds: u64,
    agent_time: f64,
    own_time: f64,
    busy: u64,
    applications: Vec<DesktopApplication>,
) -> ProcessTable {
    let mut processes = vec![process(100, 1, "claude").megabytes(300).cpu(agent_time)];
    if !applications.is_empty() {
        processes.push(process(50, 1, "Claude").megabytes(600).cpu(agent_time));
    }
    ProcessTable {
        applications,
        agent_watch: Some(ResourceUsage {
            footprint: 83 * MEGABYTE,
            cpu_time: own_time,
            process_count: 1,
            ..ResourceUsage::ZERO
        }),
        machine: Some(MachineMemory {
            physical: 48 * GIGABYTE,
            used: Some(10 * GIGABYTE),
            swap_used: 0,
            swap_total: 0,
            pressure: Some(MemoryPressure::Normal),
        }),
        processor: Some(ProcessorTicks {
            busy,
            total: busy * 4,
            cores: 4,
        }),
        ..table(after(seconds), processes)
    }
}

fn second_report(applications: &[DesktopApplication]) -> ResourceReport {
    let rows = [row("a", 100)];
    let first = report(
        &machine_table(0, 10.0, 1.0, 1000, applications.to_vec()),
        &rows,
        None,
    );
    report(
        &machine_table(5, 12.5, 1.05, 2000, applications.to_vec()),
        &rows,
        Some(&first),
    )
}

/// The same lines whatever the state, so nothing moves when watching is switched.
#[test]
fn lines_stay_put_and_say_why_there_is_no_figure() {
    assert_eq!(titles(None, false, true), TITLES);
    assert_eq!(values(None, false, true), ["Off"; 7]);
    assert_eq!(titles(None, true, true), TITLES);
    assert_eq!(values(None, true, true), ["Reading…"; 7]);
    assert_eq!(
        values(None, true, false),
        ["No session open"; 7],
        "with no row open nothing is read, and the page must not promise a reading"
    );
}

#[test]
fn lines_split_the_machine_into_agents_apps_agent_watch_and_the_rest() {
    assert_eq!(
        values(Some(&second_report(&[])), true, true),
        [
            "10.0 GB of 48.0 GB",
            "100% of 400%",
            "300 MB · 50% CPU",
            "Not running",
            "83 MB · 1% CPU",
            "0 MB",
            "9.6 GB · 49% CPU",
        ]
    );
}

#[test]
fn titles_stand_in_the_order_of_the_page() {
    assert_eq!(
        TITLES,
        [
            "Memory in use",
            "CPU",
            "Agents",
            "Claude and ChatGPT apps",
            "Agent Watch",
            "Left by closed sessions",
            "Everything else",
        ]
    );
    assert_eq!(
        titles(Some(&second_report(&[])), true, true),
        TITLES,
        "a reading does not move a line"
    );
}

/// Off wins over a reading still held: the page says watching is off, not the last numbers.
#[test]
fn off_hides_a_report_still_held() {
    assert_eq!(values(Some(&second_report(&[])), false, true), ["Off"; 7]);
}

/// Without the machine's memory in use only what the rows hold is known; the rest says it was
/// not read, and Agent Watch says what it holds.
#[test]
fn lines_without_the_machine_say_what_was_not_read() {
    let left = process(900, 1, "node")
        .megabytes(700)
        .marked(marker("gone"));
    let table = ProcessTable {
        agent_watch: Some(ResourceUsage {
            footprint: 83 * MEGABYTE,
            ..ResourceUsage::ZERO
        }),
        ..table(
            start(),
            vec![process(100, 1, "claude").megabytes(300), left],
        )
    };

    let first = report(&table, &[row("a", 100)], None);

    assert_eq!(
        values(Some(&first), true, true),
        [
            "Not read", "Not read", "300 MB", "Not read", "83 MB", "700 MB", "Not read",
        ]
    );
}

/// Before a second reading there is no load: the machine's line says it is still reading, and
/// the figures stand without one.
#[test]
fn first_reading_has_memory_and_no_load() {
    let rows = [row("a", 100)];
    let first = report(&machine_table(0, 10.0, 1.0, 1000, Vec::new()), &rows, None);

    assert_eq!(
        values(Some(&first), true, true),
        [
            "10.0 GB of 48.0 GB",
            "Reading…",
            "300 MB",
            "Not running",
            "83 MB",
            "0 MB",
            "9.6 GB",
        ]
    );
}

/// What a closed session left is its own line, not part of everything else.
#[test]
fn what_closed_sessions_left_has_its_own_line() {
    let mut table = machine_table(0, 10.0, 1.0, 1000, Vec::new());
    table.processes.push(
        process(900, 1, "node")
            .megabytes(700)
            .marked(marker("gone")),
    );

    let first = report(&table, &[row("a", 100)], None);

    let values = values(Some(&first), true, true);
    assert_eq!(values.get(5).map(String::as_str), Some("700 MB"));
    assert_eq!(values.get(6).map(String::as_str), Some("8.9 GB"));
}

#[test]
fn a_running_application_shows_its_figure_and_agent_watch_unread_says_so() {
    let mut report = second_report(&[DesktopApplication::new(50, "Claude.app")]);
    report.agent_watch = None;

    let values = values(Some(&report), true, true);

    assert_eq!(values.get(3).map(String::as_str), Some("600 MB · 50% CPU"));
    assert_eq!(values.get(4).map(String::as_str), Some("Not read"));
}

#[test]
fn the_note_under_the_switches_says_what_to_do_in_both_states() {
    assert_eq!(
        show_note(true),
        "A row shows its own figures as a part: add Memory & CPU in Rows."
    );
    assert_eq!(
        show_note(false),
        "Turn on watching above to show the figures."
    );
}

/// Windows only: the machine's group names the PC and says what Windows counts as memory and CPU.
#[test]
fn the_machine_group_names_the_pc_where_the_icon_lives_in_a_tray() {
    assert_eq!(machine_header(IconHome::MenuBar), MACHINE_HEADER);
    assert_eq!(machine_note(IconHome::MenuBar), MACHINE_NOTE);
    assert_eq!(machine_header(IconHome::Tray), "This PC now");
    assert!(machine_note(IconHome::Tray).contains("Task Manager"));
    assert!(!machine_note(IconHome::Tray).contains("Activity Monitor"));
}
