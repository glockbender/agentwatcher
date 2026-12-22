//! The transcript watcher's bookkeeping: which file each watched session is read from and
//! where, the reads handed out and what comes back of them, catching up after a restart,
//! switching reading on and off, and when the next read is due.
//!
//! Everything here is scheduling over values. The caller owns the timer, the thread a read runs
//! on and the files: each call answers with the steps it takes — arm or stop the one-shot timer,
//! start or cancel a read, deliver updates — and a read comes back through `finish`. What one
//! read decides is `transcript_watch`; `F` is a found file as the caller holds it.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::history::{RememberedWait, RememberedWaitEvidence};
use crate::session::{MonitoringFault, SessionPhase, SessionSnapshot};
use crate::silence;
use crate::time::Moment;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::transcript_watch::{
    LOCATE_GRACE, LOCATE_RETRY_INTERVAL, asking_subagents, is_newer_usage, is_watchable, schedule,
};
use crate::usage::AgentUsageLimits;
use crate::wire::{AgentSource, SessionDescription};

/// One session's read, as the watcher hands it out.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadJob<F> {
    pub session_id: String,
    pub source: AgentSource,
    /// The label the file is looked for under — `SessionSnapshot::transcript_label`.
    pub session_label: String,
    /// The file found before, or `None` when it is to be looked for.
    pub file: Option<F>,
    /// Where the read starts in a found file.
    pub offset: u64,
    /// Whether a file not found has waited out its grace and may be reported.
    pub reports_not_found: bool,
    /// When the session began to be watched: the boundary of the first live read.
    pub live_since: Option<Moment>,
    /// The wait this session was remembered in, when the file is asked about one.
    pub remembered_wait: Option<RememberedWait>,
    /// The one read a Codex turn gets after its Stop.
    pub is_final_read: bool,
    /// Codex subagents a person is being asked for, whose own files say whether the dialog is
    /// gone: `transcript_watch::subagent_end` over each file's tail, among this read's facts.
    pub asking_subagents: Vec<String>,
    watch: u64,
}

/// What a read is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadKind {
    /// A poll: find a file not yet found, read a found one from its offset.
    Live,
    /// Catching up after a restart: find the file and ask when it was last written, its tail
    /// and the wait — no line of it is read for facts.
    CatchUp,
}

/// A read to run away from the caller's main thread, and hand back to `finish`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadRequest<F> {
    pub generation: u64,
    pub kind: ReadKind,
    pub jobs: Vec<ReadJob<F>>,
}

/// What one job's read found.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadResult<F> {
    pub session_id: String,
    /// The file found, or `None` when it was not found or could not be read.
    pub file: Option<F>,
    pub offset: u64,
    pub facts: Vec<TranscriptFact>,
    pub fault: Option<MonitoringFault>,
    /// Which step of the read failed and what the system called it, for the log line.
    pub fault_detail: Option<String>,
    pub newest_record_at: Option<Moment>,
    pub signals: TranscriptSignals,
    /// A quota read from the default Codex folder.
    pub codex_usage: Option<AgentUsageLimits>,
    /// What the session calls itself, read only while catching up.
    pub description: Option<SessionDescription>,
    /// What the file says about a remembered wait, when one was asked about.
    pub wait_evidence: Option<RememberedWaitEvidence>,
}

/// What one poll of one session's transcript produced.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptUpdate {
    pub session_id: String,
    pub facts: Vec<TranscriptFact>,
    /// What the app is no longer sure of, or `None` when the read went normally. Replaces what
    /// the session carried, so a fault that has cleared is cleared here.
    pub fault: Option<MonitoringFault>,
    pub fault_detail: Option<String>,
    /// When the newest line this read picked up was written: growth is proof of life.
    pub newest_record_at: Option<Moment>,
    /// Everything the session has said about itself so far, not only what this read found.
    pub signals: TranscriptSignals,
    pub description: Option<SessionDescription>,
    /// What the file says about a remembered wait; `None` means it could not be answered.
    pub wait_evidence: Option<RememberedWaitEvidence>,
}

