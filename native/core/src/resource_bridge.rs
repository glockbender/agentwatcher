//! What the processes cost each session, asked through the bridge (`engine_bridge::query`).
//!
//! The question carries the sampled table, the open rows and the report before this one; the
//! answer is the new report in the form the Swift app reads. The report is not kept here:
//! the app owns it and decides when to drop it, so it crosses back with the next question.
//!
//! What a report keeps for the next one's load is not shown, and the app does not read it: it
//! crosses as `previous`, the whole report written as text, which the app stores as it is and
//! hands back. So the figures and the basis they were counted from always come back together.
//!
//! A dictionary Swift keys by an enumeration or a number is a list here: `JSONEncoder` writes
//! such a dictionary as one flat list of keys and values, not as an object.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::engine_bridge::{moment, optional, snapshots};
use crate::memory_files::{SessionRecord, file_seconds};
use crate::menu::machine_line;
use crate::resource_attribution;
use crate::resource_figures::format;
use crate::resources::{
    ApplicationResources, Boundary, DesktopApplication, HostPart, HostResources, MachineMemory,
    Member, MemoryPressure, ProcessTable, ProcessorTicks, RateBasis, ResourcePart, ResourceReport,
    ResourceTotals, ResourceUsage, SampledProcess, SessionMarker, SessionResources,
    SharedAgentHost,
};
use crate::row_bridge::Figure;
use crate::session::SessionSnapshot;
use crate::spelling::Swift;
use crate::wire::AgentSource;

/// `resourceReport`: the report of `table` for `sessions`, counted from `previous`.
#[derive(Deserialize)]
pub(crate) struct Question {
    table: Table,
    sessions: Vec<SessionRecord>,
    /// What the report before this one answered as `previous`, or none for the first.
    previous: Option<String>,
}

impl Question {
    /// `{"report": …, "previous": …}`, or `None` when an argument does not convert.
    pub(crate) fn answer(self) -> Option<Value> {
        let table = self.table.table()?;
        let previous = optional(self.previous, |text| kept_report(&text)).ok()?;
        report_answer(&table, &snapshots(self.sessions)?, previous.as_ref()).map(Value::Object)
    }
}

/// `report`, what the app reads of the report of `table`, and `previous`, the whole of it as text
/// for the next one.
pub(crate) fn report_answer(
    table: &ProcessTable,
    sessions: &[SessionSnapshot],
    previous: Option<&ResourceReport>,
) -> Option<Map<String, Value>> {
    let report = resource_attribution::report(table, sessions, previous);
    let shown = serde_json::to_value(Shown::of(&report)?).ok()?;
    let kept = serde_json::to_string(&Report::of(&report)?).ok()?;
    let mut answer = Map::new();
    answer.insert("report".to_owned(), shown);
    answer.insert("previous".to_owned(), json!(kept));
    Some(answer)
}

/// The report a `previous` text holds, every figure of it, or `None` when the text is not one.
pub(crate) fn kept_report(text: &str) -> Option<ResourceReport> {
    serde_json::from_str::<Report>(text).ok()?.report()
}

// MARK: - The table

/// `ProcessTable`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Table {
    sampled_at: f64,
    processes: Vec<Sampled>,
    hosts: Vec<Host>,
    applications: Vec<Application>,
    agent_watch: Option<Usage>,
    machine: Option<Machine>,
    processor: Option<Ticks>,
}

impl Table {
    fn table(self) -> Option<ProcessTable> {
        Some(ProcessTable {
            sampled_at: moment(self.sampled_at)?,
            processes: self.processes.into_iter().map(Sampled::process).collect(),
            hosts: self.hosts.into_iter().map(Host::host).collect(),
            applications: self
                .applications
                .into_iter()
                .map(|application| DesktopApplication {
                    process_id: application.process_id,
                    name: application.name,
                })
                .collect(),
            agent_watch: self.agent_watch.map(Usage::usage),
            machine: self.machine.map(Machine::memory),
            processor: self.processor.map(Ticks::ticks),
        })
    }
}

/// `SampledProcess`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sampled {
    #[serde(rename = "processID")]
    process_id: i32,
    #[serde(rename = "parentProcessID")]
    parent_process_id: i32,
    started_at: Option<u64>,
    name: String,
    footprint: u64,
    resident: u64,
    cpu_time: f64,
    #[serde(rename = "finishedChildrenCPUTime")]
    finished_children_cpu_time: f64,
    markers: Vec<Marker>,
    working_directory: Option<String>,
}

