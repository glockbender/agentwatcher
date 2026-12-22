//! The transcript watcher's shell: the core's `TranscriptWatcher` decides what is read and when,
//! `agent_watch_windows::transcript_files` reads, and this owns the one-shot timer, the thread a
//! read runs on and what comes back of it, as Swift's `TranscriptWatcher` does around the same
//! rules.
//!
//! Every call answers with the watcher's steps, which the caller runs once it holds no borrow
//! of the app: a step may start a timer whose firing, or a thread whose result, comes back
//! through the event loop and borrows the app again. A read always comes back, cancelled or
//! not, because the watcher keeps it in flight until `finish` hears of it.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_watch_core::history::RememberedWait;
use agent_watch_core::supervisor_log;
use agent_watch_core::transcript_watcher::{
    ReadRequest, ReadResult, TranscriptUpdate, TranscriptWatcher, WatcherStep,
};
use agent_watch_core::usage::AgentUsageLimits;
use agent_watch_core::{Moment, SessionSnapshot, SessionStateEngine};
use agent_watch_windows::transcript_files::{TranscriptRoots, perform};
use slint::{Timer, TimerMode};

pub type Steps = Vec<WatcherStep<PathBuf>>;

pub struct Transcripts {
    watcher: TranscriptWatcher<PathBuf>,
    /// `None` when there is no home to find the agents' folders in: nothing is read then.
    roots: Option<TranscriptRoots>,
    /// The interval the settings file names, `None` for off.
    poll: Option<Duration>,
    timer: Timer,
    /// Set to stop the read under way between two of its jobs.
    cancel: Option<Arc<AtomicBool>>,
    /// The rows the watcher was last told of, so it is told only of a change, as Swift tells it
    /// on each publish.
    told: Vec<SessionSnapshot>,
}

impl Transcripts {
    pub fn new(poll: Option<Duration>, roots: Option<TranscriptRoots>) -> Self {
        Self {
            watcher: TranscriptWatcher::new(poll.filter(|_| roots.is_some())),
            roots,
            poll,
            timer: Timer::default(),
            cancel: None,
            told: Vec::new(),
        }
    }

    /// The rows as they are now; nothing when they are as they were.
    pub fn update(&mut self, sessions: Vec<SessionSnapshot>, now: Moment) -> Steps {
        if sessions == self.told {
            return Vec::new();
        }
        self.told.clone_from(&sessions);
        self.watcher.update(sessions, now)
    }

    /// The settings window changed the interval, or turned reading off.
    pub fn set_poll(&mut self, poll: Option<Duration>, now: Moment) -> Steps {
        self.poll = poll;
        self.watcher
            .set_poll_interval(poll.filter(|_| self.roots.is_some()), now)
    }

    /// The agents' folders, asked again after a change of the settings: a folder added is searched
    /// from the next read, and a file found in one taken off the list is not read any more.
    pub fn set_roots(&mut self, roots: TranscriptRoots, now: Moment) -> Steps {
        if self.roots.as_ref().is_none_or(|known| *known == roots) {
            return Vec::new();
        }
        let steps = self
            .watcher
            .folders_changed(now, |session, file: &PathBuf| {
                roots.hold(file, session.source())
            });
        self.roots = Some(roots);
        steps
    }

    /// Whether a transcript is being read now, as Swift's `isPolling` says it: reading is on and
    /// a read is due or under way.
    pub fn is_polling(&self) -> bool {
        self.poll.is_some()
            && self.roots.is_some()
            && (self.timer.running() || self.cancel.is_some())
    }

    /// Sessions restored from the last launch, read once: when each last did something, and what
    /// its file says of a remembered wait. Answers which sessions a read was started for: a wait
    /// of one left out is settled by the caller at once.
    pub fn catch_up(
        &mut self,
        restored: &[SessionSnapshot],
        waits: &BTreeMap<String, RememberedWait>,
        now: Moment,
    ) -> (BTreeSet<String>, Steps) {
        let catch_up = self.watcher.catch_up(restored, waits, now);
        (catch_up.taken, catch_up.steps)
    }

    /// The newest quota read from the default Codex folder; none while reading is off.
    pub const fn default_codex_usage(&self) -> Option<&AgentUsageLimits> {
        self.watcher.default_codex_usage()
    }

    /// A hook arrived at `at`: its record is probably in the file already.
    pub fn note_hook(&mut self, at: Moment, now: Moment) -> Steps {
        self.watcher.note_hook(at, now)
    }