impl TranscriptUpdate {
    fn bare(session_id: &str, facts: Vec<TranscriptFact>, fault: Option<MonitoringFault>) -> Self {
        Self {
            session_id: session_id.to_owned(),
            facts,
            fault,
            fault_detail: None,
            newest_record_at: None,
            signals: TranscriptSignals::default(),
            description: None,
            wait_evidence: None,
        }
    }
}

/// What the caller does after a call.
#[derive(Debug, Clone, PartialEq)]
pub enum WatcherStep<F> {
    /// Arm the one-shot timer for `at`, in place of any armed before; when it fires, call
    /// `timer_fired` with `generation`.
    StartTimer {
        at: Moment,
        generation: u64,
    },
    /// Stop the armed timer.
    StopTimer,
    /// Run this read and hand what it found to `finish`.
    Read(ReadRequest<F>),
    /// Cancel the read under way; its results still come back to `finish`, which drops them.
    CancelRead,
    Updates(Vec<TranscriptUpdate>),
}

/// What `catch_up` took on, and the steps that follow.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchUp<F> {
    /// The sessions a read was started for. A caller holding a question about one left out —
    /// a remembered wait — settles it at once: nothing else will come back about it.
    pub taken: BTreeSet<String>,
    pub steps: Vec<WatcherStep<F>>,
}

#[derive(Debug, Clone)]
struct Watch<F> {
    identity: u64,
    file: Option<F>,
    offset: u64,
    first_seen_at: Moment,
    next_locate_attempt_at: Moment,
    signals: TranscriptSignals,
    /// An async question can be written just before Stop, between two reads.
    read_after_codex_stop: bool,
    session_label: String,
}

#[derive(Debug, Clone)]
struct InFlight<F> {
    started_at: Moment,
    kind: ReadKind,
    jobs: Vec<ReadJob<F>>,
}

/// Reads the tail of each working session's own transcript, and says so when it cannot.
#[derive(Debug, Clone)]
pub struct TranscriptWatcher<F> {
    poll_interval: Option<Duration>,
    watches: BTreeMap<String, Watch<F>>,
    sessions: Vec<SessionSnapshot>,
    next_read_at: Option<Moment>,
    timer_generation: u64,
    last_read_at: Option<Moment>,
    has_read: bool,
    last_hook_at: Option<Moment>,
    read: Option<InFlight<F>>,
    read_generation: u64,
    declined_catch_up_ids: BTreeSet<String>,
    default_codex_usage: Option<AgentUsageLimits>,
    identities: u64,
}

impl<F: Clone> TranscriptWatcher<F> {
    /// A watcher reading every `poll_interval`, or not at all when it is `None`.
    pub const fn new(poll_interval: Option<Duration>) -> Self {
        Self {
            poll_interval,
            watches: BTreeMap::new(),
            sessions: Vec::new(),
            next_read_at: None,
            timer_generation: 0,
            last_read_at: None,
            has_read: false,
            last_hook_at: None,
            read: None,
            read_generation: 0,
            declined_catch_up_ids: BTreeSet::new(),
            default_codex_usage: None,
            identities: 0,
        }
    }

    /// The file found for a row, if one has been. A row is watched only while its quiet might
    /// end without a hook, so a row restored at rest after a restart has none.
    pub fn transcript_file(&self, session_id: &str) -> Option<&F> {
        self.watches.get(session_id)?.file.as_ref()
    }

    /// Every row's found file, by the row's identifier.
    pub fn transcript_files(&self) -> impl Iterator<Item = (&str, &F)> {
        self.watches
            .iter()
            .filter_map(|(id, watch)| Some((id.as_str(), watch.file.as_ref()?)))
    }

    /// The newest quota read from the default Codex folder.
    pub const fn default_codex_usage(&self) -> Option<&AgentUsageLimits> {
        self.default_codex_usage.as_ref()
    }

