//! The resource monitor's shell: the core's `ResourceMonitor` decides when a pass runs and what
//! is taken in, `agent_watch_lookup`'s sampler reads the machine, and this owns the repeating
//! timer, the thread a pass runs on and the report it brought, as Swift's `ResourceMonitor` does
//! around the same rules.
//!
//! Every call answers with the monitor's steps, which the caller runs once it holds no borrow of
//! the app: the timer's firing and a pass's end come back through the event loop and borrow the
//! app again. The sampler is handed to the pass and back, so one pass runs at a time and nothing
//! is shared between threads.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use agent_watch_core::resource_attribution::report;
use agent_watch_core::resource_monitor::{
    DEFAULT_INTERVAL, MonitorStep, PassRequest, ResourceMonitor,
};
use agent_watch_core::{Moment, ProcessTable, ResourceReport, SessionSnapshot};
use agent_watch_lookup::resource_sampler::{ProcessKernel, ProcessResourceSampler};
use slint::{Timer, TimerMode};

pub type Steps = Vec<MonitorStep>;

/// What a pass brought back to the event loop: the sampler again, and its report.
pub struct Finished {
    sampler: ProcessResourceSampler,
    report: ResourceReport,
    generation: u64,
    milliseconds: f64,
}

/// What the steps left for the caller to show and to log.
#[derive(Debug, Default, PartialEq)]
pub struct Shown {
    /// A report was kept or dropped: what shows figures shows the new ones, or none.
    pub changed: bool,
    pub log: Vec<String>,
}

pub struct Resources {
    monitor: ResourceMonitor,
    is_enabled: bool,
    /// `None` while a pass holds it.
    sampler: Option<ProcessResourceSampler>,
    timer: Timer,
    /// The rows last handed over, kept while the monitor is off so it hears them when it is
    /// turned on.
    sessions: Vec<SessionSnapshot>,
}

impl Resources {
    pub fn new(is_enabled: bool) -> Self {
        Self {
            monitor: ResourceMonitor::new(is_enabled, DEFAULT_INTERVAL),
            is_enabled,
            sampler: Some(ProcessResourceSampler::new(ProcessKernel::live())),
            timer: Timer::default(),
            sessions: Vec::new(),
        }
    }

    /// The latest report, while watching is on and a row is open.
    pub fn report(&self) -> Option<&ResourceReport> {
        self.monitor.report()
    }

    /// Whether a reading is coming: the timer runs. With no row open none is.
    pub fn is_reading(&self) -> bool {
        self.monitor.is_sampling()
    }

    /// The Resources page's main switch. Turned on, the monitor hears the rows first, as Swift's
    /// does: it took nothing from them while it was off.
    pub fn set_enabled(&mut self, enabled: bool, now: Moment) -> Steps {
        if enabled == self.is_enabled {
            return Vec::new();
        }
        self.is_enabled = enabled;
        let mut steps = Vec::new();
        if enabled {
            steps.extend(self.monitor.sessions_changed(&self.sessions, now));
        }
        steps.extend(self.monitor.set_enabled(enabled, now));
        steps
    }

    /// The rows as they are now. While the monitor is off they are only kept; nothing when they
    /// are as they were.
    pub fn update(&mut self, sessions: Vec<SessionSnapshot>, now: Moment) -> Steps {
        if sessions == self.sessions {
            return Vec::new();
        }
        self.sessions = sessions;
        if !self.is_enabled {
            return Vec::new();
        }
        self.monitor.sessions_changed(&self.sessions, now)
    }

    pub fn tick(&mut self, now: Moment) -> Steps {
        self.monitor.tick(now)
    }

    /// A pass at once, unless one runs already or nothing is read.
    pub fn sample_soon(&mut self, now: Moment) -> Steps {
        self.monitor.sample_soon(now)
    }

    /// The pass is back: the sampler is kept again, and the monitor decides whether its report is
    /// taken in.
    pub fn finish(&mut self, finished: Finished, now: Moment) -> Steps {
        self.sampler = Some(finished.sampler);
        self.monitor.finish(
            finished.report,
            finished.generation,
            finished.milliseconds,
            now,
        )
    }

    /// Runs the steps: the timer and the pass. What is to be shown and logged is handed back.
    pub fn run(&mut self, steps: Steps, on_tick: fn(), on_pass: fn(Finished)) -> Shown {
        let mut shown = Shown::default();
        for step in steps {
            match step {
                MonitorStep::StartTimer => {
                    self.timer
                        .start(TimerMode::Repeated, DEFAULT_INTERVAL, on_tick);
                }
                MonitorStep::StopTimer => self.timer.stop(),
                MonitorStep::Pass(request) => self.start_pass(*request, on_pass),
                MonitorStep::Report | MonitorStep::Cleared => shown.changed = true,
                MonitorStep::Log(line) => shown.log.push(line),
            }
        }
        shown
    }

    /// Samples on a thread of its own and hands the report to the event loop. A pass that
    /// panicked answers with a report of nothing and a new sampler rather than not at all, so the
    /// next passes still come.
    fn start_pass(&mut self, request: PassRequest, on_pass: fn(Finished)) {
        let Some(mut sampler) = self.sampler.take() else {
            // The monitor runs one pass at a time, so this is a pass it lost count of. Ending it
            // at once with nothing keeps the next ones coming, as Swift's does.
            let finished = Finished {
                sampler: ProcessResourceSampler::new(ProcessKernel::live()),
                report: nothing(&request),
                generation: request.generation,
                milliseconds: 0.0,
            };
            let _ = slint::invoke_from_event_loop(move || on_pass(finished));
            return;
        };
        // Kept for a thread that does not start: its pass still has to come back.
        let fallback = request.clone();
        let spawned = std::thread::Builder::new()
            .name("resources".into())
            .spawn(move || {
                let started = Instant::now();
                let counted = catch_unwind(AssertUnwindSafe(|| {
                    let table = sampler.sample(&request.root_process_ids, request.at);
                    report(&table, &request.open_sessions, request.previous.as_ref())
                }));
                let (sampler, report) = match counted {
                    Ok(report) => (sampler, report),
                    Err(_) => (
                        ProcessResourceSampler::new(ProcessKernel::live()),
                        nothing(&request),
                    ),
                };
                let finished = Finished {
                    sampler,
                    report,
                    generation: request.generation,
                    milliseconds: started.elapsed().as_secs_f64() * 1000.0,
                };
                let _ = slint::invoke_from_event_loop(move || on_pass(finished));
            });
        if spawned.is_err() {
            // No thread, no pass: it comes back with nothing at once, and a new sampler, since
            // the old one went with the closure.
            let finished = Finished {
                sampler: ProcessResourceSampler::new(ProcessKernel::live()),
                report: nothing(&fallback),
                generation: fallback.generation,
                milliseconds: 0.0,
            };
            let _ = slint::invoke_from_event_loop(move || on_pass(finished));
        }
    }
}

/// A report of no process, over the one before: what a pass that failed brings.
fn nothing(request: &PassRequest) -> ResourceReport {
    report(
        &ProcessTable::new(request.at, Vec::new()),
        &request.open_sessions,
        request.previous.as_ref(),
    )
}