impl Sampled {
    fn process(self) -> SampledProcess {
        SampledProcess {
            process_id: self.process_id,
            parent_process_id: self.parent_process_id,
            started_at: self.started_at,
            name: self.name,
            footprint: self.footprint,
            resident: self.resident,
            cpu_time: self.cpu_time,
            finished_children_cpu_time: self.finished_children_cpu_time,
            markers: self
                .markers
                .iter()
                .map(|marker| SessionMarker::new(marker.source, &marker.label))
                .collect(),
            working_directory: self.working_directory,
        }
    }
}

/// `SessionMarker`.
#[derive(Deserialize)]
struct Marker {
    source: AgentSource,
    label: String,
}

/// `SharedAgentHost`.
#[derive(Serialize, Deserialize)]
struct Host {
    #[serde(rename = "processID")]
    process_id: i32,
    source: AgentSource,
    #[serde(rename = "inApplication")]
    in_application: bool,
}

impl Host {
    fn of(host: SharedAgentHost) -> Self {
        Self {
            process_id: host.process_id,
            source: host.source,
            in_application: host.in_application,
        }
    }

    fn host(self) -> SharedAgentHost {
        SharedAgentHost {
            process_id: self.process_id,
            source: self.source,
            in_application: self.in_application,
        }
    }
}

/// `DesktopApplication`.
#[derive(Deserialize)]
struct Application {
    #[serde(rename = "processID")]
    process_id: i32,
    name: String,
}

/// `ResourceUsage`.
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct Usage {
    footprint: u64,
    resident: u64,
    #[serde(rename = "cpuTime")]
    cpu_time: f64,
    process_count: usize,
}

impl Usage {
    fn of(usage: &ResourceUsage) -> Self {
        Self {
            footprint: usage.footprint,
            resident: usage.resident,
            cpu_time: usage.cpu_time,
            process_count: usage.process_count,
        }
    }

    fn usage(self) -> ResourceUsage {
        ResourceUsage {
            footprint: self.footprint,
            resident: self.resident,
            cpu_time: self.cpu_time,
            process_count: self.process_count,
        }
    }
}

/// `MachineMemory`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Machine {
    physical: u64,
    used: Option<u64>,
    swap_used: u64,
    swap_total: u64,
    pressure: Option<Swift<MemoryPressure>>,
}

impl Machine {
    fn of(memory: &MachineMemory) -> Self {
        Self {
            physical: memory.physical,
            used: memory.used,
            swap_used: memory.swap_used,
            swap_total: memory.swap_total,
            pressure: memory.pressure.map(Swift),
        }
    }

    pub(crate) fn memory(self) -> MachineMemory {
        MachineMemory {
            physical: self.physical,
            used: self.used,
            swap_used: self.swap_used,
            swap_total: self.swap_total,
            pressure: self.pressure.map(|pressure| pressure.0),
        }
    }
}

/// `ProcessorTicks`.
#[derive(Serialize, Deserialize, Clone, Copy)]
pub(crate) struct Ticks {
    busy: u64,
    total: u64,
    cores: u32,
}

impl Ticks {
    fn of(ticks: &ProcessorTicks) -> Self {
        Self {
            busy: ticks.busy,
            total: ticks.total,
            cores: ticks.cores,
        }
    }

    pub(crate) fn ticks(self) -> ProcessorTicks {
        ProcessorTicks {
            busy: self.busy,
            total: self.total,
            cores: self.cores,
        }
    }
}

// MARK: - The report

/// What the app reads of a report. The menu's words are said here once a report rather than at
/// every redraw of the menu.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    sampled_at: f64,
    sessions: Vec<SessionCost>,
    codex_application: Option<Figure>,
    /// The agents' figure beside the menu's summary, and what a screen reader says for it.
    agents: Agents,
    /// The menu's machine line, or none until the memory in use could be read.
    machine_line: Option<Line>,
}

#[derive(Serialize)]
struct Agents {
    short: String,
    spoken: String,
}

#[derive(Serialize)]
struct Line {
    title: String,
    tooltip: String,
}

impl Shown {
    fn of(report: &ResourceReport) -> Option<Self> {
        let agents = report.agents();
        Some(Self {
            sampled_at: file_seconds(report.sampled_at)?,
            sessions: report.sessions.values().map(SessionCost::of).collect(),
            codex_application: report.codex_application().map(Figure::of),
            agents: Agents {
                short: format::short(agents),
                spoken: format::spoken(agents),
            },
            machine_line: report.machine_figure().map(|figure| {
                // This bridge is the Mac app's.
                let line = machine_line("Mac", &figure);
                Line {
                    title: line.title,
                    tooltip: line.tooltip,
                }
            }),
        })
    }
}