    /// When the armed timer fires, or `None` when none is armed.
    pub const fn next_read_at(&self) -> Option<Moment> {
        self.next_read_at
    }

    /// The armed timer's moment and the generation it fires with, or `None` when none is armed.
    pub const fn armed_timer(&self) -> Option<(Moment, u64)> {
        match self.next_read_at {
            Some(at) => Some((at, self.timer_generation)),
            None => None,
        }
    }

    /// The generation a read handed out now would carry. A read under way that carries another
    /// was cancelled, and so is one handed back under another.
    pub const fn read_generation(&self) -> u64 {
        self.read_generation
    }

    pub const fn is_read_under_way(&self) -> bool {
        self.read.is_some()
    }

    /// A hook arrived: the transcript now probably has something new. Nothing is read here; the
    /// next read is brought forward.
    pub fn note_hook(&mut self, at: Moment, now: Moment) -> Vec<WatcherStep<F>> {
        self.last_hook_at = Some(at);
        let mut steps = Vec::new();
        self.reschedule(now, &mut steps);
        steps
    }

    /// The rows as they are now. Kept even while reading is off, for when it is switched on.
    pub fn update(&mut self, sessions: Vec<SessionSnapshot>, now: Moment) -> Vec<WatcherStep<F>> {
        let mut steps = Vec::new();
        self.update_into(sessions, now, &mut steps);
        steps
    }

    fn update_into(
        &mut self,
        sessions: Vec<SessionSnapshot>,
        now: Moment,
        steps: &mut Vec<WatcherStep<F>>,
    ) {
        self.sessions = sessions;
        if self.poll_interval.is_none() {
            return;
        }
        let live: BTreeSet<&str> = self.sessions.iter().map(SessionSnapshot::id).collect();
        self.watches.retain(|id, _| live.contains(id.as_str()));
        for index in 0..self.sessions.len() {
            let Some(snapshot) = self.sessions.get(index) else {
                continue;
            };
            let watching = is_watchable(snapshot, now);
            let label = snapshot.transcript_label().to_owned();
            let id = snapshot.id().to_owned();
            let codex_not_completed = snapshot.source() == AgentSource::Codex
                && snapshot.phase != SessionPhase::Completed;
            let stale = self
                .watches
                .get(&id)
                .is_none_or(|watch| watch.session_label != label);
            if watching && stale {
                // A continued row can switch to a copy with its own transcript.
                let watch = self.new_watch(now, label);
                self.watches.insert(id.clone(), watch);
            }
            if codex_not_completed && let Some(watch) = self.watches.get_mut(&id) {
                watch.read_after_codex_stop = watching;
            }
        }
        self.reschedule(now, steps);
    }

    /// Forgets every row and read.
    pub fn stop(&mut self, now: Moment) -> Vec<WatcherStep<F>> {
        let mut steps = Vec::new();
        self.sessions.clear();
        self.watches.clear();
        self.declined_catch_up_ids.clear();
        self.invalidate_read(&mut steps);
        self.reschedule(now, &mut steps);
        steps
    }

    /// The agents' folders changed. A file found under a folder no longer listed cannot be
    /// read: its row starts looking again. `still_listed` says whether a found file lies under
    /// one of its agent's roots now.
    pub fn folders_changed(
        &mut self,
        now: Moment,
        still_listed: impl Fn(&SessionSnapshot, &F) -> bool,
    ) -> Vec<WatcherStep<F>> {
        let mut steps = Vec::new();
        self.invalidate_read(&mut steps);
        for index in 0..self.sessions.len() {
            let Some(snapshot) = self.sessions.get(index) else {
                continue;
            };
            let Some(watch) = self.watches.get(snapshot.id()) else {
                continue;
            };
            let replace = match &watch.file {
                Some(file) if still_listed(snapshot, file) => continue,
                Some(_) => Some(watch.read_after_codex_stop),
                None => None,
            };
            let id = snapshot.id().to_owned();
            let label = snapshot.transcript_label().to_owned();
            if let Some(read_after_codex_stop) = replace {
                let mut fresh = self.new_watch(now, label);
                fresh.read_after_codex_stop = read_after_codex_stop;
                self.watches.insert(id, fresh);
            } else if let Some(watch) = self.watches.get_mut(&id) {
                watch.next_locate_attempt_at = now;
            }
        }
        self.reschedule(now, &mut steps);
        steps
    }

