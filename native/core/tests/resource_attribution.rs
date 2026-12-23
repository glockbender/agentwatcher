//! Which session a process's memory and processor time belong to, and how the time becomes a
//! load.
//!
//! The cases of `ResourceAttributionTests` on the Swift side, under the same names, and the
//! rules those leave open; which case has no pair there is listed in
//! `docs/rust-core-plan.md`. The rules are listed on `resource_attribution`.

mod support;

use std::collections::BTreeSet;

use agent_watch_core::resource_attribution::{report, root_process_ids, root_process_ids_of_all};
use agent_watch_core::{
    AgentSource, DesktopApplication, HostPart, ProcessTable, ProcessorTicks, ResourcePart,
    ResourceReport, ResourceUsage, SessionSnapshot, SharedAgentHost,
};
use support::resources::{
    MEGABYTE, Sampled, after, assert_close, at_index, closed, codex_host, codex_marker, helper,
    marker, process, row, start, table, table_with_hosts, thread, usage,
};

fn host_helper(name: &str, folder: &str) -> HostPart {
    HostPart::Helper {
        name: name.to_owned(),
        working_directory: Some(folder.to_owned()),
    }
}

fn load_of(report: &ResourceReport, session: &str) -> Option<f64> {
    report.sessions.get(session)?.cpu_load
}

fn load_of_the_host(report: &ResourceReport) -> Option<f64> {
    report.hosts.first()?.cpu_load
}

/// The report of `second`, counted from the report of `first`.
fn second_report(
    first: (&ProcessTable, &[SessionSnapshot]),
    second: (&ProcessTable, &[SessionSnapshot]),
) -> ResourceReport {
    let before = report(first.0, first.1, None);
    report(second.0, second.1, Some(&before))
}

fn parts_of<'a>(report: &'a ResourceReport, session: &str) -> Vec<&'a ResourcePart> {
    report.sessions[session].parts.keys().collect()
}

// MARK: - Parts of a session

#[test]
fn session_splits_into_agent_helpers_commands_and_finished_commands() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude")
                .megabytes(237)
                .cpu(600.0)
                .finished(30.0),
            process(101, 100, "plata-mcp").megabytes(200).cpu(20.0),
            process(102, 101, "node").megabytes(10).cpu(1.0),
            process(103, 100, "zsh").megabytes(2).cpu(1.0),
            process(104, 103, "go").megabytes(50).cpu(40.0),
        ],
    );

    let report = report(&table, &[row("a", 100)], None);
    let session = &report.sessions["claude:a"];

    assert_eq!(
        session.parts.get(&ResourcePart::Agent),
        Some(&usage(237, 600.0, 1))
    );
    assert_eq!(
        session.parts.get(&helper("plata-mcp")),
        Some(&usage(210, 21.0, 2))
    );
    assert_eq!(
        session.parts.get(&ResourcePart::Commands),
        Some(&usage(52, 41.0, 2))
    );
    assert_eq!(
        session.parts.get(&ResourcePart::FinishedCommands),
        Some(&usage(0, 30.0, 0))
    );
    assert_eq!(session.total, usage(499, 692.0, 5));
    assert_eq!(
        session.cpu_load, None,
        "a first report has nothing to measure a load against"
    );
}

/// A `claude -p` started from a session's shell inherits that session's marker. Its own
/// commands are still its own: the nearest root above a process decides, not the marker.
#[test]
fn nested_row_keeps_its_processes_though_they_inherited_the_parents_marker() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude").megabytes(200),
            process(101, 100, "zsh").megabytes(2).marked(marker("a")),
            process(102, 101, "claude")
                .megabytes(150)
                .marked(marker("a")),
            process(103, 102, "zsh").megabytes(3).marked(marker("a")),
        ],
    );

    let report = report(&table, &[row("a", 100), at_index(row("b", 102), 1)], None);

    let outer = &report.sessions["claude:a"];
    let nested = &report.sessions["claude:b"];
    assert_eq!(outer.total.process_count, 2);
    assert_eq!(outer.parts[&ResourcePart::Commands].footprint, 2 * MEGABYTE);
    assert_eq!(nested.parts[&ResourcePart::Agent].footprint, 150 * MEGABYTE);
    assert_eq!(
        nested.parts[&ResourcePart::Commands].footprint,
        3 * MEGABYTE
    );
}

#[test]
fn an_agent_that_reaped_nothing_has_no_finished_commands() {
    let table = table(start(), vec![process(100, 1, "claude").cpu(3.0)]);

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(parts_of(&report, "claude:a"), [&ResourcePart::Agent]);
}

/// The names are spelled here and not taken from the code: these are the shells both agents
/// start, and a name missing from the code would turn every command of that shell into a
/// helper.
#[test]
fn a_child_of_an_agent_is_a_command_when_it_is_a_shell_and_a_helper_otherwise() {
    let shells = [
        "sh",
        "bash",
        "zsh",
        "fish",
        "dash",
        "ksh",
        "tcsh",
        "csh",
        "powershell",
        "pwsh",
        "PowerShell",
    ];
    let mut processes = vec![process(100, 1, "claude")];
    for (number, shell) in (101..).zip(shells) {
        processes.push(process(number, 100, shell));
    }
    processes.push(process(200, 100, "zsh-helper"));
    processes.push(process(201, 100, "python3"));

    let report = report(&table(start(), processes), &[row("a", 100)], None);

    let session = &report.sessions["claude:a"];
    assert_eq!(session.parts[&ResourcePart::Commands].process_count, 11);
    assert_eq!(session.parts[&helper("zsh-helper")].process_count, 1);
    assert_eq!(session.parts[&helper("python3")].process_count, 1);
}