    pub fn timer_fired(&mut self, generation: u64, now: Moment) -> Steps {
        self.watcher.timer_fired(generation, now)
    }

    pub fn finish(
        &mut self,
        generation: u64,
        results: Vec<ReadResult<PathBuf>>,
        now: Moment,
    ) -> Steps {
        self.cancel = None;
        self.watcher.finish(generation, results, now)
    }

    /// Runs the steps that need nothing but this: the timer and the read. What the reads found
    /// is handed back for the engine, with the steps left as they were.
    pub fn run(
        &mut self,
        steps: Steps,
        now: Moment,
        on_timer: fn(u64),
        on_read: fn(u64, Vec<ReadResult<PathBuf>>),
    ) -> Vec<TranscriptUpdate> {
        let mut updates = Vec::new();
        for step in steps {
            match step {
                WatcherStep::StartTimer { at, generation } => {
                    let wait = at.elapsed_since(now).unwrap_or(Duration::ZERO);
                    self.timer
                        .start(TimerMode::SingleShot, wait, move || on_timer(generation));
                }
                WatcherStep::StopTimer => self.timer.stop(),
                WatcherStep::Read(request) => self.start_read(request, now, on_read),
                WatcherStep::CancelRead => {
                    if let Some(cancel) = &self.cancel {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
                WatcherStep::Updates(found) => updates.extend(found),
            }
        }
        updates
    }

    /// Reads on a thread of its own and hands the results to the event loop. A read that
    /// panicked answers with nothing rather than not at all.
    fn start_read(
        &mut self,
        request: ReadRequest<PathBuf>,
        now: Moment,
        on_read: fn(u64, Vec<ReadResult<PathBuf>>),
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        let roots = self.roots.clone().unwrap_or_default();
        let generation = request.generation;
        let spawned = std::thread::Builder::new()
            .name("transcripts".into())
            .spawn(move || {
                let results =
                    catch_unwind(AssertUnwindSafe(|| perform(&request, &roots, now, &cancel)))
                        .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || on_read(generation, results));
            });
        if spawned.is_err() {
            // No thread, no read: it comes back empty at once, so reading goes on.
            let _ = slint::invoke_from_event_loop(move || on_read(generation, Vec::new()));
        }
    }
}

/// What the reads found, given to the engine in Swift's order (`applyTranscript`): the facts,
/// then the newest record's age, the signals, the description, a remembered wait the file answered,
/// and last the fault, which with the wait alone may move a phase and is always set, so one that
/// cleared is cleared. True when a row changed.
/// The event log's lines for what was read go into `notes`.
pub fn apply(
    engine: &mut SessionStateEngine,
    updates: &[TranscriptUpdate],
    notes: &mut Vec<String>,
) -> bool {
    let mut changed = false;
    for update in updates {
        let id = update.session_id.as_str();
        // Every fact moves the age a row shows, so any fact is worth a redraw.
        changed |= !update.facts.is_empty();
        for fact in &update.facts {
            if let Some(row) = engine.apply_fact(fact, id) {
                notes.push(supervisor_log::transcript_fact_note(&row, fact));
            } else if engine.snapshot(id).is_none() {
                // Without this line an ending that arrived too late could not be told from one
                // that never came.
                notes.push(supervisor_log::refused_fact_note(id, fact));
            }
        }
        // After the facts: a fact is weighed against the age it has to be newer than.
        if let Some(at) = update.newest_record_at {
            changed |= engine.mark_observed(at, id).is_some();
        }
        changed |= engine.apply_signals(&update.signals, id).is_some();
        if let Some(description) = &update.description {
            changed |= engine.apply_description(description, id).is_some();
        }
        // On what the three above have just read out of the same file, as Swift's.
        if engine.remembered_waits_awaiting_evidence().contains_key(id)
            && let Some(waiting) = engine.confirm_remembered_wait(id, update.wait_evidence.as_ref())
        {
            changed = true;
            notes.push(format!(
                "{} · still waiting for you, as its transcript agrees",
                supervisor_log::label(&waiting)
            ));
        }
        if let Some(row) = engine.set_monitoring_fault(update.fault, id) {
            changed = true;
            let detail = update.fault_detail.as_deref();
            notes.push(supervisor_log::fault_note(&row, update.fault, detail));
        }
    }
    changed
}