    /// Applies a change of interval, including turning reading off.
    ///
    /// Turning it off clears every fault it had reported: a warning left behind by a reader no
    /// longer running would be a claim about a session nobody watches. Turning it on catches up
    /// the Codex rows at rest when no quota is held yet, so the menu can show one.
    pub fn set_poll_interval(
        &mut self,
        poll_interval: Option<Duration>,
        now: Moment,
    ) -> Vec<WatcherStep<F>> {
        self.poll_interval = poll_interval;
        let mut steps = Vec::new();
        if poll_interval.is_none() {
            self.invalidate_read(&mut steps);
            self.watches.clear();
            self.declined_catch_up_ids.clear();
            self.default_codex_usage = None;
            self.reschedule(now, &mut steps);
            steps.push(WatcherStep::Updates(
                self.sessions
                    .iter()
                    .map(|row| TranscriptUpdate::bare(row.id(), Vec::new(), None))
                    .collect(),
            ));
            return steps;
        }
        let sessions = std::mem::take(&mut self.sessions);
        self.update_into(sessions, now, &mut steps);
        if self.default_codex_usage.is_none() {
            let rows: Vec<SessionSnapshot> = self
                .sessions
                .iter()
                .filter(|row| {
                    row.source() == AgentSource::Codex
                        && row.phase != SessionPhase::SessionClosed
                        && !is_watchable(row, now)
                })
                .cloned()
                .collect();
            let catch_up = self.catch_up(&rows, &BTreeMap::new(), now);
            steps.extend(catch_up.steps);
        }
        steps
    }

    /// The armed timer fired. One from before the last change of timer is ignored.
    pub fn timer_fired(&mut self, generation: u64, now: Moment) -> Vec<WatcherStep<F>> {
        if generation != self.timer_generation {
            return Vec::new();
        }
        // The timer is spent the moment it fires, so it is dropped before anything else can
        // decide there is still one.
        self.next_read_at = None;
        self.timer_generation = self.timer_generation.wrapping_add(1);
        self.poll(now)
    }

    /// Reads every session that needs it.
    pub fn poll(&mut self, now: Moment) -> Vec<WatcherStep<F>> {
        let mut steps = Vec::new();
        if self.poll_interval.is_none() || self.read.is_some() {
            // Deliberately schedules nothing: the moment this tick would compute has passed, so
            // it would fire again at once for as long as the read takes. `finish` schedules.
            return steps;
        }
        self.last_read_at = Some(now);
        self.has_read = true;
        let jobs = self.make_jobs(now);
        if jobs.is_empty() {
            let updates = self.merge(Vec::new(), now, now);
            if !updates.is_empty() {
                steps.push(WatcherStep::Updates(updates));
            }
        } else {
            self.start_read(ReadKind::Live, jobs, now, &mut steps);
        }
        self.reschedule(now, &mut steps);
        steps
    }

