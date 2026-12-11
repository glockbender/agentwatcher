import AgentWatchCore
import Foundation

extension ResourceAttribution {
    /// What the processes in `table` cost each of `sessions`, with a load for every bucket
    /// counted from `previous`, through the Rust core (`native/core/src/resource_attribution.rs`).
    ///
    /// A call that fails answers with `previous` as it was, so the figures on screen stay those
    /// of the last sample instead of falling to zero, and the next sample counts its load over
    /// the longer interval. With no report before it, the answer is an empty one. The debug
    /// build stops on either: it means the two sides disagree about a form.
    public static func report(
        table: ProcessTable,
        sessions: [SessionSnapshot],
        previous: ResourceReport?
    ) -> ResourceReport {
        let question = ReportQuestion(table: TableForm(table), sessions: sessions, previous: previous?.basis)
        guard let answer = RustCore.ask(question, answering: ReportAnswer.self) else {
            return previous ?? ResourceReport(sampledAt: table.sampledAt)
        }
        return answer.report.report(basis: answer.previous)
    }
}

// MARK: - The question

private struct ReportQuestion: Encodable {
    let op = "resourceReport"
    let table: TableForm
    let sessions: [SessionSnapshot]
    let previous: String?
}

private struct TableForm: Encodable {
    let sampledAt: Date
    let processes: [ProcessForm]
    let hosts: [HostForm]
    let applications: [ApplicationForm]
    let agentWatch: UsageForm?
    let machine: MachineForm?
    let processor: TicksForm?

    init(_ table: ProcessTable) {
        sampledAt = table.sampledAt
        processes = table.processes.map(ProcessForm.init)
        hosts = table.hosts.map(HostForm.init)
        applications = table.applications.map { ApplicationForm(processID: $0.processID, name: $0.name) }
        agentWatch = table.agentWatch.map(UsageForm.init)
        machine = table.machine.map(MachineForm.init)
        processor = table.processor.map(TicksForm.init)
    }
}

private struct ProcessForm: Encodable {
    let processID: Int32
    let parentProcessID: Int32
    let startedAt: UInt64?
    let name: String
    let footprint: UInt64
    let resident: UInt64
    let cpuTime: TimeInterval
    let finishedChildrenCPUTime: TimeInterval
    let markers: [MarkerForm]
    let workingDirectory: String?

    init(_ process: SampledProcess) {
        processID = process.processID
        parentProcessID = process.parentProcessID
        startedAt = process.startedAt
        name = process.name
        footprint = process.footprint
        resident = process.resident
        cpuTime = process.cpuTime
        finishedChildrenCPUTime = process.finishedChildrenCPUTime
        markers = process.markers.map { MarkerForm(source: $0.source, label: $0.label) }
        workingDirectory = process.workingDirectory
    }
}

private struct MarkerForm: Encodable {
    let source: AgentSource
    let label: String
}

private struct ApplicationForm: Encodable {
    let processID: Int32
    let name: String
}

// MARK: - Forms both ways

private struct HostForm: Codable {
    let processID: Int32
    let source: AgentSource

    init(_ host: SharedAgentHost) {
        processID = host.processID
        source = host.source
    }

    var host: SharedAgentHost { SharedAgentHost(processID: processID, source: source) }
}

private struct UsageForm: Codable {
    let footprint: UInt64
    let resident: UInt64
    let cpuTime: TimeInterval
    let processCount: Int

    init(_ usage: ResourceUsage) {
        footprint = usage.footprint
        resident = usage.resident
        cpuTime = usage.cpuTime
        processCount = usage.processCount
    }

    var usage: ResourceUsage {
        ResourceUsage(footprint: footprint, resident: resident, cpuTime: cpuTime, processCount: processCount)
    }
}

private struct MachineForm: Codable {
    let physical: UInt64
    let used: UInt64?
    let swapUsed: UInt64
    let swapTotal: UInt64
    let pressure: String?

    init(_ memory: MachineMemory) {
        physical = memory.physical
        used = memory.used
        swapUsed = memory.swapUsed
        swapTotal = memory.swapTotal
        pressure = memory.pressure.map { pressure in
            switch pressure {
            case .normal: "normal"
            case .warning: "warning"
            case .critical: "critical"
            }
        }
    }

    var memory: MachineMemory {
        let pressure: MemoryPressure? =
            switch self.pressure {
            case "normal": .normal
            case "warning": .warning
            case "critical": .critical
            default: nil
            }
        return MachineMemory(
            physical: physical, used: used, swapUsed: swapUsed, swapTotal: swapTotal, pressure: pressure)
    }
}

private struct TicksForm: Codable {
    let busy: UInt64
    let total: UInt64
    let cores: Int