/// Windows only. Claude Code runs its `PowerShell` tool through `cmd`, and an npm program
/// installed as a `.cmd` file, as most MCP servers are, runs under `cmd` too.
#[test]
fn a_command_prompt_is_a_command_only_with_a_shell_right_under_it() {
    let under = |parent: i32| {
        vec![
            process(parent + 1, parent, "cmd").megabytes(3),
            process(parent + 2, parent + 1, "conhost").megabytes(1),
            process(parent + 3, parent + 1, "powershell").megabytes(60),
            process(parent + 4, parent + 3, "cargo").megabytes(20),
            process(parent + 11, parent, "Cmd").megabytes(4),
            process(parent + 12, parent + 11, "node").megabytes(90),
            process(parent + 13, parent + 12, "bash").megabytes(5),
        ]
    };
    let mut processes = vec![process(100, 1, "claude"), process(500, 1, "codex")];
    processes.extend(under(100));
    processes.extend(under(500));

    let report = report(
        &table_with_hosts(start(), processes, &[codex_host(500)]),
        &[row("a", 100)],
        None,
    );

    let session = &report.sessions["claude:a"];
    assert_eq!(
        session.parts[&ResourcePart::Commands].footprint,
        84 * MEGABYTE
    );
    assert_eq!(session.parts[&helper("Cmd")].footprint, 99 * MEGABYTE);
    let host = &report.hosts[0];
    assert_eq!(
        host.parts[&HostPart::UnclaimedCommands].footprint,
        84 * MEGABYTE
    );
    let server = HostPart::Helper {
        name: "Cmd".to_owned(),
        working_directory: None,
    };
    assert_eq!(host.parts[&server].footprint, 99 * MEGABYTE);
}

/// Two rows can name one process — one terminal seen twice. The row that arrived first has
/// it, whatever order the rows are handed in.
#[test]
fn a_process_two_rows_name_belongs_to_the_one_that_arrived_first() {
    let table = table(start(), vec![process(100, 1, "claude")]);

    let report = report(
        &table,
        &[at_index(row("late", 100), 1), row("early", 100)],
        None,
    );

    assert_eq!(report.sessions.keys().collect::<Vec<_>>(), ["claude:early"]);
}

// MARK: - Orphans

#[test]
fn orphan_belongs_to_the_row_its_marker_names_and_takes_its_children_along() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude").megabytes(200),
            process(200, 1, "node").megabytes(80).marked(marker("a")),
            process(201, 200, "node").megabytes(20),
        ],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(
        report.sessions["claude:a"]
            .parts
            .get(&ResourcePart::Orphans),
        Some(&usage(100, 0.0, 2))
    );
    assert_eq!(report.totals.orphans.process_count, 2);
}

#[test]
fn orphan_of_a_closed_or_unknown_row_is_unattributed() {
    let table = table(
        start(),
        vec![
            process(300, 1, "node")
                .megabytes(10)
                .marked(marker("closed")),
            process(301, 1, "node")
                .megabytes(20)
                .marked(marker("nobody")),
            process(302, 1, "claude").megabytes(30),
        ],
    );

    let report = report(&table, &[closed(row("closed", 302))], None);

    assert!(
        report.sessions.is_empty(),
        "a closed row is neither a root nor a marker's answer"
    );
    assert_eq!(report.totals.unattributed, usage(60, 0.0, 3));
}

/// The engine sends a copy's events to the row it continues; a marker naming the copy goes
/// the same way.
#[test]
fn marker_of_a_copy_resolves_to_the_row_it_continues() {
    let mut original = row("a", 100);
    original.continued_by = Some(vec!["a-copy".to_owned()]);
    let table = table(
        start(),
        vec![
            process(200, 1, "node")
                .megabytes(5)
                .marked(marker("a-copy")),
        ],
    );

    let report = report(&table, &[original], None);

    assert_eq!(
        report.sessions["claude:a"].parts[&ResourcePart::Orphans].process_count,
        1
    );
}

#[test]
fn a_marker_names_the_row_of_that_label_before_a_row_that_continues_it() {
    let mut continued = row("a", 100);
    continued.continued_by = Some(vec!["b".to_owned()]);
    let table = table(
        start(),
        vec![
            process(100, 1, "claude"),
            process(102, 1, "claude"),
            process(200, 1, "node").marked(marker("b")),
        ],
    );

    let report = report(&table, &[continued, at_index(row("b", 102), 1)], None);

    assert_eq!(
        parts_of(&report, "claude:b"),
        [&ResourcePart::Agent, &ResourcePart::Orphans]
    );
    assert_eq!(parts_of(&report, "claude:a"), [&ResourcePart::Agent]);
}

/// A process can carry two markers: one agent started from inside the other. The one a live
/// row answers to is the one that names it.
#[test]
fn of_two_markers_the_one_a_live_row_answers_to_names_the_process() {
    let table = table(
        start(),
        vec![
            process(200, 1, "node")
                .marked(marker("gone"))
                .marked(codex_marker("t1")),
        ],
    );

    let report = report(&table, &[thread("t1", AgentSource::Codex)], None);

    assert_eq!(parts_of(&report, "codex:t1"), [&ResourcePart::Orphans]);
}

/// The first process with a marker decides for the subtree, a live row or not: what hangs
/// under a closed session's orphan is that session's too.
#[test]
fn the_marker_at_the_top_of_a_subtree_decides_though_no_row_answers_to_it() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude"),
            process(200, 1, "node").marked(marker("gone")),
            process(201, 200, "node").marked(marker("a")),
        ],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.totals.unattributed.process_count, 2);
    assert_eq!(parts_of(&report, "claude:a"), [&ResourcePart::Agent]);
}