    /// Catches up sessions restored from a previous launch, once and not on the timer: the file
    /// is asked when it was last written and, for a remembered wait, what it says about it — no
    /// line is read for facts, because a restored session's phase has to come from its first
    /// real hook.
    ///
    /// Declined while reading is off — the setting promises the file is not read — and while
    /// another read runs, when the rows are asked again as it ends; the waits are not kept,
    /// since the caller settles a declined one at once.
    pub fn catch_up(
        &mut self,
        restored: &[SessionSnapshot],
        waits: &BTreeMap<String, RememberedWait>,
        now: Moment,
    ) -> CatchUp<F> {
        let mut steps = Vec::new();
        if self.poll_interval.is_none() {
            return CatchUp {
                taken: BTreeSet::new(),
                steps,
            };
        }
        if self.read.is_some() {
            self.declined_catch_up_ids
                .extend(restored.iter().map(|row| row.id().to_owned()));
            return CatchUp {
                taken: BTreeSet::new(),
                steps,
            };
        }
        let mut jobs = Vec::new();
        for snapshot in restored {
            if self.watches.contains_key(snapshot.id()) {
                continue;
            }
            let label = snapshot.transcript_label().to_owned();
            let watch = self.new_watch(now, label.clone());
            let identity = watch.identity;
            self.watches.insert(snapshot.id().to_owned(), watch);
            jobs.push(ReadJob {
                session_id: snapshot.id().to_owned(),
                source: snapshot.source(),
                session_label: label,
                file: None,
                offset: 0,
                // A session from a previous launch may have had its file cleaned away long
                // ago; a warning at every launch would say nothing.
                reports_not_found: false,
                live_since: None,
                remembered_wait: waits.get(snapshot.id()).cloned(),
                is_final_read: false,
                asking_subagents: Vec::new(),
                watch: identity,
            });
        }
        let taken = jobs.iter().map(|job| job.session_id.clone()).collect();
        if !jobs.is_empty() {
            self.start_read(ReadKind::CatchUp, jobs, now, &mut steps);
        }
        CatchUp { taken, steps }
    }

    /// What a read handed out with `generation` found. A read cancelled meanwhile is dropped:
    /// a final Codex read is booked again, a catch-up asked again for the rows it still owns.
    pub fn finish(
        &mut self,
        generation: u64,
        results: Vec<ReadResult<F>>,
        now: Moment,
    ) -> Vec<WatcherStep<F>> {
        let mut steps = Vec::new();
        let Some(read) = self.read.take() else {
            return steps;
        };
        if self.poll_interval.is_none() {
            self.reschedule(now, &mut steps);
            return steps;
        }
        if generation != self.read_generation {
            // A cancelled final pass has not delivered the facts that may precede Codex Stop.
            for job in read.jobs.iter().filter(|job| job.is_final_read) {
                if let Some(watch) = self.watches.get_mut(&job.session_id)
                    && watch.session_label == job.session_label
                {
                    watch.read_after_codex_stop = true;
                }
            }
            if read.kind == ReadKind::CatchUp {
                self.retry_invalidated_catch_ups(&read.jobs, now, &mut steps);
            }
            self.ask_declined_again(now, &mut steps);
            self.reschedule(now, &mut steps);
            return steps;
        }
        let requested: BTreeMap<&str, u64> = read
            .jobs
            .iter()
            .map(|job| (job.session_id.as_str(), job.watch))
            .collect();
        let mut updates = Vec::new();
        for result in results {
            let Some(watch) = self.watches.get_mut(&result.session_id) else {
                continue;
            };
            if requested.get(result.session_id.as_str()) != Some(&watch.identity) {
                // Nobody's result: the watch was replaced while the read ran and now looks for
                // another file. This file's address would stop it from ever looking.
                continue;
            }
            if let Some(usage) = result.codex_usage
                && is_newer_usage(self.default_codex_usage.as_ref(), &usage)
            {
                self.default_codex_usage = Some(usage);
            }
            watch.next_locate_attempt_at = if result.file.is_some() {
                read.started_at
            } else {
                // A file found and then unusable costs the same scan as one never there.
                read.started_at.after(LOCATE_RETRY_INTERVAL)
            };
            watch.file = result.file;
            watch.offset = result.offset;
            watch.signals = watch.signals.merging(&result.signals);
            updates.push(TranscriptUpdate {
                session_id: result.session_id,
                facts: result.facts,
                fault: result.fault,
                fault_detail: result.fault_detail,
                newest_record_at: result.newest_record_at,
                signals: watch.signals.clone(),
                description: result.description,
                wait_evidence: result.wait_evidence,
            });
        }
        steps.push(WatcherStep::Updates(self.merge(
            updates,
            read.started_at,
            now,
        )));
        self.ask_declined_again(now, &mut steps);
        self.reschedule(now, &mut steps);
        steps
    }

