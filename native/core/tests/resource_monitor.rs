//! When the resource monitor keeps a timer, when it asks for a pass, and what it writes about a
//! report. The cases named after `ResourceMonitorTests` are those cases; the pass the caller
//! runs is played by `resource_attribution::report` over a table made up here, and the clock by
//! the moments handed in.

mod support;

use std::time::Duration;

use agent_watch_core::resource_attribution::report;
use agent_watch_core::resource_monitor::{
    DEFAULT_INTERVAL, LOG_INTERVAL, MonitorStep, PassRequest, ResourceMonitor, should_sample,
    summary,
};
use agent_watch_core::{
    AgentSource, MachineMemory, MemoryPressure, ProcessTable, ResourceReport, ResourceUsage,
    SessionPhase, SessionSnapshot,
};
use support::resources::{
    MEGABYTE, Sampled, after, closed, codex_host, process, row, start, table, table_with_hosts,
    thread,
};

const AGENT: i32 = 4_242;

/// What the caller's pass makes of a request: the agent's process, as the sampler would find it.
fn run(request: &PassRequest) -> ResourceReport {
    let processes = request
        .root_process_ids
        .iter()
        .map(|&process_id| process(process_id, 1, "claude").megabytes(200))
        .collect();
    report(
        &table(request.at, processes),
        &request.open_sessions,
        request.previous.as_ref(),
    )
}

fn pass(steps: &[MonitorStep]) -> Option<&PassRequest> {
    steps.iter().find_map(|step| match step {
        MonitorStep::Pass(request) => Some(request.as_ref()),
        _ => None,
    })
}

fn logs(steps: &[MonitorStep]) -> usize {
    steps
        .iter()
        .filter(|step| matches!(step, MonitorStep::Log(_)))
        .count()
}

/// A monitor on, with one row open and its first pass back.
fn reporting() -> ResourceMonitor {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    let steps = monitor.sessions_changed(&[row("a", AGENT)], start());
    let request = pass(&steps).expect("the first pass").clone();
    monitor.finish(run(&request), request.generation, 4.0, start());
    monitor
}

/// No timer while it is off or every row is closed — and a Codex thread in ChatGPT.app is an
/// open row although no process of its own is known.
#[test]
fn it_samples_only_while_on_and_a_row_is_open() {
    let closed_row = closed(row("a", AGENT));
    let desktop_thread = thread("t", AgentSource::Codex);

    assert!(!should_sample(false, std::slice::from_ref(&desktop_thread)));
    assert!(!should_sample(true, &[]));
    assert!(!should_sample(true, std::slice::from_ref(&closed_row)));
    assert!(should_sample(true, &[closed_row, desktop_thread]));
}

/// The first pass starts with the rows, not with the timer, and its report comes back with one
/// log line.
#[test]
fn first_pass_reports_the_open_row_and_logs_once() {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);

    let steps = monitor.sessions_changed(&[row("a", AGENT)], start());
    assert_eq!(steps.first(), Some(&MonitorStep::StartTimer));
    let request = pass(&steps).expect("a pass with the rows").clone();
    let finished = monitor.finish(run(&request), request.generation, 4.0, start());

    assert_eq!(finished.first(), Some(&MonitorStep::Report));
    let footprint = monitor
        .report()
        .and_then(|report| report.sessions.get("claude:a"))
        .map_or(0, |session| session.total.footprint);
    assert!(footprint > 0);
    assert_eq!(logs(&finished), 1);
}

/// Off means no timer at all, and turning it off drops the figures it had.
#[test]
fn monitor_keeps_a_timer_only_while_it_is_on() {
    let mut monitor = ResourceMonitor::new(false, DEFAULT_INTERVAL);
    assert!(
        monitor
            .sessions_changed(&[row("a", AGENT)], start())
            .is_empty()
    );
    assert!(!monitor.is_sampling());

    let steps = monitor.set_enabled(true, start());
    assert!(monitor.is_sampling());
    let request = pass(&steps).expect("a pass").clone();
    monitor.finish(run(&request), request.generation, 4.0, start());
    assert!(monitor.report().is_some());

    let off = monitor.set_enabled(false, after(1));
    assert!(!monitor.is_sampling());
    assert!(monitor.report().is_none());
    assert_eq!(off, [MonitorStep::StopTimer]);
}

