//! What the agents' processes cost the machine, as values.
//!
//! Nothing here looks at a process: whoever samples the machine hands in a `ProcessTable`, and
//! `resource_attribution` splits it between the rows. Processor time is seconds with a
//! fraction rather than a `Duration`, because the arithmetic that turns it into a load takes
//! time off one bucket and gives it to another, and passes below zero on the way.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::spelling::spelled;
use crate::time::Moment;
use crate::wire::AgentSource;

/// The session a process's environment names, already turned into the label a row answers to.
///
/// Both agents put their session's identifier in front of every command they start, and the
/// command keeps it after its parent is gone — the only thing that ties an orphan back to its
/// session. The raw identifier is labelled where it is read and never kept (ADR-0001).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SessionMarker {
    pub source: AgentSource,
    /// `label_for_raw_identifier` of the identifier the agent exported.
    pub label: String,
}

impl SessionMarker {
    pub fn new(source: AgentSource, label: &str) -> Self {
        Self {
            source,
            label: label.to_owned(),
        }
    }
}

/// One process as the resource sampler saw it at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct SampledProcess {
    pub process_id: i32,
    pub parent_process_id: i32,
    /// When the process started, in whatever count the sampler reads. Only ever compared
    /// with itself: a process number that comes back with another start is another process.
    pub started_at: Option<u64>,
    /// The executable's file name, never its path: what a helper is called (`plata-mcp`).
    pub name: String,
    /// Bytes of the process's own memory, compressed and swapped pages included.
    pub footprint: u64,
    /// Bytes of that memory in RAM right now.
    pub resident: u64,
    /// Seconds of processor time the process itself has used.
    pub cpu_time: f64,
    /// Seconds used by the children the process waited for after they ended.
    pub finished_children_cpu_time: f64,
    /// The sessions the environment names. Usually none or one; two when one agent was
    /// started from inside the other and inherited its marker.
    pub markers: Vec<SessionMarker>,
    /// Where the process works. Read only for the helpers of a shared host, as the key that
    /// groups them by project; never shown and never written to a log.
    pub working_directory: Option<String>,
}

impl SampledProcess {
    /// A process nothing is known about but its place in the tree and its name.
    pub fn new(process_id: i32, parent_process_id: i32, name: &str) -> Self {
        Self {
            process_id,
            parent_process_id,
            started_at: None,
            name: name.to_owned(),
            footprint: 0,
            resident: 0,
            cpu_time: 0.0,
            finished_children_cpu_time: 0.0,
            markers: Vec::new(),
            working_directory: None,
        }
    }
}

/// A process that holds many sessions and names none of them: Codex's `app-server` runs every
/// thread of its desktop application, and another one those of every terminal. Its rows have no
/// process of their own, so the sampler finds it rather than a row naming it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SharedAgentHost {
    pub process_id: i32,
    pub source: AgentSource,
    /// Whether it is part of the agent's desktop application, or a server of its own that serves
    /// terminals.
    pub in_application: bool,
}

/// The process an agent's desktop application starts from, with everything under it that no
/// row or shared host claims: the windows, and the MCP servers the application's own chat runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesktopApplication {
    pub process_id: i32,
    /// The application's name as a person knows it, «Claude.app».
    pub name: String,
}

impl DesktopApplication {
    pub fn new(process_id: i32, name: &str) -> Self {
        Self {
            process_id,
            name: name.to_owned(),
        }
    }
}

/// Processor time of the whole machine, in the system's own ticks, counted since it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessorTicks {
    pub busy: u64,
    pub total: u64,
    pub cores: u32,
}

spelled! {
    /// How hard the system is pressed for memory, as it says itself. Spelled as the Swift app
    /// spells `MemoryPressure` on the bridge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MemoryPressure {
        Normal = "normal",
        Warning = "warning",
        Critical = "critical",
    }
}

/// The machine's memory, beside which the agents' share is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineMemory {
    pub physical: u64,
    /// Memory in use: the processes' own memory and what the system holds for itself. File
    /// cache and memory that can be dropped at once are left out.
    pub used: Option<u64>,
    pub swap_used: u64,
    pub swap_total: u64,
    pub pressure: Option<MemoryPressure>,
}

