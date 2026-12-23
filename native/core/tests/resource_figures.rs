//! The figure the menu shows beside its summary, and how every figure is written.
//!
//! The cases of `ResourceFiguresTests` on the Swift side, under the same names, and the rules
//! those leave open; which case has no pair there is listed in `docs/rust-core-plan.md`.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::process::{AgentProcessRules, CodexProcessRules};
use agent_watch_core::resource_attribution::report;
use agent_watch_core::resource_figures::format;
use agent_watch_core::{
    AgentSource, DesktopApplication, MachineFigure, MachineMemory, MemoryPressure, ProcessTable,
    ProcessorTicks, ResourceFigure, ResourcePart, ResourceUsage, SessionClientKind,
    SessionResources, SessionSnapshot, SharedAgentHost,
};
use support::resources::{
    MEGABYTE, Sampled, after, assert_close, at_index, codex_host, codex_marker, footprint, helper,
    marker, process, row, start, table, table_with_hosts, thread,
};

const GIGABYTE: u64 = 1 << 30;

/// An idle row of Codex in a terminal, whose agent is the process `process_id`.
fn codex_row(label: &str, process_id: i32) -> SessionSnapshot {
    let mut row = thread(label, AgentSource::Codex);
    row.agent_process_id = Some(process_id);
    row
}

fn figure(megabytes: u64, cpu_load: Option<f64>) -> ResourceFigure {
    ResourceFigure {
        footprint: megabytes * MEGABYTE,
        cpu_load,
    }
}

/// Rows and hosts with everything they run count; an orphan that names a closed row does not
/// — it belongs to no agent the person can see.
#[test]
fn agents_figure_holds_rows_and_hosts_and_leaves_out_what_no_row_answers_to() {
    let table = table_with_hosts(
        start(),
        vec![
            process(100, 1, "claude").megabytes(300),
            process(101, 100, "plata-mcp").megabytes(200),
            process(500, 1, "codex").megabytes(1000),
            process(501, 500, "plata-mcp")
                .megabytes(400)
                .in_folder("/p"),
            process(900, 1, "node")
                .megabytes(700)
                .marked(marker("gone")),
        ],
        &[codex_host(500)],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.agents().footprint, 1900 * MEGABYTE);
    assert_eq!(report.totals.unattributed.footprint, 700 * MEGABYTE);
    assert_eq!(
        report.agents().cpu_load,
        None,
        "the first report has nothing to count load from"
    );
}

#[test]
fn agents_load_is_every_rows_and_hosts_load_together() {
    let sessions = [row("a", 100)];
    let hosts = [codex_host(500)];
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(500, 1, "codex").cpu(50.0),
            ],
            &hosts,
        ),
        &sessions,
        None,
    );

    let second = report(
        &table_with_hosts(
            after(5),
            vec![
                process(100, 1, "claude").cpu(12.0),
                process(500, 1, "codex").cpu(55.0),
            ],
            &hosts,
        ),
        &sessions,
        Some(&first),
    );

    assert_close(second.agents().cpu_load, 1.4, 0.0001);
}

#[test]
fn agent_watch_counts_its_own_load_apart_from_the_agents() {
    let own_table = |seconds: u64, own_time: f64| ProcessTable {
        agent_watch: Some(ResourceUsage {
            footprint: 83 * MEGABYTE,
            cpu_time: own_time,
            process_count: 1,
            ..ResourceUsage::ZERO
        }),
        ..table(after(seconds), Vec::new())
    };
    let first = report(&own_table(0, 100.0), &[], None);

    let second = report(&own_table(5, 100.1), &[], Some(&first));

    assert_eq!(first.agent_watch_load, None);
    assert_close(second.agent_watch_load, 0.02, 0.0001);
    assert_eq!(
        second.agents().footprint,
        0,
        "Agent Watch is not one of the agents"
    );
}