/// With the last row closed no reading follows, so the last one must not stay on screen as the
/// current one.
#[test]
fn the_last_row_closing_drops_the_report() {
    let mut monitor = reporting();

    let steps = monitor.sessions_changed(&[closed(row("a", AGENT))], after(1));

    assert!(!monitor.is_sampling());
    assert!(monitor.report().is_none());
    assert_eq!(steps, [MonitorStep::StopTimer, MonitorStep::Cleared]);
}

/// A menu opening right after a tick would count a load over a few milliseconds, which is noise.
/// A report that young is fresh enough, and no pass starts.
#[test]
fn a_pass_asked_for_right_after_a_report_is_skipped() {
    let mut monitor = reporting();

    let steps = monitor.sample_soon(start());

    assert!(steps.is_empty());
    assert!(!monitor.is_pass_under_way());
}

/// A clock set back makes the last report's age negative. That report is not fresh.
#[test]
fn a_clock_set_back_does_not_freeze_the_figures() {
    let mut monitor = reporting();
    let earlier = start().before(Duration::from_secs(3600));

    let steps = monitor.sample_soon(earlier);

    let request = pass(&steps).expect("a pass at the earlier moment").clone();
    monitor.finish(run(&request), request.generation, 4.0, earlier);
    assert_eq!(
        monitor.report().map(|report| report.sampled_at),
        Some(earlier)
    );
}

/// The last row closes while a pass is under way, and another opens before it is back. That pass
/// read the closed row and is not taken in; the new row gets a pass of its own at once.
#[test]
fn a_pass_that_outlived_its_rows_gives_way_to_one_for_the_rows_open_now() {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    let steps = monitor.sessions_changed(&[row("a", AGENT)], start());
    let stale = pass(&steps).expect("the first pass").clone();
    assert!(monitor.is_pass_under_way());

    let closed_row = closed(row("a", AGENT));
    monitor.sessions_changed(std::slice::from_ref(&closed_row), start());
    let reopened = monitor.sessions_changed(&[closed_row, row("b", AGENT + 1)], start());
    assert_eq!(
        reopened,
        [MonitorStep::StartTimer],
        "the sampler is still out"
    );

    let back = monitor.finish(run(&stale), stale.generation, 4.0, start());
    assert!(monitor.report().is_none(), "the stale pass is not taken in");
    let fresh = pass(&back).expect("a pass for the rows open now").clone();
    monitor.finish(run(&fresh), fresh.generation, 4.0, start());

    let keys: Vec<&str> = monitor
        .report()
        .map(|report| report.sessions.keys().map(String::as_str).collect())
        .unwrap_or_default();
    assert_eq!(keys, ["claude:b"]);
}

/// A row that closes before its first reading leaves no report to drop, but the Resources page
/// still says a reading is coming. It has to hear that none is.
#[test]
fn a_row_closing_before_its_first_reading_still_clears() {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);

    monitor.sessions_changed(&[row("a", AGENT)], start());
    let steps = monitor.sessions_changed(&[closed(row("a", AGENT))], start());

    assert!(!monitor.is_sampling());
    assert_eq!(steps, [MonitorStep::StopTimer, MonitorStep::Cleared]);
}

/// The debug log is a file anyone can read and paste into an issue. A helper's folder is a
/// grouping key and must not reach it.
#[test]
fn log_line_carries_figures_and_no_folder() {
    let table = ProcessTable {
        agent_watch: Some(ResourceUsage {
            footprint: 83 * MEGABYTE,
            process_count: 1,
            ..ResourceUsage::ZERO
        }),
        machine: Some(MachineMemory {
            physical: 48 << 30,
            used: None,
            swap_used: 5 << 30,
            swap_total: 6 << 30,
            pressure: Some(MemoryPressure::Normal),
        }),
        ..table_with_hosts(
            start(),
            vec![
                process(100, 1, "claude").megabytes(200),
                process(500, 1, "codex").megabytes(3 * 1024),
                process(501, 500, "plata-mcp")
                    .megabytes(300)
                    .in_folder("/Users/someone/secret-project"),
            ],
            &[codex_host(500)],
        )
    };
    let report = report(&table, &[row("a", 100)], None);

    let line = summary(&report, 4.26);

    assert_eq!(
        line,
        "Resources · 1 sessions 200 MB · shared hosts 3.3 GB · helpers 300 MB · commands 0 MB \
         · unattributed 0 MB · Agent Watch 83 MB · swap 5.0 GB of 6.0 GB · pass 4.3 ms"
    );
    assert!(!line.contains("secret-project"));
}

