//! When the app measures what the agents cost, and what it writes about it.
//!
//! Every five seconds while the monitor is on and a row is open; not at all otherwise, which is
//! the rule against polling with nothing to watch. One pass runs at a time and away from the
//! caller's thread: `ResourceMonitor` hands out a `PassRequest`, the caller samples the machine
//! and builds the report with `resource_attribution::report`, and hands it back to `finish`. A
//! pass that outlived what it was asked for is not taken in.
//!
//! The timer, the sampler, the thread and the clock are the caller's: each call says what to do
//! with them in `MonitorStep`s, and every moment is handed in.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::resource_attribution::root_process_ids_of_all;
use crate::resource_figures::format::memory;
use crate::resources::{ResourceReport, ResourceUsage};
use crate::session::{SessionPhase, SessionSnapshot};
use crate::time::Moment;

/// How often the timer asks for a pass.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// How often a report goes into the debug log: the log keeps a few hundred lines, and a line per
/// pass would push the events out of it within the hour.
pub const LOG_INTERVAL: Duration = Duration::from_secs(60);

/// Whether there is anything to sample: the monitor is on and a row is still open. A Codex
/// thread in ChatGPT.app counts without a process of its own.
pub fn should_sample(is_enabled: bool, sessions: &[SessionSnapshot]) -> bool {
    is_enabled
        && sessions
            .iter()
            .any(|session| session.phase != SessionPhase::SessionClosed)
}

/// One pass to run: sample these process trees at this moment and count them for these rows,
/// over the report before.
#[derive(Debug, Clone, PartialEq)]
pub struct PassRequest {
    pub generation: u64,
    pub at: Moment,
    pub root_process_ids: BTreeSet<i32>,
    pub open_sessions: Vec<SessionSnapshot>,
    pub previous: Option<ResourceReport>,
}

/// What a call asks of the caller, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum MonitorStep {
    /// Start the repeating timer at the monitor's interval.
    StartTimer,
    /// Stop the timer.
    StopTimer,
    /// Run this pass and hand its report to `finish`.
    Pass(Box<PassRequest>),
    /// A new report is kept: show it.
    Report,
    /// The report was dropped because no row is open any more: what showed it shows nothing now.
    Cleared,
    /// Write this line into the debug log.
    Log(String),
}

/// The monitor's schedule, without its timer or its sampler.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceMonitor {
    is_enabled: bool,
    sessions: Vec<SessionSnapshot>,
    interval: Duration,
    timer: bool,
    pass_under_way: bool,
    /// Moved on whenever the timer stops, so a pass under way then is not taken in.
    generation: u64,
    report: Option<ResourceReport>,
    last_logged_at: Option<Moment>,
}

impl ResourceMonitor {
    pub const fn new(is_enabled: bool, interval: Duration) -> Self {
        Self {
            is_enabled,
            sessions: Vec::new(),
            interval,
            timer: false,
            pass_under_way: false,
            generation: 0,
            report: None,
            last_logged_at: None,
        }
    }

    /// The report kept now, if any.
    pub const fn report(&self) -> Option<&ResourceReport> {
        self.report.as_ref()
    }

    /// Whether a timer is kept: the one cost the monitor has while nothing is shown.
    pub const fn is_sampling(&self) -> bool {
        self.timer
    }

    /// Whether a pass is running now.
    pub const fn is_pass_under_way(&self) -> bool {
        self.pass_under_way
    }

    /// Turning the monitor off drops the figures it had and when it last wrote to the log.
    pub fn set_enabled(&mut self, enabled: bool, now: Moment) -> Vec<MonitorStep> {
        self.is_enabled = enabled;
        if !enabled {
            self.report = None;
            self.last_logged_at = None;
        }
        self.update_timer(now)
    }

    pub fn sessions_changed(
        &mut self,
        sessions: &[SessionSnapshot],
        now: Moment,
    ) -> Vec<MonitorStep> {
        sessions.clone_into(&mut self.sessions);
        self.update_timer(now)
    }

    /// The timer was stopped: a pass under way now is not taken in.
    pub fn stop(&mut self) -> Vec<MonitorStep> {
        let steps = if self.timer {
            vec![MonitorStep::StopTimer]
        } else {
            Vec::new()
        };
        self.timer = false;
        self.generation = self.generation.wrapping_add(1);
        steps
    }

    /// A pass now rather than at the next tick, as an opening menu wants; nothing while the
    /// timer is stopped.
    pub fn sample_soon(&mut self, now: Moment) -> Vec<MonitorStep> {
        if !self.timer {
            return Vec::new();
        }
        self.sample_now(now)
    }