/// The window, the server with its MCP server and the thread's command are one application to a
/// person; Claude's application, a Codex in a terminal and its commands are not that one.
#[test]
fn codex_application_is_its_windows_its_server_and_its_chats_commands() {
    let sessions = [
        thread("t1", AgentSource::Codex),
        at_index(codex_row("cli", 700), 1),
        at_index(row("a", 100), 2),
    ];
    let table_at = |seconds: u64, busy: f64| ProcessTable {
        applications: vec![
            DesktopApplication::new(50, "Claude.app"),
            DesktopApplication::new(400, "ChatGPT.app"),
        ],
        ..table_with_hosts(
            after(seconds),
            vec![
                process(50, 1, "Claude").megabytes(900),
                process(100, 50, "claude").megabytes(300),
                process(400, 1, "ChatGPT").megabytes(200).cpu(busy),
                process(500, 400, "codex").megabytes(1000).cpu(busy),
                process(501, 500, "plata-mcp").megabytes(400),
                process(502, 500, "zsh").megabytes(2),
                process(503, 502, "go")
                    .megabytes(40)
                    .cpu(busy)
                    .marked(codex_marker("t1")),
                process(700, 1, "codex").megabytes(150),
                process(701, 700, "zsh").megabytes(7),
            ],
            &[codex_host(500)],
        )
    };

    let first = report(&table_at(0, 0.0), &sessions, None);
    assert_eq!(first.codex_application(), Some(figure(1642, None)));

    let second = report(&table_at(5, 1.0), &sessions, Some(&first));
    let whole = second.codex_application().expect("it runs");
    assert_eq!(whole.footprint, 1642 * MEGABYTE);
    assert_close(whole.cpu_load, 0.6, 0.0001);
}

#[test]
fn codex_application_is_unknown_while_it_does_not_run() {
    let table = table(start(), vec![process(700, 1, "codex").megabytes(150)]);

    let report = report(&table, &[codex_row("cli", 700)], None);

    assert_eq!(report.codex_application(), None);
}

/// Each name the rules give Codex's application is one the whole figure counts.
#[test]
fn every_place_of_codex_application_is_counted_under_its_name() {
    for path in [
        "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT",
        "/Applications/Codex.app/Contents/MacOS/Codex",
        r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
    ] {
        let name = CodexProcessRules
            .desktop_application(path)
            .expect("Codex's application");
        let table = ProcessTable {
            applications: vec![DesktopApplication::new(400, name)],
            ..table(start(), vec![process(400, 1, "ChatGPT").megabytes(200)])
        };
        assert_eq!(
            report(&table, &[], None).codex_application(),
            Some(figure(200, None)),
            "{path}"
        );
    }
}

/// The desktop application runs its agents' sessions and its own chat under one tree. A
/// session there is its row's; everything else under the application — windows, the chat's
/// MCP servers — is the application's, from each of its processes at the top of the tree.
#[test]
fn application_keeps_what_no_row_claims_and_rows_under_it_stay_theirs() {
    let table_at = |seconds: u64, app_time: f64, busy: u64, total: u64| ProcessTable {
        applications: vec![
            DesktopApplication::new(50, "Claude.app"),
            DesktopApplication::new(60, "Claude.app"),
        ],
        agent_watch: Some(ResourceUsage {
            footprint: 80 * MEGABYTE,
            cpu_time: 1.0,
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
            total,
            cores: 10,
        }),
        ..table(
            after(seconds),
            vec![
                process(50, 1, "Claude").megabytes(600).cpu(app_time),
                process(51, 50, "disclaimer").megabytes(1),
                process(52, 51, "plata-mcp").megabytes(200),
                process(53, 50, "disclaimer").megabytes(1),
                process(100, 53, "claude").megabytes(300),
                process(101, 100, "plata-mcp").megabytes(200),
                process(60, 1, "chrome_crashpad_handler").megabytes(3),
            ],
        )
    };
    let sessions = [row("a", 100)];
    let first = report(&table_at(0, 10.0, 1000, 4000), &sessions, None);

    let second = report(&table_at(5, 11.0, 1300, 5000), &sessions, Some(&first));

    assert_eq!(second.sessions["claude:a"].total.footprint, 500 * MEGABYTE);
    let names: Vec<&str> = second
        .applications
        .iter()
        .map(|application| application.name.as_str())
        .collect();
    assert_eq!(names, ["Claude.app"]);
    let application = &second.applications[0];
    assert_eq!(application.total.footprint, 805 * MEGABYTE);
    assert_eq!(application.total.process_count, 5);
    assert_close(application.cpu_load, 0.2, 0.0001);

    let machine = second.machine_figure().expect("the memory in use is known");
    // 300 of 1000 ticks busy on 10 cores.
    assert_close(machine.load, 3.0, 0.0001);
    assert_eq!(machine.applications.footprint, 805 * MEGABYTE);
    assert_eq!(
        machine.agents.footprint
            + machine.applications.footprint
            + machine.agent_watch.map_or(0, |own| own.footprint)
            + machine.left_behind.footprint
            + machine.everything_else.footprint,
        machine.used,
        "the parts add up to what is in use"
    );
}