    init(_ ticks: ProcessorTicks) {
        busy = ticks.busy
        total = ticks.total
        cores = ticks.cores
    }

    var ticks: ProcessorTicks { ProcessorTicks(busy: busy, total: total, cores: cores) }
}

// MARK: - The answer

private struct ReportAnswer: Decodable {
    let report: ReportForm
    /// The whole report as the core reads it back, for the next question.
    let previous: String
}

private struct ReportForm: Decodable {
    let sampledAt: Date
    let sessions: [SessionForm]
    let hosts: [HostShareForm]
    let applications: [ApplicationShareForm]
    let totals: TotalsForm
    let agentWatch: UsageForm?
    let agentWatchLoad: Double?
    let machine: MachineForm?
    let processor: TicksForm?
    let machineLoad: Double?

    func report(basis: String) -> ResourceReport {
        ResourceReport(
            sampledAt: sampledAt,
            sessions: Dictionary(
                sessions.map { ($0.sessionID, $0.resources) }, uniquingKeysWith: { first, _ in first }),
            hosts: hosts.map(\.resources),
            applications: applications.map {
                ApplicationResources(name: $0.name, total: $0.total.usage, cpuLoad: $0.cpuLoad)
            },
            totals: totals.totals,
            agentWatch: agentWatch?.usage,
            agentWatchLoad: agentWatchLoad,
            machine: machine?.memory,
            processor: processor?.ticks,
            machineLoad: machineLoad,
            basis: basis
        )
    }
}

private struct SessionForm: Decodable {
    let sessionID: String
    let parts: [Share<PartForm>]
    let total: UsageForm
    let cpuLoad: Double?

    var resources: SessionResources {
        SessionResources(
            sessionID: sessionID,
            parts: merged(parts.map { ($0.part.part, $0.usage.usage) }),
            total: total.usage,
            cpuLoad: cpuLoad
        )
    }
}

private struct HostShareForm: Decodable {
    let host: HostForm
    let parts: [Share<HostPartForm>]
    let total: UsageForm
    let cpuLoad: Double?

    var resources: HostResources {
        HostResources(
            host: host.host,
            parts: merged(parts.map { ($0.part.part, $0.usage.usage) }),
            total: total.usage,
            cpuLoad: cpuLoad
        )
    }
}

private struct ApplicationShareForm: Decodable {
    let name: String
    let total: UsageForm
    let cpuLoad: Double?
}

/// The parts as a dictionary. Two parts the core keeps apart by their bytes can be one key here:
/// Swift compares names by their Unicode meaning, so `café` written precomposed and with a separate
/// accent are equal. Such parts are added together, so the parts still add up to the total.
private func merged<Part: Hashable>(_ parts: [(Part, ResourceUsage)]) -> [Part: ResourceUsage] {
    Dictionary(
        parts,
        uniquingKeysWith: { first, second in
            var sum = first
            sum.add(second)
            return sum
        })
}

private struct Share<Part: Decodable>: Decodable {
    let part: Part
    let usage: UsageForm
}

private struct PartForm: Decodable {
    let kind: String
    let name: String?

    /// A kind this version does not know reads as a helper of that name: its memory still
    /// counts in the session, under a label rather than not at all. The debug build stops on it.
    var part: ResourcePart {
        switch kind {
        case "agent": return .agent
        case "commands": return .commands
        case "finishedCommands": return .finishedCommands
        case "orphans": return .orphans
        case "helper": return .helper(name ?? kind)
        default:
            assertionFailure("The core named a session part this version does not know: \(kind)")
            return .helper(name ?? kind)
        }
    }
}

private struct HostPartForm: Decodable {
    let kind: String
    let name: String?
    let workingDirectory: String?

    /// Read like `PartForm.part`: an unknown kind is a helper of that name.
    var part: HostPart {
        switch kind {
        case "host": return .host
        case "unclaimedCommands": return .unclaimedCommands
        case "helper": return .helper(name: name ?? kind, workingDirectory: workingDirectory)
        default:
            assertionFailure("The core named a host part this version does not know: \(kind)")
            return .helper(name: name ?? kind, workingDirectory: workingDirectory)
        }
    }
}

private struct TotalsForm: Decodable {
    let agents: UsageForm
    let helpers: UsageForm
    let commands: UsageForm
    let orphans: UsageForm
    let applications: UsageForm
    let unattributed: UsageForm

    var totals: ResourceTotals {
        var totals = ResourceTotals()
        totals.agents = agents.usage
        totals.helpers = helpers.usage
        totals.commands = commands.usage
        totals.orphans = orphans.usage
        totals.applications = applications.usage
        totals.unattributed = unattributed.usage
        return totals
    }
}
