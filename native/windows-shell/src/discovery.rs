//! Agents nobody announced: a row for every live Claude session the app has never heard from, as
//! Swift's `SessionSupervisor.discoverAgentProcesses` gives it. A session that began before the
//! app started is invisible otherwise, and no event is coming to fix that: its next hook arrives
//! with its next turn, and a session waiting for a person may never take one.
//!
//! Which processes are sessions is the core's (`ClaudeProcessRules::live_sessions`), the machine is
//! asked by `agent_watch_windows::agent_processes`, and what becomes of the rows is the engine's.
//! This runs the search on a thread of its own, since it opens every process on the machine.
//!
//! There is no timer for it: AGENTS.md forbids polling with nothing to poll for. It runs when the
//! app starts, when Windows wakes, when a person asks for the widget, and with the sweep, which
//! exists only while some session claims work. Swift also runs it when the icon's menu opens;
//! Slint does not tell that a menu is opening.

use std::time::{Duration, Instant};

use agent_watch_core::session_reach::{self, MAINTENANCE_INTERVAL};
use agent_watch_core::supervisor_log;
use agent_watch_core::{AgentSource, DiscoveredAgentProcess, SessionSnapshot};
use agent_watch_windows::agent_processes::live_agent_processes;

use crate::{APP, App, log_event, now, refresh, run_transcript_steps};

/// When the machine was last searched, and whether a search is under way.
#[derive(Debug, Default)]
pub struct Discovery {
    searching: bool,
    last: Option<Instant>,
}

impl Discovery {
    /// Whether a search may start at `at`: never two at once, and `every` after the last one.
    /// One that may is taken as started.
    fn begin(&mut self, at: Instant, every: Duration) -> bool {
        let rested = self
            .last
            .is_none_or(|last| at.saturating_duration_since(last) >= every);
        if self.searching || !rested {
            return false;
        }
        self.searching = true;
        self.last = Some(at);
        true
    }
}

/// Searches now, unless a search is under way: something happened that makes it worth it.
pub fn search() {
    start(Duration::ZERO);
}

/// The sweep's search: at most once in its interval, and only while a session claims work.
pub fn sweep() {
    let works = APP.with(|app| {
        app.borrow().as_ref().is_some_and(|app| {
            let phases = app.engine.snapshots().values().map(|session| session.phase);
            session_reach::has_maintenance_work_in(phases, app.settings.retention)
        })
    });
    if works {
        start(MAINTENANCE_INTERVAL);
    }
}

fn start(every: Duration) {
    let folders = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        app.discovery.begin(Instant::now(), every).then(|| {
            app.tooling
                .folders(app.settings.values())
                .folders(AgentSource::Claude)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let Some(folders) = folders else {
        return;
    };
    let own = i32::try_from(std::process::id()).unwrap_or(-1);
    let started = std::thread::Builder::new()
        .name("live agents".into())
        .spawn(move || {
            let live = live_agent_processes(&folders, own);
            let _ = slint::invoke_from_event_loop(move || found(&live));
        });
    if started.is_err() {
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                app.discovery.searching = false;
            }
        });
    }
}

/// The search is over: the rows follow it, and the transcript of every row that knows its session
/// is asked for its name. Every one on every search, since a read can be declined; the watcher
/// passes over a row it already reads.
fn found(live: &[DiscoveredAgentProcess]) {
    let Some((notes, changed)) = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        app.discovery.searching = false;
        Some(reconcile(app, live))
    }) else {
        return;
    };
    for note in &notes {
        log_event(note);
    }
    if changed {
        // Before the read: the watcher drops whatever the rows on the screen do not hold.
        refresh();
    }
    let steps = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let mut recognised: Vec<SessionSnapshot> = app
            .engine
            .snapshots()
            .values()
            .filter(|row| {
                row.discovered_process
                    .as_ref()
                    .is_some_and(|process| process.known_session_label.is_some())
            })
            .cloned()
            .collect();
        recognised.sort_by_key(|row| row.arrival_index);
        (!recognised.is_empty()).then(|| {
            app.transcripts
                .catch_up(&recognised, &std::collections::BTreeMap::new(), now())
                .1
        })
    });
    if let Some(steps) = steps {
        run_transcript_steps(steps);
    }
}

/// Brings the rows in step with the live agents, and answers the event log's lines and whether a
/// row changed. A dismissed row does not come back, and a pairing goes when its process does.
fn reconcile(app: &mut App, live: &[DiscoveredAgentProcess]) -> (Vec<String>, bool) {
    app.memory.forget_ended_processes();
    let live: Vec<DiscoveredAgentProcess> = live
        .iter()
        .map(|process| app.memory.recognised(process))
        .filter(|process| !app.engine.was_dismissed(&process.snapshot_id()))
        .collect();
    let change = app.engine.reconcile_discovered_processes(&live);
    let mut notes = Vec::new();
    for id in &change.removed_ids {
        app.exits.unwatch(id);
        notes.push(supervisor_log::withdrawn_note(id));
    }
    for row in &change.added {
        notes.push(supervisor_log::unheard_agent_note(row));
        app.watch_agent(row);
    }
    (notes, !change.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_search_at_a_time_and_the_sweeps_no_oftener_than_its_interval() {
        let mut discovery = Discovery::default();
        let start = Instant::now();
        assert!(discovery.begin(start, MAINTENANCE_INTERVAL));
        assert!(!discovery.begin(start, Duration::ZERO), "one is under way");
        discovery.searching = false;
        let soon = start + Duration::from_secs(5);
        assert!(!discovery.begin(soon, MAINTENANCE_INTERVAL));
        assert!(
            discovery.begin(soon, Duration::ZERO),
            "a person asked, whatever the sweep's interval says"
        );
        discovery.searching = false;
        assert!(discovery.begin(soon + MAINTENANCE_INTERVAL, MAINTENANCE_INTERVAL));
    }
}