/// Compressed and swapped memory count whole in a footprint, so the parts can outgrow what is
/// in use; the rest is then nothing, never a wrapped-around number.
#[test]
fn everything_else_is_nothing_when_the_parts_outgrow_what_is_in_use() {
    let table = ProcessTable {
        machine: Some(MachineMemory {
            physical: 8 * GIGABYTE,
            used: Some(2 * GIGABYTE),
            swap_used: 0,
            swap_total: 0,
            pressure: Some(MemoryPressure::Warning),
        }),
        ..table(start(), vec![process(100, 1, "claude").megabytes(3000)])
    };

    let report = report(&table, &[row("a", 100)], None);

    let machine = report.machine_figure().expect("the memory in use is known");
    assert_eq!(machine.everything_else.footprint, 0);
    assert_eq!(machine.load, None);
}

/// The card names the three parts that hold the most memory. Finished commands hold none and
/// are left out; equal parts keep one order from report to report.
#[test]
fn heaviest_parts_skip_what_holds_no_memory_and_keep_one_order_for_ties() {
    let session = SessionResources {
        parts: BTreeMap::from([
            (ResourcePart::Agent, footprint(237)),
            (helper("plata-mcp"), footprint(238)),
            (helper("github"), footprint(6)),
            (ResourcePart::Commands, footprint(6)),
            (
                ResourcePart::FinishedCommands,
                ResourceUsage {
                    cpu_time: 40.0,
                    ..ResourceUsage::ZERO
                },
            ),
        ]),
        total: footprint(487),
        cpu_load: Some(0.3),
        ..SessionResources::new("claude:a")
    };

    let heaviest: Vec<&str> = session
        .heaviest_parts(3)
        .into_iter()
        .map(|(part, _)| format::name(part))
        .collect();
    assert_eq!(heaviest, ["plata-mcp", "agent", "commands"]);
    assert_eq!(
        session.heaviest_parts(10).len(),
        4,
        "finished commands hold no memory"
    );
    assert_eq!(session.figure(), figure(487, Some(0.3)));
    assert!(session.has_agent_process());
}

/// The server terminals share is not the application, and neither are its threads' commands: the
/// figure of `ChatGPT.app` holds what a person would quit with it.
#[test]
fn codex_application_leaves_out_the_server_terminals_share() {
    let mut served = at_index(thread("t2", AgentSource::Codex), 1);
    served.client_kind = Some(SessionClientKind::Cli);
    served.shared_host_process_id = Some(600);
    let table = table_with_hosts(
        after(0),
        vec![
            process(500, 1, "codex").megabytes(1000),
            process(501, 500, "go")
                .megabytes(40)
                .marked(codex_marker("t1")),
            process(600, 1, "codex").megabytes(300),
            process(601, 600, "go")
                .megabytes(70)
                .marked(codex_marker("t2")),
        ],
        &[
            codex_host(500),
            SharedAgentHost {
                in_application: false,
                ..codex_host(600)
            },
        ],
    );

    let report = report(&table, &[thread("t1", AgentSource::Codex), served], None);

    assert_eq!(report.codex_application(), Some(figure(1040, None)));
    assert_eq!(report.sessions["codex:t2"].figure(), figure(70, None));
    assert!(report.sessions["codex:t2"].in_shared_server);
    assert!(!report.sessions["codex:t1"].in_shared_server);
    assert_eq!(report.hosts.len(), 2);
}