/// Of the markers in a subtree, the one nearest its top names the row, and of two as near,
/// the one the sampler listed first. What hangs below goes with the top whatever it is
/// marked with itself.
#[test]
fn the_first_marker_of_a_subtree_is_the_nearest_to_its_top_and_then_the_first_listed() {
    let rows = [
        row("a", 100),
        at_index(row("b", 102), 1),
        at_index(row("c", 104), 2),
    ];
    let table = table(
        start(),
        vec![
            process(100, 1, "claude"),
            process(102, 1, "claude"),
            process(104, 1, "claude"),
            // Nearest the top: `b`, though `a` is listed before it, a step further down.
            process(200, 1, "node"),
            process(201, 200, "node"),
            process(202, 201, "node").marked(marker("a")),
            process(203, 200, "node").marked(marker("b")),
            // As near: `c`, listed first, though its process number is the larger.
            process(300, 1, "node"),
            process(302, 300, "node").marked(marker("c")),
            process(301, 300, "node").marked(marker("a")),
        ],
    );

    let report = report(&table, &rows, None);

    let orphans = |session: &str| report.sessions[session].parts[&ResourcePart::Orphans];
    assert_eq!(orphans("claude:b").process_count, 4);
    assert_eq!(orphans("claude:c").process_count, 3);
    assert_eq!(parts_of(&report, "claude:a"), [&ResourcePart::Agent]);
}

/// What is under the root of a row, a host or an application is theirs, so a marker found
/// there says nothing about the process above the root.
#[test]
fn a_marker_under_another_root_names_nothing_above_it() {
    let table = ProcessTable {
        applications: vec![DesktopApplication::new(50, "Claude.app")],
        ..table_with_hosts(
            start(),
            vec![
                process(100, 1, "claude"),
                process(200, 1, "node"),
                process(102, 200, "claude").marked(marker("a")),
                process(210, 1, "node"),
                process(500, 210, "codex").marked(marker("a")),
                process(220, 1, "node"),
                process(50, 220, "Claude").marked(marker("a")),
            ],
            &[codex_host(500)],
        )
    };

    let report = report(&table, &[row("a", 100), at_index(row("b", 102), 1)], None);

    assert_eq!(report.totals.unattributed.process_count, 3);
    assert_eq!(parts_of(&report, "claude:a"), [&ResourcePart::Agent]);
}

// MARK: - A shared host

/// The shell under the shared host shows no environment, and the thread's identifier is on
/// the command under it.
#[test]
fn host_splits_commands_by_thread_and_groups_helpers_by_folder() {
    let table = table_with_hosts(
        start(),
        vec![
            process(500, 1, "codex")
                .megabytes(1100)
                .cpu(100.0)
                .finished(900.0),
            process(501, 500, "zsh").megabytes(2).cpu(1.0),
            process(502, 501, "go")
                .megabytes(40)
                .cpu(9.0)
                .marked(codex_marker("t1")),
            process(503, 500, "plata-mcp")
                .megabytes(300)
                .in_folder("/p/agent-watch"),
            process(504, 500, "plata-mcp")
                .megabytes(310)
                .in_folder("/p/agent-watch"),
            process(505, 500, "plata-mcp")
                .megabytes(290)
                .in_folder("/p/devx"),
            process(506, 500, "zsh").megabytes(2),
            process(507, 500, "zsh").megabytes(2),
            process(508, 507, "python3")
                .megabytes(30)
                .marked(codex_marker("t2")),
        ],
        &[codex_host(500)],
    );

    let report = report(
        &table,
        &[
            thread("t1", AgentSource::Codex),
            closed(at_index(thread("t2", AgentSource::Codex), 1)),
        ],
        None,
    );
    let host = &report.hosts[0];

    assert_eq!(
        report.sessions["codex:t1"]
            .parts
            .get(&ResourcePart::Commands),
        Some(&usage(42, 10.0, 2))
    );
    assert_eq!(
        host.parts.get(&HostPart::Host),
        Some(&usage(1100, 1000.0, 1))
    );
    assert_eq!(
        host.parts[&host_helper("plata-mcp", "/p/agent-watch")].footprint,
        610 * MEGABYTE
    );
    assert_eq!(
        host.parts[&host_helper("plata-mcp", "/p/devx")].process_count,
        1
    );
    assert_eq!(
        host.parts.get(&HostPart::UnclaimedCommands),
        Some(&usage(34, 0.0, 3))
    );
}

/// A shared host is one wherever it was started from: under a session's agent it is still
/// not that session's helper.
#[test]
fn a_shared_host_started_under_a_row_is_still_a_host() {
    let table = table_with_hosts(
        start(),
        vec![
            process(100, 1, "claude"),
            process(500, 100, "codex"),
            process(501, 500, "plata-mcp").in_folder("/p"),
        ],
        &[codex_host(500)],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.hosts[0].total.process_count, 2);
    assert_eq!(report.sessions["claude:a"].total.process_count, 1);
}

/// A host runs the threads of one agent, so only that agent's marker names a thread under it.
#[test]
fn another_agents_marker_under_a_host_names_no_thread() {
    let table = table_with_hosts(
        start(),
        vec![
            process(100, 1, "claude"),
            process(500, 1, "codex"),
            process(501, 500, "node").marked(marker("a")),
        ],
        &[codex_host(500)],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.sessions["claude:a"].total.process_count, 1);
    let unnamed = HostPart::Helper {
        name: "node".to_owned(),
        working_directory: None,
    };
    assert_eq!(report.hosts[0].parts[&unnamed].process_count, 1);
}

