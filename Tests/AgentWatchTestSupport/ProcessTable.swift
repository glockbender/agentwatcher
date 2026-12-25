import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// An invented machine's processes, as the core's sampler hands them to its report
/// (`native/core/src/resources.rs`): what a test makes a report from without a kernel.
public struct ProcessTable: Encodable, Sendable {
    let sampledAt: Date
    let processes: [SampledProcess]
    let hosts: [SharedAgentHost]
    let applications: [DesktopApplication]
    let agentWatch: ResourceUsage?
    let machine: MachineMemory?
    let processor: ProcessorTicks?

    public init(
        sampledAt: Date,
        processes: [SampledProcess],
        hosts: [SharedAgentHost] = [],
        applications: [DesktopApplication] = [],
        agentWatch: ResourceUsage? = nil,
        machine: MachineMemory? = nil,
        processor: ProcessorTicks? = nil
    ) {
        self.sampledAt = sampledAt
        self.processes = processes
        self.hosts = hosts
        self.applications = applications
        self.agentWatch = agentWatch
        self.machine = machine
        self.processor = processor
    }
}

/// The session a process's environment names, by its label (`HookCaptureRedactor`).
public struct SessionMarker: Encodable, Sendable {
    let source: AgentSource
    let label: String

    public init(source: AgentSource, label: String) {
        self.source = source
        self.label = label
    }
}

public struct SampledProcess: Encodable, Sendable {
    let processID: Int32
    let parentProcessID: Int32
    let name: String
    let footprint: UInt64
    let resident: UInt64
    let cpuTime: TimeInterval
    let finishedChildrenCPUTime: TimeInterval
    let markers: [SessionMarker]
    let workingDirectory: String?

    public init(
        processID: Int32,
        parentProcessID: Int32,
        name: String,
        footprint: UInt64 = 0,
        resident: UInt64 = 0,
        cpuTime: TimeInterval = 0,
        finishedChildrenCPUTime: TimeInterval = 0,
        markers: [SessionMarker] = [],
        workingDirectory: String? = nil
    ) {
        self.processID = processID
        self.parentProcessID = parentProcessID
        self.name = name
        self.footprint = footprint
        self.resident = resident
        self.cpuTime = cpuTime
        self.finishedChildrenCPUTime = finishedChildrenCPUTime
        self.markers = markers
        self.workingDirectory = workingDirectory
    }
}

/// A process that holds many sessions: Codex's server in ChatGPT.app, or the one terminals share.
public struct SharedAgentHost: Encodable, Sendable {
    let processID: Int32
    let source: AgentSource
    let inApplication: Bool

    public init(processID: Int32, source: AgentSource, inApplication: Bool = true) {
        self.processID = processID
        self.source = source
        self.inApplication = inApplication
    }
}

/// The process an agent's desktop application starts from.
public struct DesktopApplication: Encodable, Sendable {
    let processID: Int32
    let name: String

    public init(processID: Int32, name: String) {
        self.processID = processID
        self.name = name
    }
}

public enum ResourceAttribution {
    /// What the processes in `table` cost each of `sessions`, with a load for every part counted
    /// from `previous`. The debug build stops on a table the core cannot read.
    public static func report(
        table: ProcessTable, sessions: [SessionSnapshot], previous: ResourceReport?
    ) -> ResourceReport {
        ResourceReport.counted(from: table, sessions: sessions, previous: previous)
            ?? ResourceReport(sampledAt: table.sampledAt)
    }
}