/// A thread of a shared host has only its commands: the agent is the host's process.
#[test]
fn a_thread_without_its_own_agent_process_says_so() {
    let thread = SessionResources {
        parts: BTreeMap::from([(ResourcePart::Commands, footprint(43))]),
        total: footprint(43),
        ..SessionResources::new("codex:t")
    };

    assert!(!thread.has_agent_process());
}

#[test]
fn figures_are_written_as_activity_monitor_writes_them() {
    assert_eq!(format::percent(1.4), "140%");
    assert_eq!(format::memory(830 * MEGABYTE), "830 MB");
    assert_eq!(format::memory(3482 * MEGABYTE), "3.4 GB");
    assert_eq!(format::load(1.4), "140% CPU");
    assert_eq!(format::load(-0.1), "0% CPU");
    assert_eq!(format::short(figure(3482, Some(1.4))), "3.4 GB · 140% CPU");
    assert_eq!(format::short(figure(830, None)), "830 MB");
    assert_eq!(
        format::spoken(figure(830, Some(0.25))),
        "Agents use 830 MB of memory and 25% CPU"
    );
    assert_eq!(format::share(3.1, Some(14)), "310% of 1400%");
    assert_eq!(
        format::memory_in_use(&machine_with(5 * GIGABYTE, Some(MemoryPressure::Warning))),
        "37.4 GB of 48.0 GB · 5.0 GB swap · pressure high"
    );
}

/// A machine with 37.4 of its 48 GB in use.
fn machine_with(swap_used: u64, pressure: Option<MemoryPressure>) -> MachineFigure {
    let nothing = figure(0, None);
    MachineFigure {
        physical: 48 * GIGABYTE,
        used: 38298 * MEGABYTE,
        swap_used,
        pressure,
        cores: Some(14),
        load: Some(3.1),
        agents: nothing,
        applications: nothing,
        agent_watch: None,
        left_behind: nothing,
        everything_else: nothing,
    }
}

/// What a session runs is the agent's weight as much as the agent's own process: its commands
/// and what it left running count beside the figure in the menu.
#[test]
fn the_agents_figure_counts_commands_and_what_a_live_row_left_running() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude").megabytes(300),
            process(101, 100, "zsh").megabytes(20),
            process(200, 1, "node").megabytes(50).marked(marker("a")),
        ],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.agents().footprint, 370 * MEGABYTE);
}

#[test]
fn a_machine_whose_memory_in_use_could_not_be_read_has_no_figure() {
    let at = |machine| ProcessTable {
        machine,
        ..table(start(), Vec::new())
    };
    let unread = MachineMemory {
        physical: 48 * GIGABYTE,
        used: None,
        swap_used: 0,
        swap_total: 0,
        pressure: None,
    };

    assert_eq!(report(&at(None), &[], None).machine_figure(), None);
    assert_eq!(report(&at(Some(unread)), &[], None).machine_figure(), None);
}

/// The processor time each had used at one reading, and the machine's busy ticks.
struct Reading {
    agent: f64,
    application: f64,
    agent_watch: f64,
    busy_ticks: u64,
}

/// The machine's figure from two readings five seconds and 1000 ticks apart. The machine has
/// ten cores, 10 of its 48 GB in use, 2 GB of swap and critical pressure; on it are an agent
/// of 300 MB, a desktop application of 600 MB, Agent Watch with 80 MB, and 700 MB a closed
/// session left.
fn machine_between(before: &Reading, now: &Reading) -> MachineFigure {
    let at = |moment, reading: &Reading, total| ProcessTable {
        applications: vec![DesktopApplication::new(50, "Claude.app")],
        agent_watch: Some(ResourceUsage {
            footprint: 80 * MEGABYTE,
            cpu_time: reading.agent_watch,
            process_count: 1,
            ..ResourceUsage::ZERO
        }),
        machine: Some(MachineMemory {
            physical: 48 * GIGABYTE,
            used: Some(10 * GIGABYTE),
            swap_used: 2 * GIGABYTE,
            swap_total: 4 * GIGABYTE,
            pressure: Some(MemoryPressure::Critical),
        }),
        processor: Some(ProcessorTicks {
            busy: reading.busy_ticks,
            total,
            cores: 10,
        }),
        ..table(
            moment,
            vec![
                process(100, 1, "claude").megabytes(300).cpu(reading.agent),
                process(50, 1, "Claude")
                    .megabytes(600)
                    .cpu(reading.application),
                process(900, 1, "node")
                    .megabytes(700)
                    .marked(marker("gone")),
            ],
        )
    };
    let sessions = [row("a", 100)];
    let first = report(&at(start(), before, 4000), &sessions, None);
    report(&at(after(5), now, 5000), &sessions, Some(&first))
        .machine_figure()
        .expect("the memory in use is known")
}