/// A command names its thread whatever program it is. With no live row for the thread it is
/// a command nobody claims, not a helper of the host.
#[test]
fn a_marked_child_of_a_host_with_no_live_row_is_an_unclaimed_command() {
    let table = table_with_hosts(
        start(),
        vec![
            process(500, 1, "codex"),
            process(501, 500, "python3").marked(codex_marker("gone")),
        ],
        &[codex_host(500)],
    );

    let report = report(&table, &[], None);

    assert_eq!(
        report.hosts[0].parts[&HostPart::UnclaimedCommands].process_count,
        1
    );
}

// MARK: - Every process once

#[test]
fn every_process_lands_in_exactly_one_bucket() {
    let table = ProcessTable {
        applications: vec![DesktopApplication::new(50, "Claude.app")],
        ..table_with_hosts(
            start(),
            vec![
                process(100, 1, "claude")
                    .megabytes(200)
                    .cpu(10.0)
                    .finished(5.0),
                process(101, 100, "plata-mcp").megabytes(160).cpu(2.0),
                process(102, 100, "zsh").megabytes(2).cpu(1.0),
                process(200, 1, "node").megabytes(50).marked(marker("a")),
                process(300, 1, "node").megabytes(7).marked(marker("gone")),
                process(500, 1, "codex")
                    .megabytes(900)
                    .cpu(50.0)
                    .finished(70.0),
                process(501, 500, "zsh").megabytes(2),
                process(502, 501, "go")
                    .megabytes(40)
                    .cpu(3.0)
                    .marked(codex_marker("t1")),
                process(503, 500, "plata-mcp")
                    .megabytes(300)
                    .in_folder("/p"),
                process(50, 1, "Claude").megabytes(400),
                process(51, 50, "disclaimer").megabytes(1),
                process(52, 51, "plata-mcp").megabytes(150),
            ],
            &[codex_host(500)],
        )
    };

    let report = report(
        &table,
        &[row("a", 100), at_index(thread("t1", AgentSource::Codex), 1)],
        None,
    );
    let mut buckets = report.totals.unattributed;
    for session in report.sessions.values() {
        buckets.add(session.total);
    }
    for host in &report.hosts {
        buckets.add(host.total);
    }
    for application in &report.applications {
        buckets.add(application.total);
    }

    assert_eq!(report.totals.all().process_count, table.processes.len());
    assert_eq!(
        report.totals.all().footprint,
        table.processes.iter().map(|one| one.footprint).sum::<u64>()
    );
    assert_eq!(buckets, report.totals.all());
}

#[test]
fn the_totals_count_every_process_by_its_kind() {
    let table = table_with_hosts(
        start(),
        vec![
            process(100, 1, "claude").megabytes(200).finished(5.0),
            process(101, 100, "plata-mcp").megabytes(160),
            process(102, 100, "zsh").megabytes(2),
            process(200, 1, "node").megabytes(50).marked(marker("a")),
            process(500, 1, "codex").megabytes(900),
            process(503, 500, "plata-mcp")
                .megabytes(300)
                .in_folder("/p"),
            process(506, 500, "zsh").megabytes(4),
            process(501, 500, "zsh").megabytes(2),
            process(502, 501, "go")
                .megabytes(40)
                .marked(codex_marker("t1")),
        ],
        &[codex_host(500)],
    );

    let report = report(
        &table,
        &[row("a", 100), at_index(thread("t1", AgentSource::Codex), 1)],
        None,
    );

    let totals = report.totals;
    assert_eq!(totals.agents, usage(1100, 0.0, 2), "agents and hosts");
    assert_eq!(
        totals.helpers,
        usage(460, 0.0, 2),
        "of a session and a host"
    );
    assert_eq!(
        totals.commands,
        usage(48, 5.0, 4),
        "running, unclaimed, and the time of finished ones"
    );
    assert_eq!(totals.orphans, usage(50, 0.0, 1));
}

/// A sampler that lists a process, a host or an application twice has not found two. The
/// first entry says what it is and where it hangs — a second one under another row moves
/// nothing — and every entry is counted, so the totals add up to what was handed in.
#[test]
fn what_is_listed_twice_is_its_first_entry_and_every_entry_is_counted() {
    let table = ProcessTable {
        applications: vec![
            DesktopApplication::new(50, "Claude.app"),
            DesktopApplication::new(50, "Other.app"),
        ],
        ..table_with_hosts(
            start(),
            vec![
                process(100, 1, "claude"),
                process(101, 100, "zsh").megabytes(2),
                process(300, 1, "claude"),
                process(101, 300, "node").megabytes(5),
                process(500, 1, "codex"),
                process(501, 500, "zsh"),
                process(502, 501, "go").marked(codex_marker("t1")),
                process(50, 1, "Claude"),
            ],
            &[
                codex_host(500),
                SharedAgentHost {
                    process_id: 500,
                    source: AgentSource::Claude,
                    in_application: true,
                },
            ],
        )
    };
    let rows = [
        row("a", 100),
        at_index(row("b", 300), 1),
        at_index(thread("t1", AgentSource::Codex), 2),
    ];

    let report = report(&table, &rows, None);

    assert_eq!(
        report.sessions["claude:a"]
            .parts
            .get(&ResourcePart::Commands),
        Some(&usage(7, 0.0, 2))
    );
    assert_eq!(report.sessions["claude:b"].total.process_count, 1);
    assert_eq!(
        report.sessions["codex:t1"].parts[&ResourcePart::Commands].process_count,
        2
    );
    assert_eq!(report.applications[0].name, "Claude.app");
    assert_eq!(report.totals.all().process_count, 8);
}

