//! What the resource tests share: a row, a sampled process and a table, written as briefly as
//! the cases read.

use std::time::Duration;

use agent_watch_core::{
    AgentSource, Moment, ProcessTable, ResourcePart, ResourceUsage, SampledProcess, SessionMarker,
    SessionPhase, SessionSnapshot, SharedAgentHost,
};

pub const MEGABYTE: u64 = 1 << 20;

/// The moment the first table of a case is sampled at.
pub fn start() -> Moment {
    Moment::from_unix_seconds(1_000_000)
}

/// `seconds` after `start`.
pub fn after(seconds: u64) -> Moment {
    start().after(Duration::from_secs(seconds))
}

/// An idle Claude row whose agent is the process `process_id`.
pub fn row(label: &str, process_id: i32) -> SessionSnapshot {
    let mut row = thread(label, AgentSource::Claude);
    row.agent_process_id = Some(process_id);
    row
}

/// An idle row with no process of its own, as a thread of a shared host is.
pub fn thread(label: &str, source: AgentSource) -> SessionSnapshot {
    SessionSnapshot::new(&SessionSnapshot::id_for(source, label), source, 0, start())
}

pub fn at_index(mut row: SessionSnapshot, index: i64) -> SessionSnapshot {
    row.arrival_index = index;
    row
}

pub fn closed(mut row: SessionSnapshot) -> SessionSnapshot {
    row.phase = SessionPhase::SessionClosed;
    row
}

pub fn marker(label: &str) -> SessionMarker {
    SessionMarker::new(AgentSource::Claude, label)
}

pub fn codex_marker(label: &str) -> SessionMarker {
    SessionMarker::new(AgentSource::Codex, label)
}

pub fn codex_host(process_id: i32) -> SharedAgentHost {
    SharedAgentHost {
        process_id,
        source: AgentSource::Codex,
        in_application: true,
    }
}

pub fn process(process_id: i32, parent: i32, name: &str) -> SampledProcess {
    SampledProcess::new(process_id, parent, name)
}

/// What a case says about a process beyond its place in the tree.
pub trait Sampled {
    /// Footprint in megabytes, half of it resident.
    #[must_use]
    fn megabytes(self, megabytes: u64) -> Self;
    #[must_use]
    fn cpu(self, seconds: f64) -> Self;
    /// Seconds of the children the process waited for.
    #[must_use]
    fn finished(self, seconds: f64) -> Self;
    #[must_use]
    fn marked(self, marker: SessionMarker) -> Self;
    #[must_use]
    fn in_folder(self, folder: &str) -> Self;
    #[must_use]
    fn started(self, at: u64) -> Self;
}

impl Sampled for SampledProcess {
    fn megabytes(mut self, megabytes: u64) -> Self {
        self.footprint = megabytes * MEGABYTE;
        self.resident = megabytes * MEGABYTE / 2;
        self
    }

    fn cpu(mut self, seconds: f64) -> Self {
        self.cpu_time = seconds;
        self
    }

    fn finished(mut self, seconds: f64) -> Self {
        self.finished_children_cpu_time = seconds;
        self
    }

    fn marked(mut self, marker: SessionMarker) -> Self {
        self.markers.push(marker);
        self
    }

    fn in_folder(mut self, folder: &str) -> Self {
        self.working_directory = Some(folder.to_owned());
        self
    }

    fn started(mut self, at: u64) -> Self {
        self.started_at = Some(at);
        self
    }
}

pub fn table(sampled_at: Moment, processes: Vec<SampledProcess>) -> ProcessTable {
    ProcessTable::new(sampled_at, processes)
}

pub fn table_with_hosts(
    sampled_at: Moment,
    processes: Vec<SampledProcess>,
    hosts: &[SharedAgentHost],
) -> ProcessTable {
    ProcessTable {
        hosts: hosts.to_vec(),
        ..ProcessTable::new(sampled_at, processes)
    }
}

pub fn usage(megabytes: u64, cpu: f64, processes: usize) -> ResourceUsage {
    ResourceUsage {
        footprint: megabytes * MEGABYTE,
        resident: megabytes * MEGABYTE / 2,
        cpu_time: cpu,
        process_count: processes,
    }
}

/// The part of a session a helper of this name is.
pub fn helper(name: &str) -> ResourcePart {
    ResourcePart::Helper(name.to_owned())
}

/// A footprint alone, as a case that looks only at memory writes one.
pub fn footprint(megabytes: u64) -> ResourceUsage {
    ResourceUsage {
        footprint: megabytes * MEGABYTE,
        ..ResourceUsage::ZERO
    }
}

/// Fails unless `actual` is a number within `accuracy` of `expected`.
#[track_caller]
pub fn assert_close(actual: Option<f64>, expected: f64, accuracy: f64) {
    let Some(actual) = actual else {
        panic!("expected {expected}, and there is no number at all");
    };
    assert!(
        (actual - expected).abs() <= accuracy,
        "expected {expected} within {accuracy}, got {actual}"
    );
}