/// `ResourceReport`, whole: what the next question hands back as `previous`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    sampled_at: f64,
    sessions: Vec<SessionCost>,
    hosts: Vec<HostShare>,
    applications: Vec<ApplicationShare>,
    totals: Totals,
    agent_watch: Option<Usage>,
    agent_watch_load: Option<f64>,
    machine: Option<Machine>,
    processor: Option<Ticks>,
    machine_load: Option<f64>,
    basis: Basis,
}

impl Report {
    fn of(report: &ResourceReport) -> Option<Self> {
        Some(Self {
            sampled_at: file_seconds(report.sampled_at)?,
            sessions: report.sessions.values().map(SessionCost::of).collect(),
            hosts: report.hosts.iter().map(HostShare::of).collect(),
            applications: report
                .applications
                .iter()
                .map(ApplicationShare::of)
                .collect(),
            totals: Totals::of(&report.totals),
            agent_watch: report.agent_watch.as_ref().map(Usage::of),
            agent_watch_load: report.agent_watch_load,
            machine: report.machine.as_ref().map(Machine::of),
            processor: report.processor.as_ref().map(Ticks::of),
            machine_load: report.machine_load,
            basis: Basis::of(&report.rate_basis),
        })
    }

    fn report(self) -> Option<ResourceReport> {
        Some(ResourceReport {
            sampled_at: moment(self.sampled_at)?,
            sessions: self
                .sessions
                .into_iter()
                .map(|session| {
                    let resources = session.resources();
                    (resources.session_id.clone(), resources)
                })
                .collect(),
            hosts: self.hosts.into_iter().map(HostShare::resources).collect(),
            applications: self
                .applications
                .into_iter()
                .map(ApplicationShare::resources)
                .collect(),
            totals: self.totals.totals(),
            agent_watch: self.agent_watch.map(Usage::usage),
            agent_watch_load: self.agent_watch_load,
            machine: self.machine.map(Machine::memory),
            processor: self.processor.map(Ticks::ticks),
            machine_load: self.machine_load,
            rate_basis: self.basis.basis(),
        })
    }
}

/// `SessionResources`, its parts a list.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionCost {
    #[serde(rename = "sessionID")]
    session_id: String,
    parts: Vec<SessionShare>,
    total: Usage,
    cpu_load: Option<f64>,
    #[serde(default)]
    in_shared_server: bool,
}

impl SessionCost {
    pub(crate) fn of(resources: &SessionResources) -> Self {
        Self {
            session_id: resources.session_id.clone(),
            parts: resources
                .parts
                .iter()
                .map(|(part, usage)| SessionShare {
                    part: Part::of(part),
                    usage: Usage::of(usage),
                })
                .collect(),
            total: Usage::of(&resources.total),
            cpu_load: resources.cpu_load,
            in_shared_server: resources.in_shared_server,
        }
    }

    pub(crate) fn resources(self) -> SessionResources {
        SessionResources {
            session_id: self.session_id,
            parts: self
                .parts
                .into_iter()
                .map(|share| (share.part.part(), share.usage.usage()))
                .collect(),
            total: self.total.usage(),
            cpu_load: self.cpu_load,
            in_shared_server: self.in_shared_server,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SessionShare {
    part: Part,
    usage: Usage,
}

/// `ResourcePart`, by the case's name.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Part {
    Agent,
    Helper { name: String },
    Commands,
    FinishedCommands,
    Orphans,
}

impl Part {
    fn of(part: &ResourcePart) -> Self {
        match part {
            ResourcePart::Agent => Self::Agent,
            ResourcePart::Helper(name) => Self::Helper { name: name.clone() },
            ResourcePart::Commands => Self::Commands,
            ResourcePart::FinishedCommands => Self::FinishedCommands,
            ResourcePart::Orphans => Self::Orphans,
        }
    }

    fn part(self) -> ResourcePart {
        match self {
            Self::Agent => ResourcePart::Agent,
            Self::Helper { name } => ResourcePart::Helper(name),
            Self::Commands => ResourcePart::Commands,
            Self::FinishedCommands => ResourcePart::FinishedCommands,
            Self::Orphans => ResourcePart::Orphans,
        }
    }
}

/// `HostResources`, its parts a list.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostShare {
    host: Host,
    parts: Vec<HostPartShare>,
    total: Usage,
    cpu_load: Option<f64>,
}

impl HostShare {
    fn of(resources: &HostResources) -> Self {
        Self {
            host: Host::of(resources.host),
            parts: resources
                .parts
                .iter()
                .map(|(part, usage)| HostPartShare {
                    part: HostPiece::of(part),
                    usage: Usage::of(usage),
                })
                .collect(),
            total: Usage::of(&resources.total),
            cpu_load: resources.cpu_load,
        }
    }

