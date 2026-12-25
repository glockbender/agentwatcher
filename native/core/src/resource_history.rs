//! What a session used while Agent Watch watched it.
//!
//! A closed session has no live numbers, so this is what is left to show for it. Counted only
//! while watching is on, and only from what the readings saw: a session that ran for an hour
//! before watching was switched on reports the time since.
//!
//! Apart from the session's snapshot on purpose: a figure that moves with every reading would
//! make every row look changed, and a row is rebuilt only when its snapshot is.

use std::collections::{BTreeMap, BTreeSet};

use crate::resources::ResourceReport;
use crate::time::Moment;

/// The most memory a session held at once, and the processor time it used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionResourceRecord {
    /// Bytes of footprint, the largest any reading gave the session (ADR-0024).
    pub peak_footprint: u64,
    /// Seconds of CPU: each reading's load times the time since the reading before it.
    pub cpu_time: f64,
    /// The last reading that held the session. Old records go first when the history is
    /// pruned.
    pub last_seen_at: Moment,
}

/// Every session's record, kept from reading to reading.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceHistory {
    records: BTreeMap<String, SessionResourceRecord>,
    limit: usize,
    /// When the last reading was taken: a load is cores, and the time since this turns it
    /// into seconds of CPU.
    last_sampled_at: Option<Moment>,
}

impl Default for ResourceHistory {
    fn default() -> Self {
        Self::new(BTreeMap::new(), Self::DEFAULT_LIMIT)
    }
}

impl ResourceHistory {
    /// How many records the history keeps by default: room for every open session and for a
    /// few days of closed ones.
    pub const DEFAULT_LIMIT: usize = 500;

    /// A history that starts from `records` — what a previous launch kept — and holds no more
    /// than `limit` of them once a reading is added.
    pub fn new(records: BTreeMap<String, SessionResourceRecord>, limit: usize) -> Self {
        Self {
            records,
            limit,
            last_sampled_at: None,
        }
    }

    /// Keyed by `SessionSnapshot::id`.
    pub fn records(&self) -> &BTreeMap<String, SessionResourceRecord> {
        &self.records
    }

    /// Takes one reading in.
    ///
    /// A reading's load is the CPU time spent since the reading before it, divided by the
    /// time between them, so load times that time is the CPU time itself. A reading with no
    /// load — the first after launch, or after watching was switched back on — adds memory
    /// only, so the time watching was off is never counted.
    pub fn add(&mut self, report: &ResourceReport) {
        let interval = self
            .last_sampled_at
            .and_then(|last| report.sampled_at.elapsed_since(last))
            .map(|interval| interval.as_secs_f64())
            .filter(|seconds| *seconds > 0.0);
        self.last_sampled_at = Some(report.sampled_at);
        for session in report.sessions.values() {
            let record =
                self.records
                    .entry(session.session_id.clone())
                    .or_insert(SessionResourceRecord {
                        peak_footprint: 0,
                        cpu_time: 0.0,
                        last_seen_at: report.sampled_at,
                    });
            record.peak_footprint = record.peak_footprint.max(session.total.footprint);
            if let Some((load, interval)) = session.cpu_load.zip(interval) {
                record.cpu_time += load * interval;
            }
            record.last_seen_at = report.sampled_at;
        }
        self.prune();
    }

    /// Drops the records seen longest ago, past `limit`.
    fn prune(&mut self) {
        let excess = self.records.len().saturating_sub(self.limit);
        if excess == 0 {
            return;
        }
        let mut oldest: Vec<(Moment, String)> = self
            .records
            .iter()
            .map(|(id, record)| (record.last_seen_at, id.clone()))
            .collect();
        oldest.sort();
        for (_, id) in oldest.into_iter().take(excess) {
            self.records.remove(&id);
        }
    }
}

/// The history, and which open sessions this launch has measured: it is written when one of them
/// ends, because the figures of an open session move with every reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptResources {
    history: ResourceHistory,
    /// Sessions a reading held that have not been seen to end since.
    measured: BTreeSet<String>,
}

impl KeptResources {
    /// Goes on from the records a previous launch wrote.
    pub fn new(records: BTreeMap<String, SessionResourceRecord>) -> Self {
        Self {
            history: ResourceHistory::new(records, ResourceHistory::DEFAULT_LIMIT),
            measured: BTreeSet::new(),
        }
    }

    pub fn records(&self) -> &BTreeMap<String, SessionResourceRecord> {
        self.history.records()
    }

    pub fn add(&mut self, report: &ResourceReport) {
        self.history.add(report);
        self.measured.extend(report.sessions.keys().cloned());
    }

    /// Whether some open session was measured: until then its end writes nothing.
    pub fn awaits_an_end(&self) -> bool {
        !self.measured.is_empty()
    }

    /// Takes the sessions that are open now. Whether one that was measured has ended, by closing
    /// or by its row leaving the list, so that the records go to disk.
    pub fn open_sessions_changed(&mut self, open: &BTreeSet<String>) -> bool {
        let before = self.measured.len();
        self.measured.retain(|id| open.contains(id));
        self.measured.len() < before
    }
}