/// A parent's number can come round to a process below it: a system may hand a dead parent's
/// number to a new process, a process can name itself, and a sampler can list a process a
/// second time under its own child. A ring has nothing above it to own it — a marker inside
/// one names nobody — and the report is still made.
#[test]
fn a_ring_of_parents_belongs_to_nobody_and_stops_no_report() {
    let table = table(
        start(),
        vec![
            process(100, 1, "claude"),
            process(101, 100, "zsh"),
            process(300, 301, "node"),
            process(301, 300, "node"),
            process(302, 302, "node"),
            process(303, 300, "node").marked(marker("a")),
            process(200, 1, "node"),
            process(201, 200, "node"),
            process(200, 201, "node"),
        ],
    );

    let report = report(&table, &[row("a", 100)], None);

    assert_eq!(report.totals.unattributed.process_count, 7);
    assert_eq!(report.sessions["claude:a"].total.process_count, 2);
}

/// A sum no count can hold stops at the count's end: a figure too small is still a figure,
/// and monitoring does not stop for it.
#[test]
fn a_sum_past_the_end_of_a_count_stops_there() {
    let mut sum = ResourceUsage {
        footprint: u64::MAX - 1,
        resident: u64::MAX - 1,
        cpu_time: 0.0,
        process_count: usize::MAX - 1,
    };

    sum.add(ResourceUsage {
        footprint: 5,
        resident: 5,
        cpu_time: 0.0,
        process_count: 5,
    });

    assert_eq!(
        (sum.footprint, sum.resident, sum.process_count),
        (u64::MAX, u64::MAX, usize::MAX)
    );
}

// MARK: - Load

/// A command that ends moves its time into the agent's counter of finished children. The
/// session's time keeps counting through that move; only the second of real work shows.
#[test]
fn load_is_the_sessions_time_over_the_interval() {
    let sessions = [row("a", 100)];
    let first = report(
        &table(
            start(),
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(101, 100, "zsh").cpu(5.0),
            ],
        ),
        &sessions,
        None,
    );
    let second = report(
        &table(
            after(5),
            vec![process(100, 1, "claude").cpu(11.0).finished(6.0)],
        ),
        &sessions,
        Some(&first),
    );

    assert_close(load_of(&second, "claude:a"), 0.4, 0.0001);
}

#[test]
fn load_reads_idle_when_time_left_the_tree_unreaped() {
    let sessions = [row("a", 100)];
    let first = report(
        &table(
            start(),
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(101, 100, "node").cpu(30.0),
            ],
        ),
        &sessions,
        None,
    );
    let second = report(
        &table(after(5), vec![process(100, 1, "claude").cpu(10.0)]),
        &sessions,
        Some(&first),
    );

    assert_eq!(load_of(&second, "claude:a"), Some(0.0));
}

/// A nested row's root that ends is reaped by its parent session's shell, and its whole life
/// lands in that shell's counter at once. The parent's load must not show it: the time was
/// the nested row's, and its load already did.
#[test]
fn reaped_nested_row_does_not_spike_the_session_that_reaped_it() {
    let sessions = [row("a", 100), at_index(row("b", 102), 1)];
    let first = report(
        &table(
            start(),
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(101, 100, "zsh").cpu(1.0),
                process(102, 101, "claude").cpu(50.0),
            ],
        ),
        &sessions,
        None,
    );
    let second = report(
        &table(
            after(5),
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(101, 100, "zsh").cpu(1.0).finished(51.0),
            ],
        ),
        &sessions,
        Some(&first),
    );

    assert_close(load_of(&second, "claude:a"), 0.2, 0.0001);
}

/// A thread's command under the shared host is reaped by the host when it ends, and its time
/// lands in the host's counter — after the thread's row already showed it. The host must not
/// show it a second time.
#[test]
fn thread_command_that_ends_does_not_spike_the_host_that_reaped_it() {
    let sessions = [thread("t1", AgentSource::Codex)];
    let hosts = [codex_host(500)];
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0),
                process(502, 501, "go").cpu(9.0).marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        &sessions,
        None,
    );
    let second = report(
        &table_with_hosts(
            after(5),
            vec![process(500, 1, "codex").cpu(100.0).finished(10.0)],
            &hosts,
        ),
        &sessions,
        Some(&first),
    );

    assert_eq!(load_of_the_host(&second), Some(0.0));
}

/// A thread's row closes while its command still runs: the command moves to the host. The
/// host's load is the command's work over the interval, not the whole life it brings along.
#[test]
fn a_command_that_changes_owner_brings_only_its_new_work() {
    let hosts = [codex_host(500)];
    let thread = thread("t1", AgentSource::Codex);
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0),
                process(502, 501, "go")
                    .cpu(121.0)
                    .marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        std::slice::from_ref(&thread),
        None,
    );
    let second = report(
        &table_with_hosts(
            after(5),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0),
                process(502, 501, "go")
                    .cpu(126.0)
                    .marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        &[closed(thread.clone())],
        Some(&first),
    );

    assert!(
        !second.sessions.contains_key(thread.id()),
        "the closed row holds nothing"
    );
    // Five seconds of work over five.
    assert_close(load_of_the_host(&second), 1.0, 0.001);
}

#[test]
fn a_reused_process_number_does_not_transfer_its_predecessors_cpu_time() {
    let hosts = [codex_host(500)];
    let sessions = [thread("t1", AgentSource::Codex)];
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh")
                    .cpu(20.0)
                    .marked(codex_marker("t1"))
                    .started(1),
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
                process(500, 1, "codex").cpu(100.0).finished(20.0),
                process(501, 500, "zsh").cpu(5.0).started(2),
            ],
            &hosts,
        ),
        &sessions,
        Some(&first),
    );

    assert_close(load_of_the_host(&second), 1.0, 0.001);
}