/// Everything one pass of the sampler found: the processes that can belong to a session, the
/// shared hosts among them, and the figures that belong to nobody's session.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessTable {
    pub sampled_at: Moment,
    pub processes: Vec<SampledProcess>,
    pub hosts: Vec<SharedAgentHost>,
    pub applications: Vec<DesktopApplication>,
    pub agent_watch: Option<ResourceUsage>,
    pub machine: Option<MachineMemory>,
    pub processor: Option<ProcessorTicks>,
}

impl ProcessTable {
    /// The processes alone: no shared host, no application and nothing about the machine.
    pub fn new(sampled_at: Moment, processes: Vec<SampledProcess>) -> Self {
        Self {
            sampled_at,
            processes,
            hosts: Vec::new(),
            applications: Vec::new(),
            agent_watch: None,
            machine: None,
            processor: None,
        }
    }
}

/// Memory and processor time of a group of processes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ResourceUsage {
    pub footprint: u64,
    pub resident: u64,
    /// Seconds used so far, by the processes and by the children they waited for.
    pub cpu_time: f64,
    pub process_count: usize,
}

impl ResourceUsage {
    pub const ZERO: Self = Self {
        footprint: 0,
        resident: 0,
        cpu_time: 0.0,
        process_count: 0,
    };

    /// Counts `other` in. A sum no count can hold stops at the count's end: a figure that is
    /// wrong by being too small is still a figure, and monitoring does not stop for it.
    pub fn add(&mut self, other: Self) {
        self.footprint = self.footprint.saturating_add(other.footprint);
        self.resident = self.resident.saturating_add(other.resident);
        self.cpu_time += other.cpu_time;
        self.process_count = self.process_count.saturating_add(other.process_count);
    }
}

/// What a part of a session is, from the agent's side of the tree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourcePart {
    /// The agent's own process. Claude's subagents run inside it.
    Agent,
    /// A long-lived child that is not a shell, with everything under it — an MCP server.
    Helper(String),
    /// Tool commands still running: the shells the agent started and everything under them.
    Commands,
    /// Processor time of the children the agent waited for after they ended. Memory is zero:
    /// nothing of them is left.
    FinishedCommands,
    /// Processes whose parent is gone and whose environment still names the session.
    Orphans,
}

/// One session's processes, split by part.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionResources {
    pub session_id: String,
    pub parts: BTreeMap<ResourcePart, ResourceUsage>,
    pub total: ResourceUsage,
    /// Cores used over the interval since the previous report — 1 is one core fully busy —
    /// or `None` on the first report that saw the session, and on one sampled no later than
    /// the report before it.
    pub cpu_load: Option<f64>,
    /// Whether the agent runs in a server apart from its desktop application
    /// (`SessionSnapshot::runs_in_a_shared_server`): only its commands are counted here, and
    /// they are no part of what the application costs.
    pub in_shared_server: bool,
}

impl SessionResources {
    pub fn new(session_id: &str) -> Self {
        Self {
            session_id: session_id.to_owned(),
            parts: BTreeMap::new(),
            total: ResourceUsage::ZERO,
            cpu_load: None,
            in_shared_server: false,
        }
    }
}

/// What a part of a shared host is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HostPart {
    /// The host process, with every child it waited for: its counter cannot be split by
    /// thread.
    Host,
    /// A long-lived child that names no thread, grouped by name and working directory: an
    /// MCP server Codex started for the threads of one project.
    Helper {
        name: String,
        working_directory: Option<String>,
    },
    /// Commands whose thread has no live row, or that name no thread at all.
    UnclaimedCommands,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostResources {
    pub host: SharedAgentHost,
    pub parts: BTreeMap<HostPart, ResourceUsage>,
    pub total: ResourceUsage,
    pub cpu_load: Option<f64>,
}

impl HostResources {
    pub fn new(host: SharedAgentHost) -> Self {
        Self {
            host,
            parts: BTreeMap::new(),
            total: ResourceUsage::ZERO,
            cpu_load: None,
        }
    }
}