// Only on this side

/// The log takes a report a minute after the last one it took, counted by when each was
/// sampled; a clock set back writes nothing until it has caught up, and turning the monitor off
/// starts the count again.
#[test]
fn the_log_takes_a_report_a_minute_after_the_last() {
    let mut monitor = reporting();
    let mut logged = Vec::new();
    for moment in [
        start().after(LOG_INTERVAL).before(Duration::from_nanos(1)),
        start().before(Duration::from_secs(5)),
        start().after(LOG_INTERVAL),
    ] {
        let steps = monitor.tick(moment);
        let request = pass(&steps).expect("a pass").clone();
        logged.push(logs(&monitor.finish(
            run(&request),
            request.generation,
            1.0,
            moment,
        )));
    }
    assert_eq!(logged, [0, 0, 1]);
    assert_eq!(LOG_INTERVAL, Duration::from_secs(60));

    monitor.set_enabled(false, after(70));
    let steps = monitor.set_enabled(true, after(71));
    let request = pass(&steps).expect("a pass").clone();
    assert_eq!(
        logs(&monitor.finish(run(&request), request.generation, 1.0, after(71))),
        1
    );
}

/// A report younger than a fifth of the interval is fresh; one exactly that old is not.
#[test]
fn a_report_is_fresh_for_a_fifth_of_the_interval() {
    let mut monitor = reporting();
    assert_eq!(DEFAULT_INTERVAL, Duration::from_secs(5));

    assert!(
        monitor
            .sample_soon(start().after(Duration::from_millis(999)))
            .is_empty()
    );
    assert!(pass(&monitor.sample_soon(start().after(Duration::from_secs(1)))).is_some());
}

/// One pass at a time: a tick while one is out asks for nothing, and nothing is asked once the
/// timer is stopped.
#[test]
fn one_pass_runs_at_a_time() {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    monitor.sessions_changed(&[row("a", AGENT)], start());

    assert!(monitor.tick(after(10)).is_empty());

    let mut stopped = reporting();
    assert_eq!(stopped.stop(), [MonitorStep::StopTimer]);
    assert!(stopped.sample_soon(after(10)).is_empty());
    assert!(
        stopped.stop().is_empty(),
        "a stopped timer is not stopped twice"
    );
}

/// A pass that comes back after the monitor was stopped, or turned off, is not taken in, and
/// asks for no other pass.
#[test]
fn a_pass_back_after_a_stop_is_dropped() {
    let mut monitor = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    let steps = monitor.sessions_changed(&[row("a", AGENT)], start());
    let request = pass(&steps).expect("a pass").clone();

    monitor.stop();
    assert!(
        monitor
            .finish(run(&request), request.generation, 1.0, start())
            .is_empty()
    );
    assert!(monitor.report().is_none());
    assert!(!monitor.is_pass_under_way());

    let mut off = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    let steps = off.sessions_changed(&[row("a", AGENT)], start());
    let request = pass(&steps).expect("a pass").clone();
    off.set_enabled(false, start());
    assert!(
        off.finish(run(&request), request.generation, 1.0, start())
            .is_empty()
    );
    assert!(off.report().is_none());
}

/// Turned off, the monitor says nothing about clearing: switching off refreshes those places
/// itself. Rows changing while the timer runs start nothing new.
#[test]
fn only_a_monitor_that_is_on_tells_of_clearing() {
    let mut monitor = reporting();
    assert_eq!(
        monitor.set_enabled(false, after(1)),
        [MonitorStep::StopTimer]
    );
    assert!(
        monitor
            .sessions_changed(&[closed(row("a", AGENT))], after(2))
            .is_empty()
    );

    let mut running = reporting();
    assert!(
        running
            .sessions_changed(&[row("a", AGENT), row("b", AGENT + 1)], after(1))
            .is_empty()
    );
    let mut on_closed_rows = ResourceMonitor::new(true, DEFAULT_INTERVAL);
    assert!(
        on_closed_rows
            .sessions_changed(&[closed(row("a", AGENT))], start())
            .is_empty(),
        "nothing was being read, so nothing is cleared"
    );
}