/// The thread's command ends in the same interval its shell moves to the host: with no marker
/// left below it, the shell is the host's now, holding the command's whole life in its
/// counter of finished children. That life was the thread's; the host gets only what the
/// shell itself did.
#[test]
fn a_shell_that_changes_owner_keeps_what_it_reaped_out_of_the_new_bucket() {
    let hosts = [codex_host(500)];
    let thread = thread("t1", AgentSource::Codex);
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0),
                process(502, 501, "go")
                    .cpu(121.0)
                    .marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        std::slice::from_ref(&thread),
        None,
    );
    let second = report(
        &table_with_hosts(
            after(5),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.5).finished(126.0),
            ],
            &hosts,
        ),
        &[closed(thread)],
        Some(&first),
    );

    // Half a second of the shell's own work over five.
    assert_close(load_of_the_host(&second), 0.1, 0.001);
}

/// The shell reaps the thread's command and, with it, a session started from that command, and
/// moves to the host. The session's time is no work of the thread's.
#[test]
fn a_shell_that_changes_owner_does_not_leave_a_nested_sessions_time_behind() {
    let hosts = [codex_host(500)];
    let sessions = [
        thread("t1", AgentSource::Codex),
        at_index(row("nested", 503), 1),
    ];
    let first = report(
        &table_with_hosts(
            start(),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0),
                process(502, 501, "go").cpu(1.0).marked(codex_marker("t1")),
                process(503, 502, "claude").cpu(20.0),
                process(510, 500, "go").cpu(10.0).marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        &sessions,
        None,
    );
    assert_close(
        Some(first.sessions["claude:nested"].total.cpu_time),
        20.0,
        0.001,
    );

    let second = report(
        &table_with_hosts(
            after(5),
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(501, 500, "zsh").cpu(1.0).finished(21.0),
                process(510, 500, "go").cpu(10.5).marked(codex_marker("t1")),
            ],
            &hosts,
        ),
        &sessions,
        Some(&first),
    );

    assert_close(load_of(&second, "codex:t1"), 0.1, 0.001);
    assert_close(load_of_the_host(&second), 0.0, 0.001);
}

#[test]
fn a_session_first_seen_in_a_report_has_no_load_yet() {
    let known = row("a", 100);
    let new = at_index(row("b", 300), 1);
    let first = table(start(), vec![process(100, 1, "claude").cpu(10.0)]);
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(11.0),
            process(300, 1, "claude").cpu(40.0),
        ],
    );

    let report = second_report(
        (&first, std::slice::from_ref(&known)),
        (&second, &[known.clone(), new]),
    );

    assert_close(load_of(&report, "claude:a"), 0.2, 0.0001);
    assert_eq!(load_of(&report, "claude:b"), None);
}

/// A load counted from processor time is that time over an interval, and a table sampled at
/// the moment of the report before it, or earlier, has none. The machine's load is counted
/// from ticks and is not this rule's.
#[test]
fn a_table_sampled_no_later_than_the_last_one_has_no_load_counted_from_time() {
    let sessions = [row("a", 100)];
    let at = |moment, cpu: f64| ProcessTable {
        agent_watch: Some(ResourceUsage {
            cpu_time: cpu,
            ..ResourceUsage::ZERO
        }),
        ..table(moment, vec![process(100, 1, "claude").cpu(cpu)])
    };
    let first = report(&at(after(5), 10.0), &sessions, None);

    for moment in [after(5), start()] {
        let second = report(&at(moment, 12.0), &sessions, Some(&first));

        assert_eq!(load_of(&second, "claude:a"), None);
        assert_eq!(second.agent_watch_load, None);
    }
}

#[test]
fn agent_watchs_own_time_that_went_back_reads_as_idle() {
    let at = |moment, cpu: f64| ProcessTable {
        agent_watch: Some(ResourceUsage {
            cpu_time: cpu,
            ..ResourceUsage::ZERO
        }),
        ..table(moment, Vec::new())
    };

    let second = second_report((&at(start(), 100.0), &[]), (&at(after(5), 90.0), &[]));

    assert_eq!(second.agent_watch_load, Some(0.0));
}

#[test]
fn every_host_and_every_application_has_a_load_of_its_own() {
    let at = |moment, times: [f64; 4]| ProcessTable {
        applications: vec![
            DesktopApplication::new(50, "Claude.app"),
            DesktopApplication::new(70, "ChatGPT.app"),
        ],
        ..table_with_hosts(
            moment,
            vec![
                process(500, 1, "codex").cpu(times[0]),
                process(600, 1, "codex").cpu(times[1]),
                process(50, 1, "Claude").cpu(times[2]),
                process(70, 1, "ChatGPT").cpu(times[3]),
            ],
            &[codex_host(600), codex_host(500)],
        )
    };

    let report = second_report(
        (&at(start(), [100.0, 200.0, 10.0, 20.0]), &[]),
        (&at(after(5), [105.0, 210.0, 11.0, 23.0]), &[]),
    );

    let hosts: Vec<i32> = report.hosts.iter().map(|one| one.host.process_id).collect();
    assert_eq!(hosts, [500, 600], "by process number");
    assert_close(report.hosts[0].cpu_load, 1.0, 0.0001);
    assert_close(report.hosts[1].cpu_load, 2.0, 0.0001);
    let names: Vec<&str> = report
        .applications
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    assert_eq!(names, ["ChatGPT.app", "Claude.app"], "by name");
    assert_close(report.applications[0].cpu_load, 0.6, 0.0001);
    assert_close(report.applications[1].cpu_load, 0.2, 0.0001);
}