/// The Resources page shows who the machine's load and memory go to. What nobody is counted
/// for is the rest, so every part named takes its share off it.
#[test]
fn the_machines_load_and_memory_are_split_between_every_part_and_the_rest() {
    // 300 of 1000 ticks busy on 10 cores: three cores.
    let machine = machine_between(
        &Reading {
            agent: 10.0,
            application: 20.0,
            agent_watch: 1.0,
            busy_ticks: 1000,
        },
        &Reading {
            agent: 12.0,
            application: 21.0,
            agent_watch: 1.5,
            busy_ticks: 1300,
        },
    );

    assert_close(machine.load, 3.0, 0.0001);
    assert_close(machine.agents.cpu_load, 0.4, 0.0001);
    assert_close(machine.applications.cpu_load, 0.2, 0.0001);
    assert_close(
        machine.agent_watch.and_then(|own| own.cpu_load),
        0.1,
        0.0001,
    );
    assert_close(machine.everything_else.cpu_load, 2.3, 0.0001);
    assert_eq!(machine.left_behind, figure(700, None));
    assert_eq!(
        machine.everything_else.footprint,
        10 * GIGABYTE - (300 + 600 + 80 + 700) * MEGABYTE
    );
    assert_eq!(machine.cores, Some(10));
    assert_eq!(machine.swap_used, 2 * GIGABYTE);
    assert_eq!(machine.pressure, Some(MemoryPressure::Critical));
}

/// The processes' time and the machine's ticks are read at different instants, so the parts
/// can outgrow the whole; the rest is then idle, never a load below nothing.
#[test]
fn the_rest_of_the_load_is_nothing_when_the_parts_outgrow_the_machines() {
    // 20 of 1000 ticks busy on 10 cores: a fifth of a core, and the agent alone used more.
    let machine = machine_between(
        &Reading {
            agent: 10.0,
            application: 20.0,
            agent_watch: 1.0,
            busy_ticks: 1000,
        },
        &Reading {
            agent: 12.0,
            application: 20.0,
            agent_watch: 1.0,
            busy_ticks: 1020,
        },
    );

    assert_close(machine.load, 0.2, 0.0001);
    assert_eq!(machine.everything_else.cpu_load, Some(0.0));
}

#[test]
fn a_figure_leaves_out_what_there_is_nothing_to_say_about() {
    assert_eq!(format::memory(1023 * MEGABYTE), "1023 MB");
    assert_eq!(format::memory(1024 * MEGABYTE), "1.0 GB");
    assert_eq!(format::share(3.1, None), "310%");
    assert_eq!(
        format::spoken(figure(830, None)),
        "Agents use 830 MB of memory"
    );
    assert_eq!(
        format::memory_in_use(&machine_with(0, Some(MemoryPressure::Normal))),
        "37.4 GB of 48.0 GB"
    );
    assert_eq!(
        format::memory_in_use(&machine_with(0, None)),
        "37.4 GB of 48.0 GB"
    );
    assert_eq!(
        format::memory_in_use(&machine_with(0, Some(MemoryPressure::Critical))),
        "37.4 GB of 48.0 GB · pressure critical"
    );
}

#[test]
fn every_part_of_a_session_has_a_name_a_card_can_show() {
    let names = [
        ResourcePart::Agent,
        helper("plata-mcp"),
        ResourcePart::Commands,
        ResourcePart::FinishedCommands,
        ResourcePart::Orphans,
    ]
    .map(|part| format::name(&part).to_owned());

    assert_eq!(
        names,
        [
            "agent",
            "plata-mcp",
            "commands",
            "finished commands",
            "left running"
        ]
    );
}