    fn new_watch(&mut self, now: Moment, session_label: String) -> Watch<F> {
        self.identities = self.identities.wrapping_add(1);
        Watch {
            identity: self.identities,
            file: None,
            offset: 0,
            first_seen_at: now,
            next_locate_attempt_at: now,
            signals: TranscriptSignals::default(),
            read_after_codex_stop: false,
            session_label,
        }
    }

    fn needs_final_read(&self, snapshot: &SessionSnapshot) -> bool {
        snapshot.phase == SessionPhase::Completed
            && self.watches.get(snapshot.id()).is_some_and(|watch| {
                watch.read_after_codex_stop && watch.session_label == snapshot.transcript_label()
            })
    }

    fn needs_read(&self, snapshot: &SessionSnapshot, now: Moment) -> bool {
        is_watchable(snapshot, now) || self.needs_final_read(snapshot)
    }

    fn make_jobs(&mut self, now: Moment) -> Vec<ReadJob<F>> {
        let mut jobs = Vec::new();
        for index in 0..self.sessions.len() {
            let Some(snapshot) = self.sessions.get(index) else {
                continue;
            };
            if !self.needs_read(snapshot, now) {
                continue;
            }
            let final_read = self.needs_final_read(snapshot);
            let id = snapshot.id().to_owned();
            let source = snapshot.source();
            let label = snapshot.transcript_label().to_owned();
            let asking = asking_subagents(snapshot);
            let mut watch = match self.watches.remove(&id) {
                Some(watch) => watch,
                None => self.new_watch(now, label.clone()),
            };
            // The extra read is consumed when it is handed out: a Stop during an earlier read
            // still gets a new one, and a missing file never keeps a finished row on the timer.
            if final_read {
                watch.read_after_codex_stop = false;
            }
            let mut job = None;
            if watch.file.is_some() || final_read || now >= watch.next_locate_attempt_at {
                if watch.file.is_none() {
                    // Booked before the scan runs, so a scan still going is not started twice.
                    watch.next_locate_attempt_at = now.after(LOCATE_RETRY_INTERVAL);
                }
                job = Some(ReadJob {
                    session_id: id.clone(),
                    source,
                    session_label: label,
                    file: watch.file.clone(),
                    offset: watch.offset,
                    reports_not_found: now
                        .elapsed_since(watch.first_seen_at)
                        .is_some_and(|age| age >= LOCATE_GRACE),
                    live_since: Some(watch.first_seen_at),
                    remembered_wait: None,
                    is_final_read: final_read,
                    asking_subagents: asking,
                    watch: watch.identity,
                });
            }
            self.watches.insert(id, watch);
            jobs.extend(job);
        }
        jobs
    }

    fn start_read(
        &mut self,
        kind: ReadKind,
        jobs: Vec<ReadJob<F>>,
        started_at: Moment,
        steps: &mut Vec<WatcherStep<F>>,
    ) {
        steps.push(WatcherStep::Read(ReadRequest {
            generation: self.read_generation,
            kind,
            jobs: jobs.clone(),
        }));
        self.read = Some(InFlight {
            started_at,
            kind,
            jobs,
        });
    }

    fn invalidate_read(&mut self, steps: &mut Vec<WatcherStep<F>>) {
        self.read_generation = self.read_generation.wrapping_add(1);
        if self.read.is_some() {
            steps.push(WatcherStep::CancelRead);
        }
    }