/// What is taken off the session that reaped a nested row is the nested row's own time. A
/// row nested deeper still has shown its time itself, and goes on running.
#[test]
fn a_reaped_subtree_takes_off_only_the_time_of_its_own_bucket() {
    let sessions = [
        row("a", 100),
        at_index(row("b", 102), 1),
        at_index(row("c", 104), 2),
    ];
    let first = table(
        start(),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(101, 100, "zsh").cpu(1.0),
            process(102, 101, "claude").cpu(50.0),
            process(103, 102, "zsh").cpu(1.0),
            process(104, 103, "claude").cpu(30.0),
        ],
    );
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(12.0),
            process(101, 100, "zsh").cpu(1.0).finished(51.0),
            process(104, 1, "claude").cpu(30.0),
        ],
    );

    let report = second_report((&first, &sessions), (&second, &sessions));

    assert_close(load_of(&report, "claude:a"), 0.4, 0.0001);
}

/// Windows keeps no time of finished children, and on macOS a nested root whose shell ended
/// before it is reaped by launchd: nothing came to the session, and its own work still shows.
#[test]
fn a_nested_row_that_was_not_reaped_here_takes_nothing_off_the_session() {
    let sessions = [row("a", 100), at_index(row("b", 102), 1)];
    let first = table(
        start(),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(101, 100, "zsh").cpu(1.0),
            process(102, 101, "claude").cpu(50.0),
        ],
    );
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(12.0),
            process(101, 100, "zsh").cpu(1.0),
        ],
    );

    let report = second_report((&first, &sessions), (&second, &sessions));

    assert_close(load_of(&report, "claude:a"), 0.4, 0.0001);
}

/// A process that left the session takes its own counter of finished children with it. What
/// another one reaped in the same interval is still the nested row's time.
#[test]
fn a_counter_that_left_the_session_does_not_hide_what_another_process_reaped() {
    let sessions = [row("a", 100), at_index(row("b", 102), 1)];
    let first = table(
        start(),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(101, 100, "zsh").cpu(1.0),
            process(102, 101, "claude").cpu(20.0),
            process(103, 100, "zsh").cpu(1.0).finished(15.0),
        ],
    );
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(28.0),
            process(101, 100, "zsh").cpu(1.0).finished(20.0),
        ],
    );

    let report = second_report((&first, &sessions), (&second, &sessions));

    // 18 s of the agent's own work, less the 16 s that left with the other shell.
    assert_close(load_of(&report, "claude:a"), 0.4, 0.0001);
}

/// What a nested row's root reaped before it ended is reaped along with it.
#[test]
fn a_reaped_subtree_takes_off_what_its_top_had_reaped_too() {
    let sessions = [row("a", 100), at_index(row("b", 102), 1)];
    let first = table(
        start(),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(101, 100, "zsh").cpu(1.0),
            process(102, 101, "claude").cpu(50.0).finished(7.0),
        ],
    );
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(101, 100, "zsh").cpu(2.0).finished(57.0),
        ],
    );

    let report = second_report((&first, &sessions), (&second, &sessions));

    assert_close(load_of(&report, "claude:a"), 0.2, 0.0001);
}

/// A nested row's root is still running while a process of its number that started when it
/// did is there. A number that starts anew is another process: the old one ended, and what
/// it had used went to the session that reaped it.
#[test]
fn a_process_under_another_bucket_is_gone_once_its_number_starts_anew() {
    let sessions = [row("a", 100), at_index(row("b", 102), 1)];
    let at = |moment, agent: f64, reaped: f64, nested_started_at: u64| {
        table(
            moment,
            vec![
                process(100, 1, "claude").cpu(agent),
                process(101, 100, "zsh").cpu(1.0).finished(reaped),
                process(102, 101, "claude")
                    .cpu(50.0)
                    .started(nested_started_at),
            ],
        )
    };
    let first = at(start(), 10.0, 0.0, 7);

    let still_running = second_report(
        (&first, &sessions),
        (&at(after(5), 12.0, 0.0, 7), &sessions),
    );
    let started_anew = second_report(
        (&first, &sessions),
        (&at(after(5), 12.0, 50.0, 8), &sessions),
    );

    assert_close(load_of(&still_running, "claude:a"), 0.4, 0.0001);
    assert_close(load_of(&started_anew, "claude:a"), 0.4, 0.0001);
}

/// What nobody owns counts in a bucket of its own while it waits, so an orphan a row comes to
/// claim brings no time along.
#[test]
fn an_orphan_a_row_comes_to_claim_brings_only_its_new_work() {
    let before = row("a", 100);
    let mut claiming = before.clone();
    claiming.continued_by = Some(vec!["a-copy".to_owned()]);
    let at = |moment, orphan: f64| {
        table(
            moment,
            vec![
                process(100, 1, "claude").cpu(10.0),
                process(200, 1, "node").cpu(orphan).marked(marker("a-copy")),
            ],
        )
    };

    let report = second_report(
        (&at(start(), 50.0), &[before]),
        (&at(after(5), 52.0), &[claiming]),
    );

    assert_close(load_of(&report, "claude:a"), 0.4, 0.0001);
}

/// The row a process leaves is given back what the process had brought it, so the work the
/// row did itself still shows.
#[test]
fn a_session_that_lost_a_process_still_shows_its_own_work() {
    let released = row("a", 100);
    let mut holding = released.clone();
    holding.continued_by = Some(vec!["a-copy".to_owned()]);
    let at = |moment, agent: f64| {
        table(
            moment,
            vec![
                process(100, 1, "claude").cpu(agent),
                process(200, 1, "node").cpu(50.0).marked(marker("a-copy")),
            ],
        )
    };

    let report = second_report(
        (&at(start(), 10.0), &[holding]),
        (&at(after(5), 12.0), &[released]),
    );

    assert_close(load_of(&report, "claude:a"), 0.4, 0.0001);
}