    fn resources(self) -> HostResources {
        HostResources {
            host: self.host.host(),
            parts: self
                .parts
                .into_iter()
                .map(|share| (share.part.part(), share.usage.usage()))
                .collect(),
            total: self.total.usage(),
            cpu_load: self.cpu_load,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct HostPartShare {
    part: HostPiece,
    usage: Usage,
}

/// `HostPart`, by the case's name.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum HostPiece {
    Host,
    Helper {
        name: String,
        #[serde(rename = "workingDirectory")]
        working_directory: Option<String>,
    },
    UnclaimedCommands,
}

impl HostPiece {
    fn of(part: &HostPart) -> Self {
        match part {
            HostPart::Host => Self::Host,
            HostPart::Helper {
                name,
                working_directory,
            } => Self::Helper {
                name: name.clone(),
                working_directory: working_directory.clone(),
            },
            HostPart::UnclaimedCommands => Self::UnclaimedCommands,
        }
    }

    fn part(self) -> HostPart {
        match self {
            Self::Host => HostPart::Host,
            Self::Helper {
                name,
                working_directory,
            } => HostPart::Helper {
                name,
                working_directory,
            },
            Self::UnclaimedCommands => HostPart::UnclaimedCommands,
        }
    }
}

/// `ApplicationResources`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplicationShare {
    name: String,
    total: Usage,
    cpu_load: Option<f64>,
}

impl ApplicationShare {
    fn of(resources: &ApplicationResources) -> Self {
        Self {
            name: resources.name.clone(),
            total: Usage::of(&resources.total),
            cpu_load: resources.cpu_load,
        }
    }

    fn resources(self) -> ApplicationResources {
        ApplicationResources {
            name: self.name,
            total: self.total.usage(),
            cpu_load: self.cpu_load,
        }
    }
}

/// `ResourceTotals`.
#[derive(Serialize, Deserialize)]
struct Totals {
    agents: Usage,
    helpers: Usage,
    commands: Usage,
    orphans: Usage,
    applications: Usage,
    unattributed: Usage,
}

impl Totals {
    fn of(totals: &ResourceTotals) -> Self {
        Self {
            agents: Usage::of(&totals.agents),
            helpers: Usage::of(&totals.helpers),
            commands: Usage::of(&totals.commands),
            orphans: Usage::of(&totals.orphans),
            applications: Usage::of(&totals.applications),
            unattributed: Usage::of(&totals.unattributed),
        }
    }

    fn totals(self) -> ResourceTotals {
        ResourceTotals {
            agents: self.agents.usage(),
            helpers: self.helpers.usage(),
            commands: self.commands.usage(),
            orphans: self.orphans.usage(),
            applications: self.applications.usage(),
            unattributed: self.unattributed.usage(),
        }
    }
}

// MARK: - What the next report counts from

/// `RateBasis`. Only this module reads it back.
#[derive(Serialize, Deserialize)]
struct Basis {
    cpu_time: BTreeMap<String, f64>,
    boundaries: Vec<(i32, String, Option<u64>, f64)>,
    members: Vec<(i32, String, String, Option<u64>, f64, f64)>,
}

impl Basis {
    fn of(basis: &RateBasis) -> Self {
        Self {
            cpu_time: basis.cpu_time.clone(),
            boundaries: basis
                .boundaries
                .iter()
                .map(|(id, boundary)| {
                    (
                        *id,
                        boundary.enclosing_bucket.clone(),
                        boundary.started_at,
                        boundary.cpu_time,
                    )
                })
                .collect(),
            members: basis
                .members
                .iter()
                .map(|(id, member)| {
                    (
                        *id,
                        member.bucket.clone(),
                        member.name.clone(),
                        member.started_at,
                        member.cpu_time,
                        member.finished_children_cpu_time,
                    )
                })
                .collect(),
        }
    }

    fn basis(self) -> RateBasis {
        RateBasis {
            cpu_time: self.cpu_time,
            boundaries: self
                .boundaries
                .into_iter()
                .map(|(id, enclosing_bucket, started_at, cpu_time)| {
                    (
                        id,
                        Boundary {
                            enclosing_bucket,
                            started_at,
                            cpu_time,
                        },
                    )
                })
                .collect(),
            members: self
                .members
                .into_iter()
                .map(
                    |(id, bucket, name, started_at, cpu_time, finished_children_cpu_time)| {
                        (
                            id,
                            Member {
                                bucket,
                                name,
                                started_at,
                                cpu_time,
                                finished_children_cpu_time,
                            },
                        )
                    },
                )
                .collect(),
        }
    }
}
