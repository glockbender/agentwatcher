//! What a closed session keeps: its peak memory and the CPU time the readings saw.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::resource_attribution::report;
use agent_watch_core::resource_history::KeptResources;
use agent_watch_core::{ResourceHistory, ResourceReport, SessionResourceRecord, SessionSnapshot};
use support::resources::{MEGABYTE, Sampled, after, assert_close, process, row, start, table};

/// One reading of a single agent process that every one of `sessions` could own.
fn reading(
    sessions: &[SessionSnapshot],
    footprint: u64,
    cpu_time: f64,
    seconds: u64,
    previous: Option<&ResourceReport>,
) -> ResourceReport {
    let mut agent = process(100, 1, "claude").cpu(cpu_time);
    agent.footprint = footprint;
    report(&table(after(seconds), vec![agent]), sessions, previous)
}

#[test]
fn the_peak_is_the_largest_reading_and_cpu_time_adds_up_each_interval() {
    let session = row("a", 100);
    let mut history = ResourceHistory::default();
    let mut previous: Option<ResourceReport> = None;
    // Footprint rises and falls; the agent uses 1 s of CPU in the first 5 s and 3 s in the
    // next.
    for (seconds, megabytes, cpu) in [(0, 300, 10.0), (5, 900, 11.0), (10, 400, 14.0)] {
        let report = reading(
            std::slice::from_ref(&session),
            megabytes * MEGABYTE,
            cpu,
            seconds,
            previous.as_ref(),
        );
        history.add(&report);
        previous = Some(report);
    }

    let record = history.records()[session.id()];
    assert_eq!(record.peak_footprint, 900 * MEGABYTE);
    // The first reading has no load to count from.
    assert_close(Some(record.cpu_time), 4.0, 0.001);
    assert_eq!(record.last_seen_at, after(10));
}

/// Watching switched off and on again: the reading after it has no previous one, and the time
/// in between, which nobody watched, is not counted.
#[test]
fn a_reading_with_no_previous_one_adds_no_time() {
    let session = [row("a", 100)];
    let mut history = ResourceHistory::default();
    history.add(&reading(&session, MEGABYTE, 10.0, 0, None));
    history.add(&reading(&session, MEGABYTE, 500.0, 3600, None));

    assert_close(
        history
            .records()
            .get(session[0].id())
            .map(|record| record.cpu_time),
        0.0,
        0.0,
    );
}

#[test]
fn the_records_seen_longest_ago_go_first() {
    let mut history = ResourceHistory::new(BTreeMap::new(), 2);
    for (seconds, label) in [(0, "a"), (1, "b"), (2, "c")] {
        history.add(&reading(&[row(label, 100)], MEGABYTE, 0.0, seconds, None));
    }

    let kept: Vec<&str> = history.records().keys().map(String::as_str).collect();
    assert_eq!(kept, ["claude:b", "claude:c"]);
}

/// What a launch kept is where the next one goes on from: a session still open keeps its
/// peak and its time, and a closed one keeps its record.
#[test]
fn a_history_goes_on_from_the_records_it_is_handed() {
    let kept = SessionResourceRecord {
        peak_footprint: 900 * MEGABYTE,
        cpu_time: 4.0,
        last_seen_at: start(),
    };
    let records = BTreeMap::from([("claude:a".to_owned(), kept), ("claude:b".to_owned(), kept)]);
    let mut history = ResourceHistory::new(records, ResourceHistory::DEFAULT_LIMIT);

    history.add(&reading(&[row("a", 100)], 300 * MEGABYTE, 10.0, 5, None));

    let open = history.records()["claude:a"];
    assert_eq!(open.peak_footprint, 900 * MEGABYTE);
    assert_close(Some(open.cpu_time), 4.0, 0.0);
    assert_eq!(open.last_seen_at, after(5));
    assert_eq!(history.records()["claude:b"], kept);
}

/// Two records last seen in one reading are told apart by their names, so which of them goes
/// does not change from launch to launch.
#[test]
fn of_records_seen_at_one_moment_the_first_by_name_goes_first() {
    let mut history = ResourceHistory::new(BTreeMap::new(), 1);
    let table = table(
        start(),
        vec![process(100, 1, "claude"), process(102, 1, "claude")],
    );

    history.add(&report(&table, &[row("b", 100), row("a", 102)], None));

    let kept: Vec<&str> = history.records().keys().map(String::as_str).collect();
    assert_eq!(kept, ["claude:b"]);
}

/// Closing and leaving the list are one end; a session nobody measured has no figures to write.
#[test]
fn records_go_to_disk_when_a_measured_session_ends() {
    let session = row("a", 100);
    let open = |ids: &[&str]| -> BTreeSet<String> { ids.iter().map(|id| (*id).into()).collect() };
    let mut kept = KeptResources::default();
    assert!(!kept.open_sessions_changed(&open(&[])));

    let reading = reading(std::slice::from_ref(&session), MEGABYTE, 1.0, 0, None);
    kept.add(&reading);
    assert!(kept.awaits_an_end());
    assert!(!kept.open_sessions_changed(&open(&[session.id(), "claude:b"])));
    assert!(
        !kept.open_sessions_changed(&open(&[session.id()])),
        "b was never measured"
    );

    assert!(kept.open_sessions_changed(&open(&[])));
    assert!(!kept.awaits_an_end());
    assert!(
        !kept.open_sessions_changed(&open(&[])),
        "one end is written once"
    );
    assert!(kept.records().contains_key(session.id()));
}