    /// The timer fired.
    pub fn tick(&mut self, now: Moment) -> Vec<MonitorStep> {
        self.sample_now(now)
    }

    /// A pass came back with its report and how long it took. It is taken in only while the
    /// monitor is on, sampling, and in the generation it was asked in; otherwise, if the timer
    /// runs again, a pass for the rows open now starts at once.
    pub fn finish(
        &mut self,
        report: ResourceReport,
        generation: u64,
        milliseconds: f64,
        now: Moment,
    ) -> Vec<MonitorStep> {
        self.pass_under_way = false;
        if !self.is_enabled || generation != self.generation || !self.timer {
            if self.timer {
                return self.sample_now(now);
            }
            return Vec::new();
        }
        let mut steps = vec![MonitorStep::Report];
        let log_due = self.last_logged_at.is_none_or(|last| {
            report
                .sampled_at
                .elapsed_since(last)
                .is_some_and(|elapsed| elapsed >= LOG_INTERVAL)
        });
        if log_due {
            self.last_logged_at = Some(report.sampled_at);
            steps.push(MonitorStep::Log(summary(&report, milliseconds)));
        }
        self.report = Some(report);
        steps
    }

    fn update_timer(&mut self, now: Moment) -> Vec<MonitorStep> {
        if !should_sample(self.is_enabled, &self.sessions) {
            let was_reading = self.timer || self.report.is_some();
            let mut steps = self.stop();
            // With nothing open there is no next reading, and a report kept now would be shown
            // as the current one for as long as no row opens.
            self.report = None;
            if self.is_enabled && was_reading {
                steps.push(MonitorStep::Cleared);
            }
            return steps;
        }
        if self.timer {
            return Vec::new();
        }
        self.timer = true;
        let mut steps = vec![MonitorStep::StartTimer];
        steps.extend(self.sample_now(now));
        steps
    }

    /// The shortest stretch a load is counted over: a report younger than a fifth of the
    /// interval is fresh enough. A clock set back gives it a negative age, which is not fresh.
    fn sample_now(&mut self, now: Moment) -> Vec<MonitorStep> {
        if !should_sample(self.is_enabled, &self.sessions) || self.pass_under_way {
            return Vec::new();
        }
        if let Some(report) = &self.report {
            let fresh = now
                .elapsed_since(report.sampled_at)
                .is_some_and(|age| age < self.interval / 5);
            if fresh {
                return Vec::new();
            }
        }
        self.pass_under_way = true;
        let open_sessions: Vec<SessionSnapshot> = self
            .sessions
            .iter()
            .filter(|session| session.phase != SessionPhase::SessionClosed)
            .cloned()
            .collect();
        vec![MonitorStep::Pass(Box::new(PassRequest {
            generation: self.generation,
            at: now,
            root_process_ids: root_process_ids_of_all(&open_sessions),
            open_sessions,
            previous: self.report.clone(),
        }))]
    }
}

/// One line for the debug log. Figures only: no path, no name of a project.
pub fn summary(report: &ResourceReport, milliseconds: f64) -> String {
    let mut session_total = ResourceUsage::ZERO;
    for session in report.sessions.values() {
        session_total.add(session.total);
    }
    let mut host_total = ResourceUsage::ZERO;
    for host in &report.hosts {
        host_total.add(host.total);
    }
    let loads: Vec<f64> = report
        .sessions
        .values()
        .filter_map(|session| session.cpu_load)
        .chain(report.hosts.iter().filter_map(|host| host.cpu_load))
        .collect();
    let mut parts = vec![
        format!(
            "Resources · {} sessions {}",
            report.sessions.len(),
            memory(session_total.footprint)
        ),
        format!("shared hosts {}", memory(host_total.footprint)),
        format!("helpers {}", memory(report.totals.helpers.footprint)),
        format!("commands {}", memory(report.totals.commands.footprint)),
        format!(
            "unattributed {}",
            memory(report.totals.unattributed.footprint)
        ),
    ];
    if !loads.is_empty() {
        parts.push(format!("{:.2} cores", loads.iter().sum::<f64>()));
    }
    if let Some(own) = report.agent_watch {
        parts.push(format!("Agent Watch {}", memory(own.footprint)));
    }
    if let Some(machine) = report.machine.filter(|machine| machine.swap_total > 0) {
        parts.push(format!(
            "swap {} of {}",
            memory(machine.swap_used),
            memory(machine.swap_total)
        ));
    }
    parts.push(format!("pass {milliseconds:.1} ms"));
    parts.join(" · ")
}