    /// A catch-up can be the only read an idle restored row ever gets: asked again with the
    /// current folders while the same watch still owns it.
    fn retry_invalidated_catch_ups(
        &mut self,
        jobs: &[ReadJob<F>],
        now: Moment,
        steps: &mut Vec<WatcherStep<F>>,
    ) {
        let mut retry = Vec::new();
        let mut waits = BTreeMap::new();
        let mut unresolved = Vec::new();
        for job in jobs {
            let Some(snapshot) = self.sessions.iter().find(|row| row.id() == job.session_id) else {
                continue;
            };
            let owned = snapshot.transcript_label() == job.session_label
                && self
                    .watches
                    .get(&job.session_id)
                    .is_some_and(|watch| watch.identity == job.watch);
            if owned {
                retry.push(snapshot.clone());
                if let Some(wait) = &job.remembered_wait {
                    waits.insert(job.session_id.clone(), wait.clone());
                }
            } else if job.remembered_wait.is_some() {
                unresolved.push(TranscriptUpdate::bare(&job.session_id, Vec::new(), None));
            }
        }
        for row in &retry {
            self.watches.remove(row.id());
        }
        if !retry.is_empty() {
            steps.extend(self.catch_up(&retry, &waits, now).steps);
        }
        if !unresolved.is_empty() {
            steps.push(WatcherStep::Updates(unresolved));
        }
    }

    /// Only the rows still in the list, as they are now.
    fn ask_declined_again(&mut self, now: Moment, steps: &mut Vec<WatcherStep<F>>) {
        let declined = std::mem::take(&mut self.declined_catch_up_ids);
        let rows: Vec<SessionSnapshot> = self
            .sessions
            .iter()
            .filter(|row| declined.contains(row.id()))
            .cloned()
            .collect();
        if !rows.is_empty() {
            steps.extend(self.catch_up(&rows, &BTreeMap::new(), now).steps);
        }
    }

    /// Adds the one fault that is not about a file: a session that stopped speaking while
    /// claiming to work. The rows are picked as they are `now`; the fault is judged at `at`,
    /// the moment of the read.
    fn merge(
        &self,
        updates: Vec<TranscriptUpdate>,
        at: Moment,
        now: Moment,
    ) -> Vec<TranscriptUpdate> {
        let mut by_id: BTreeMap<String, TranscriptUpdate> = updates
            .into_iter()
            .map(|update| (update.session_id.clone(), update))
            .collect();
        for snapshot in self.sessions.iter().filter(|row| is_watchable(row, now)) {
            let existing = by_id.get(snapshot.id());
            let Some(fault) = silence::fault(
                snapshot,
                existing.is_some_and(|update| update.fault.is_some()),
                existing.is_some_and(|update| update.newest_record_at.is_some()),
                self.watches
                    .get(snapshot.id())
                    .is_some_and(|watch| watch.file.is_some()),
                at,
                silence::DEFAULT_UNEXPLAINED_AFTER,
            ) else {
                continue;
            };
            let facts = existing
                .map(|update| update.facts.clone())
                .unwrap_or_default();
            by_id.insert(
                snapshot.id().to_owned(),
                TranscriptUpdate::bare(snapshot.id(), facts, Some(fault)),
            );
        }
        by_id.into_values().collect()
    }

    fn cancel_timer(&mut self, steps: &mut Vec<WatcherStep<F>>) {
        self.timer_generation = self.timer_generation.wrapping_add(1);
        if self.next_read_at.take().is_some() {
            steps.push(WatcherStep::StopTimer);
        }
    }

    fn reschedule(&mut self, now: Moment, steps: &mut Vec<WatcherStep<F>>) {
        let needed = self.sessions.iter().any(|row| self.needs_read(row, now));
        let Some(floor) = self.poll_interval.filter(|_| needed) else {
            self.cancel_timer(steps);
            self.last_read_at = None;
            self.has_read = false;
            return;
        };
        // Anchored once, when reading starts: taking `now` each time would push the first read
        // further away with every update.
        let anchor = *self.last_read_at.get_or_insert(now);
        let due = schedule(floor).next_read(anchor, self.last_hook_at, !self.has_read);
        if self.next_read_at == Some(due) {
            return;
        }
        self.cancel_timer(steps);
        self.next_read_at = Some(due);
        steps.push(WatcherStep::StartTimer {
            at: due,
            generation: self.timer_generation,
        });
    }
}
