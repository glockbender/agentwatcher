import Foundation

/// Processor time of the whole machine, in the kernel's ticks, counted since it started.
public struct ProcessorTicks: Encodable, Equatable, Sendable {
    public let busy: UInt64
    public let total: UInt64
    public let cores: Int

    public init(busy: UInt64, total: UInt64, cores: Int) {
        self.busy = busy
        self.total = total
        self.cores = cores
    }
}

/// How hard macOS is pressed for memory, as `kern.memorystatus_vm_pressure_level` says, under the
/// names the core reads.
public enum MemoryPressure: String, Encodable, Sendable {
    case normal
    case warning
    case critical
}

/// The machine's memory, beside which the agents' share is read.
public struct MachineMemory: Encodable, Equatable, Sendable {
    public let physical: UInt64
    /// Memory in use: the processes' own memory, wired memory and the compressor's. File cache
    /// and memory that can be dropped at once are left out.
    public let used: UInt64?
    public let swapUsed: UInt64
    public let swapTotal: UInt64
    public let pressure: MemoryPressure?

    public init(
        physical: UInt64, used: UInt64? = nil, swapUsed: UInt64, swapTotal: UInt64, pressure: MemoryPressure?
    ) {
        self.physical = physical
        self.used = used
        self.swapUsed = swapUsed
        self.swapTotal = swapTotal
        self.pressure = pressure
    }
}

/// Memory and processor load of a group of processes, as a figure is shown: a session's in its
/// row, Codex's whole application in a card. The core counts it and writes it out.
public struct ResourceFigure: Codable, Equatable, Sendable {
    /// Bytes of footprint — the number Activity Monitor shows (ADR-0024).
    public let footprint: UInt64
    /// Cores busy, 1 being one core fully used, or `nil` until a report has a previous one to
    /// count from.
    public let cpuLoad: Double?

    public init(footprint: UInt64, cpuLoad: Double?) {
        self.footprint = footprint
        self.cpuLoad = cpuLoad
    }
}

/// Memory and processor time of a group of processes.
public struct ResourceUsage: Codable, Equatable, Sendable {
    public let footprint: UInt64
    public let resident: UInt64
    /// Seconds used so far, by the processes and by the children they waited for.
    public let cpuTime: TimeInterval
    public let processCount: Int

    public init(footprint: UInt64 = 0, resident: UInt64 = 0, cpuTime: TimeInterval = 0, processCount: Int = 0) {
        self.footprint = footprint
        self.resident = resident
        self.cpuTime = cpuTime
        self.processCount = processCount
    }
}

/// What a part of a session is, from the agent's side of the tree, under the name the core gives
/// it (`resources::ResourcePart`). The app shows none by itself: it hands a session's parts back
/// to the core, which writes the card.
public struct ResourcePart: Codable, Hashable, Sendable {
    public let kind: String
    /// The program's, for a helper.
    public let name: String?

    public init(kind: String, name: String?) {
        self.kind = kind
        self.name = name
    }

    /// The agent's own process. Claude's subagents run inside it.
    public static let agent = ResourcePart(kind: "agent", name: nil)
    /// Tool commands still running: the shells the agent started and everything under them.
    public static let commands = ResourcePart(kind: "commands", name: nil)
    /// Processor time of the children the agent waited for after they ended.
    public static let finishedCommands = ResourcePart(kind: "finishedCommands", name: nil)
    /// Processes whose parent is gone and whose environment still names the session.
    public static let orphans = ResourcePart(kind: "orphans", name: nil)
    /// A long-lived child that is not a shell, with everything under it — an MCP server.
    public static func helper(_ name: String) -> ResourcePart {
        ResourcePart(kind: "helper", name: name)
    }
}

/// One session's processes, split by part, as the core counted them.
public struct SessionResources: Codable, Equatable, Sendable {
    public struct Share: Codable, Equatable, Sendable {
        public let part: ResourcePart
        public let usage: ResourceUsage

        public init(part: ResourcePart, usage: ResourceUsage) {
            self.part = part
            self.usage = usage
        }
    }

    public let sessionID: String
    public let parts: [Share]
    public let total: ResourceUsage
    /// Cores used over the interval since the previous report — 1 is one core fully busy —
    /// or `nil` on the first report that saw the session.
    public let cpuLoad: Double?
    /// Whether the agent runs in the server terminals share (`SessionSnapshot.sharedHostProcessID`):
    /// only its commands are counted here, and they are no part of what ChatGPT.app costs.
    public let inSharedServer: Bool

    public init(
        sessionID: String,
        parts: [Share] = [],
        total: ResourceUsage = ResourceUsage(),
        cpuLoad: Double? = nil,
        inSharedServer: Bool = false
    ) {
        self.sessionID = sessionID
        self.parts = parts
        self.total = total
        self.cpuLoad = cpuLoad
        self.inSharedServer = inSharedServer
    }

    /// The session's total, as its row shows it.
    public var figure: ResourceFigure {
        ResourceFigure(footprint: total.footprint, cpuLoad: cpuLoad)
    }
}

/// What the agents cost the machine at one moment, as far as the app shows it.
public struct ResourceReport: Equatable, Sendable {
    /// The agents' figure beside the menu's summary, «3.4 GB · 140% CPU», and what a screen
    /// reader says for it.
    public struct AgentsText: Codable, Equatable, Sendable {
        public let short: String
        public let spoken: String

        public init(short: String, spoken: String) {
            self.short = short
            self.spoken = spoken
        }
    }

    /// The menu's machine line: memory in use and the load of one core, and memory with swap and
    /// pressure in its tooltip.
    public struct MachineLine: Codable, Equatable, Sendable {
        public let title: String
        public let tooltip: String
    }

    public let sampledAt: Date
    /// Keyed by `SessionSnapshot.id`.
    public let sessions: [String: SessionResources]
    /// Codex's desktop application whole, with all its chats: a chat has no process of its own,
    /// so this is the one honest figure of what it costs. `nil` when none of it runs.
    public let codexApplication: ResourceFigure?
    /// `nil` only for a report that holds nothing.
    public let agents: AgentsText?
    /// `nil` until the machine's memory in use could be read.
    public let machineLine: MachineLine?
    /// The core's own record of this report, handed back with the next sample so that report
    /// can turn processor time into load. Not shown, and read by nothing but the core.
    package let basis: String?

    package init(
        sampledAt: Date, sessions: [SessionResources], codexApplication: ResourceFigure?, agents: AgentsText?,
        machineLine: MachineLine?, basis: String?
    ) {
        self.sampledAt = sampledAt
        self.sessions = Dictionary(
            sessions.map { ($0.sessionID, $0) }, uniquingKeysWith: { first, _ in first })
        self.codexApplication = codexApplication
        self.agents = agents
        self.machineLine = machineLine
        self.basis = basis
    }

    /// A report of nothing, with no load to count from.
    package init(sampledAt: Date) {
        self.init(
            sampledAt: sampledAt, sessions: [], codexApplication: nil, agents: nil, machineLine: nil, basis: nil)
    }
}