/// One desktop application's own processes, from every one of its processes the sampler
/// named.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplicationResources {
    /// «Claude.app».
    pub name: String,
    pub total: ResourceUsage,
    pub cpu_load: Option<f64>,
}

impl ApplicationResources {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            total: ResourceUsage::ZERO,
            cpu_load: None,
        }
    }
}

/// The agents' processes counted by kind, each process once.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ResourceTotals {
    /// Agents' own processes and shared hosts.
    pub agents: ResourceUsage,
    /// MCP servers and other long-lived helpers, of sessions and of hosts.
    pub helpers: ResourceUsage,
    /// Running tool commands and the time of finished ones.
    pub commands: ResourceUsage,
    pub orphans: ResourceUsage,
    /// The desktop applications' own processes: windows, and their chat's MCP servers.
    pub applications: ResourceUsage,
    /// Processes the sampler handed in that no live row answers to: what closed sessions left.
    pub unattributed: ResourceUsage,
}

impl ResourceTotals {
    pub fn all(&self) -> ResourceUsage {
        let mut sum = self.agents;
        sum.add(self.helpers);
        sum.add(self.commands);
        sum.add(self.orphans);
        sum.add(self.applications);
        sum.add(self.unattributed);
        sum
    }

    pub(crate) fn add_session_part(&mut self, usage: ResourceUsage, part: &ResourcePart) {
        match part {
            ResourcePart::Agent => self.agents.add(usage),
            ResourcePart::Helper(_) => self.helpers.add(usage),
            ResourcePart::Commands | ResourcePart::FinishedCommands => self.commands.add(usage),
            ResourcePart::Orphans => self.orphans.add(usage),
        }
    }

    pub(crate) fn add_host_part(&mut self, usage: ResourceUsage, part: &HostPart) {
        match part {
            HostPart::Host => self.agents.add(usage),
            HostPart::Helper { .. } => self.helpers.add(usage),
            HostPart::UnclaimedCommands => self.commands.add(usage),
        }
    }
}

/// What the agents cost the machine at one moment.
///
/// Made only by `resource_attribution::report`: what the next report counts a load from is
/// kept inside, and a report put together by hand would not have it. It is handed back as the
/// one before the next as it was made: its figures and what is kept inside go together.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceReport {
    pub sampled_at: Moment,
    /// Keyed by `SessionSnapshot::id`.
    pub sessions: BTreeMap<String, SessionResources>,
    /// By process number, smallest first.
    pub hosts: Vec<HostResources>,
    /// By name.
    pub applications: Vec<ApplicationResources>,
    pub totals: ResourceTotals,
    pub agent_watch: Option<ResourceUsage>,
    /// Cores Agent Watch itself used since the previous report.
    pub agent_watch_load: Option<f64>,
    pub machine: Option<MachineMemory>,
    pub processor: Option<ProcessorTicks>,
    /// Cores busy on the whole machine since the previous report.
    pub machine_load: Option<f64>,
    /// What the next report needs to turn processor time into load. Not shown.
    pub(crate) rate_basis: RateBasis,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RateBasis {
    /// Processor time of every bucket — a session, a host, an application — at `sampled_at`.
    pub(crate) cpu_time: BTreeMap<String, f64>,
    /// Tops of subtrees that hang under another bucket, with that bucket and the subtree's
    /// time: when such a subtree ends, its time lands in the other bucket's counter.
    pub(crate) boundaries: BTreeMap<i32, Boundary>,
    /// Which bucket each process counted in, and how much time it brought: a live process
    /// that changes bucket must not bring its whole life to the new one.
    pub(crate) members: BTreeMap<i32, Member>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Member {
    pub(crate) bucket: String,
    pub(crate) name: String,
    pub(crate) started_at: Option<u64>,
    pub(crate) cpu_time: f64,
    /// The part of `cpu_time` that came from children it reaped. What it reaps in the
    /// interval it changes bucket was done in the old one.
    pub(crate) finished_children_cpu_time: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Boundary {
    pub(crate) enclosing_bucket: String,
    pub(crate) started_at: Option<u64>,
    pub(crate) cpu_time: f64,
}