/// With no start time to tell two processes apart, the name is what is left: a number taken
/// by another program is another process, and its predecessor's life is not taken off it.
#[test]
fn a_process_number_taken_by_a_program_of_another_name_brings_nothing_along() {
    let sessions = [row("a", 100)];
    let first = table(
        start(),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(200, 1, "node").cpu(50.0).marked(marker("gone")),
        ],
    );
    let second = table(
        after(5),
        vec![
            process(100, 1, "claude").cpu(10.0),
            process(200, 1, "python3").cpu(3.0).marked(marker("a")),
        ],
    );

    let report = second_report((&first, &sessions), (&second, &sessions));

    assert_close(load_of(&report, "claude:a"), 0.6, 0.0001);
}

/// A counter of finished children that reads lower than before reaped nothing in between.
#[test]
fn a_counter_of_finished_children_that_went_back_adds_nothing_to_what_moved() {
    let hosts = [codex_host(500)];
    let thread = thread("t1", AgentSource::Codex);
    let at = |moment, own: f64, finished: f64| {
        table_with_hosts(
            moment,
            vec![
                process(500, 1, "codex").cpu(100.0),
                process(502, 500, "go")
                    .cpu(own)
                    .finished(finished)
                    .marked(codex_marker("t1")),
            ],
            &hosts,
        )
    };

    let report = second_report(
        (&at(start(), 121.0, 10.0), std::slice::from_ref(&thread)),
        (&at(after(5), 130.0, 4.0), &[closed(thread.clone())]),
    );

    // The command brought 131 s along and worked 3 s more; the host itself did nothing.
    assert_close(load_of_the_host(&report), 0.6, 0.0001);
}

/// A desktop application is a bucket like a host or a row. A session that ends under it and
/// a session whose row closes while its agent runs on both leave the application only the
/// work done since the report before.
#[test]
fn an_application_shows_only_its_own_work_when_its_sessions_end_or_close() {
    let ending = row("a", 100);
    let closing = at_index(row("b", 110), 1);
    let applications = vec![DesktopApplication::new(50, "Claude.app")];
    let first = ProcessTable {
        applications: applications.clone(),
        ..table(
            start(),
            vec![
                process(50, 1, "Claude").cpu(20.0),
                process(53, 50, "disclaimer"),
                process(100, 53, "claude").cpu(50.0),
                process(110, 53, "claude").cpu(30.0),
            ],
        )
    };
    // `a` ended and was reaped; `b` closed, and its agent worked a second more.
    let second = ProcessTable {
        applications,
        ..table(
            after(5),
            vec![
                process(50, 1, "Claude").cpu(21.0),
                process(53, 50, "disclaimer").finished(50.0),
                process(110, 53, "claude").cpu(31.0),
            ],
        )
    };

    let report = second_report(
        (&first, &[ending.clone(), closing.clone()]),
        (&second, &[ending, closed(closing)]),
    );

    assert_eq!(report.applications[0].total.process_count, 3);
    assert_close(report.applications[0].cpu_load, 0.4, 0.0001);
}

fn ticks(busy: u64, total: u64) -> ProcessorTicks {
    ProcessorTicks {
        busy,
        total,
        cores: 10,
    }
}

fn machine_load(before: Option<ProcessorTicks>, now: Option<ProcessorTicks>) -> Option<f64> {
    let at = |moment, processor| ProcessTable {
        processor,
        ..table(moment, Vec::new())
    };
    second_report((&at(start(), before), &[]), (&at(after(5), now), &[])).machine_load
}

#[test]
fn the_machines_load_is_counted_only_from_ticks_that_went_forward() {
    assert_close(
        machine_load(Some(ticks(1000, 4000)), Some(ticks(1300, 5000))),
        3.0,
        0.0001,
    );
    assert_eq!(
        machine_load(Some(ticks(1000, 4000)), Some(ticks(1000, 4000))),
        None,
        "no tick has passed"
    );
    assert_eq!(
        machine_load(Some(ticks(1000, 4000)), Some(ticks(900, 5000))),
        None,
        "the busy ticks went back"
    );
    assert_eq!(
        machine_load(Some(ticks(1000, 4000)), Some(ticks(1300, 3000))),
        None
    );
    assert_eq!(machine_load(None, Some(ticks(1300, 5000))), None);
    assert_eq!(machine_load(Some(ticks(1000, 4000)), None), None);
}

// MARK: - A background session's terminal

/// After `/bg` the terminal the person typed it in keeps an interactive `claude` alive, with
/// MCP servers of its own, showing the session. Its cost is the session's. The sampler is
/// handed the same roots attribution splits by, or a viewer's helpers would never reach the
/// table.
#[test]
fn a_rows_tree_starts_at_its_agent_and_its_viewer_while_it_is_open() {
    let mut background = row("a", 100);
    background.viewer_process_id = Some(200);
    let closed = closed(row("b", 300));
    let desktop_thread = thread("t", AgentSource::Codex);

    assert_eq!(root_process_ids(&background), [100, 200]);
    assert_eq!(
        root_process_ids_of_all(&[background, closed, desktop_thread]),
        BTreeSet::from([100, 200])
    );
}

#[test]
fn viewer_of_a_background_session_counts_as_the_sessions() {
    let mut background = row("a", 100);
    background.viewer_process_id = Some(200);
    let table = table(
        start(),
        vec![
            process(100, 1, "claude").megabytes(300),
            process(200, 1, "claude").megabytes(200),
            process(201, 200, "plata-mcp").megabytes(160),
        ],
    );

    let report = report(&table, &[background], None);

    let session = &report.sessions["claude:a"];
    assert_eq!(
        session.parts[&ResourcePart::Agent].footprint,
        500 * MEGABYTE
    );
    assert_eq!(session.parts[&helper("plata-mcp")].process_count, 1);
    assert_eq!(report.totals.unattributed.process_count, 0);
}