/// A pass reads every open row's process tree and counts for the open rows alone, over the
/// report before it.
#[test]
fn a_pass_reads_the_open_rows_over_the_report_before() {
    let mut monitor = reporting();
    let mut viewer = row("b", AGENT + 1);
    viewer.viewer_process_id = Some(AGENT + 2);

    let steps = monitor.tick(after(10));
    let request = pass(&steps).expect("a pass");
    assert_eq!(request.at, after(10));
    assert!(request.previous.is_some());

    let mut monitor = reporting();
    monitor.sessions_changed(
        &[row("a", AGENT), viewer.clone(), closed(row("c", AGENT + 3))],
        after(1),
    );
    let steps = monitor.tick(after(10));
    let request = pass(&steps).expect("a pass");
    assert_eq!(
        request.root_process_ids.iter().copied().collect::<Vec<_>>(),
        [AGENT, AGENT + 1, AGENT + 2]
    );
    let open: Vec<&str> = request
        .open_sessions
        .iter()
        .map(SessionSnapshot::id)
        .collect();
    assert_eq!(open, ["claude:a", "claude:b"]);
    assert!(
        request
            .open_sessions
            .iter()
            .all(|session| session.phase != SessionPhase::SessionClosed)
    );
}

/// The log line adds the cores the rows and the hosts used, to two places, and leaves out what
/// it does not know: no load, no swap, no figure for Agent Watch itself.
#[test]
fn the_log_line_says_cores_and_leaves_out_what_it_lacks() {
    let first = report(
        &table(
            start(),
            vec![process(100, 1, "claude").megabytes(200).cpu(1.0)],
        ),
        &[row("a", 100)],
        None,
    );
    let second = report(
        &table(
            after(2),
            vec![process(100, 1, "claude").megabytes(200).cpu(4.0)],
        ),
        &[row("a", 100)],
        Some(&first),
    );

    assert_eq!(
        summary(&first, 0.04),
        "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB \
         · unattributed 0 MB · pass 0.0 ms"
    );
    assert_eq!(
        summary(&second, 12.0),
        "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB \
         · unattributed 0 MB · 1.50 cores · pass 12.0 ms"
    );
    let no_swap = ProcessTable {
        machine: Some(MachineMemory {
            physical: 48 << 30,
            used: None,
            swap_used: 0,
            swap_total: 0,
            pressure: None,
        }),
        ..table(start(), Vec::new())
    };
    assert!(!summary(&report(&no_swap, &[], None), 1.0).contains("swap"));
}

/// A report kept after the timer was stopped from outside is still a reading on screen: the last
/// row closing then clears it too.
#[test]
fn a_report_kept_past_a_stop_is_cleared_with_the_last_row() {
    let mut monitor = reporting();
    monitor.stop();

    let steps = monitor.sessions_changed(&[closed(row("a", AGENT))], after(1));

    assert_eq!(steps, [MonitorStep::Cleared]);
    assert!(monitor.report().is_none());
}

/// A tick that comes late — after the monitor was turned off, or after the last row closed —
/// asks for no pass.
#[test]
fn a_late_tick_asks_for_nothing() {
    let mut off = reporting();
    off.set_enabled(false, after(1));
    assert!(off.tick(after(10)).is_empty());

    let mut nothing_open = reporting();
    nothing_open.sessions_changed(&[closed(row("a", AGENT))], after(1));
    assert!(nothing_open.tick(after(10)).is_empty());
    assert!(!nothing_open.is_pass_under_way());
}

/// The cores in the log are the rows' and the shared hosts' together, and what no live row
/// answers to is counted on its own.
#[test]
fn the_log_line_adds_the_hosts_cores_and_counts_the_unattributed() {
    let processes = |at_cpu: f64| {
        vec![
            process(100, 1, "claude").megabytes(200).cpu(at_cpu),
            process(500, 1, "codex").megabytes(1000).cpu(at_cpu * 2.0),
            process(900, 1, "node").megabytes(50),
        ]
    };
    let first = report(
        &table_with_hosts(start(), processes(1.0), &[codex_host(500)]),
        &[row("a", 100)],
        None,
    );
    let second = report(
        &table_with_hosts(after(2), processes(2.0), &[codex_host(500)]),
        &[row("a", 100)],
        Some(&first),
    );

    let line = summary(&second, 1.0);

    assert!(line.contains(" · 1.50 cores · "), "{line}");
    assert!(line.contains(" · unattributed 50 MB · "), "{line}");
}
