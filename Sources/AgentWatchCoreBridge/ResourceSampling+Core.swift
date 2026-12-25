import AgentWatchCore
import Foundation

/// What the agents' processes cost each session, asked of the Rust core
/// (`native/core/src/resource_sampler_bridge.rs`). The core says which processes a pass reads,
/// what it wants to know of each and whose they are; the caller makes the calls to the kernel.
///
/// A value, so a pass can run off the main thread with this handed over and back. What does not
/// change while a process lives the core reads once and remembers in `kept`, text nothing here
/// reads.
public struct ResourceSampling: Sendable {
    /// What is cheap to know of every process. Written as a list, for there are hundreds.
    public struct Process: Encodable, Equatable, Sendable {
        public let processID: Int32
        public let parentProcessID: Int32
        public let userID: UInt32
        /// Microseconds since 1970.
        public let startedAt: UInt64
        /// The kernel's short name, at most 16 bytes.
        public let name: String

        public init(processID: Int32, parentProcessID: Int32, userID: UInt32, startedAt: UInt64, name: String) {
            self.processID = processID
            self.parentProcessID = parentProcessID
            self.userID = userID
            self.startedAt = startedAt
            self.name = name
        }

        public func encode(to encoder: any Encoder) throws {
            var list = encoder.unkeyedContainer()
            try list.encode(processID)
            try list.encode(parentProcessID)
            try list.encode(userID)
            try list.encode(startedAt)
            try list.encode(name)
        }
    }

    /// What a process has used so far.
    public struct Usage: Encodable, Equatable, Sendable {
        /// Bytes, as Activity Monitor's «Memory» column counts them: the process's own memory,
        /// compressed and swapped pages included.
        public let footprint: UInt64
        /// Bytes of that memory in RAM right now.
        public let resident: UInt64
        /// Seconds of processor time the process itself has used.
        public let cpuTime: TimeInterval
        /// Seconds used by the children the process waited for after they ended. The kernel adds
        /// a child's own time and its own counter here when the parent reaps it.
        public let finishedChildrenCPUTime: TimeInterval

        public init(footprint: UInt64, resident: UInt64, cpuTime: TimeInterval, finishedChildrenCPUTime: TimeInterval) {
            self.footprint = footprint
            self.resident = resident
            self.cpuTime = cpuTime
            self.finishedChildrenCPUTime = finishedChildrenCPUTime
        }
    }

    /// The machine at the start of a pass.
    public struct Machine: Sendable {
        public let processes: [Process]
        /// The app itself, and the account it runs as.
        public let ownProcessID: Int32
        public let userID: UInt32
        /// Where installed applications live, each ending in a slash.
        public let applicationFolders: [String]
        public let memory: MachineMemory?
        public let processor: ProcessorTicks?

        public init(
            processes: [Process], ownProcessID: Int32, userID: UInt32, applicationFolders: [String],
            memory: MachineMemory?, processor: ProcessorTicks?
        ) {
            self.processes = processes
            self.ownProcessID = ownProcessID
            self.userID = userID
            self.applicationFolders = applicationFolders
            self.memory = memory
            self.processor = processor
        }
    }

    /// What a pass asks about one process, `nil` when the kernel will not say.
    public struct Kernel {
        public let path: (Int32) -> String?
        public let arguments: (Int32) -> [String]?
        /// The variables named, of a process's environment. The core turns a session's identifier
        /// into its label and keeps only that (ADR-0001).
        public let environment: (Int32, Set<String>) -> [String: String]
        public let folder: (Int32) -> String?
        public let usage: (Int32) -> Usage?

        public init(
            path: @escaping (Int32) -> String?, arguments: @escaping (Int32) -> [String]?,
            environment: @escaping (Int32, Set<String>) -> [String: String], folder: @escaping (Int32) -> String?,
            usage: @escaping (Int32) -> Usage?
        ) {
            self.path = path
            self.arguments = arguments
            self.environment = environment
            self.folder = folder
            self.usage = usage
        }
    }

    /// What the pass before this one answered under `kept`.
    private var kept: String?

    public init() {}

    /// One pass: what each of `sessions` costs, with every load counted from `previous`. `nil`
    /// when the core gave no report; the debug build stops on that.
    ///
    /// - Parameter rootProcessIDs: the agent processes of the rows that are still open.
    public mutating func sample(
        _ machine: Machine, kernel: Kernel, rootProcessIDs: Set<Int32>, sessions: [SessionSnapshot],
        previous: ResourceReport?, at moment: Date
    ) -> ResourceReport? {
        // Written once for every ask of the pass. Bytes that are no machine are refused by the core.
        let start =
            (try? JSONEncoder().encode(
                Start(
                    sampledAt: moment, rootProcessIDs: rootProcessIDs, sessions: sessions,
                    ownProcessID: machine.ownProcessID, userID: machine.userID,
                    applicationFolders: machine.applicationFolders, processes: machine.processes,
                    memory: machine.memory, processor: machine.processor, kept: kept, previous: previous?.basis)))
            ?? Data()
        var answers = Answers()
        for _ in 0..<Self.mostAsks {
            guard let answer = RustCore.ask(Question(answers: answers), about: start, answering: Answer.self) else {
                return nil
            }
            guard let need = answer.need else {
                kept = answer.kept
                return answer.report?.report(basis: answer.previous)
            }
            answers.add(need, from: kernel)
        }
        assertionFailure("The core never had enough to count what the agents cost")
        return nil
    }

    /// A process found among another's children can want everything asked anew, so a pass over a
    /// machine nobody has read takes a few asks; one over processes already known takes two.
    private static let mostAsks = 12

    // MARK: - Forms, under the labels the core reads

    private struct Start: Encodable {
        let sampledAt: Date
        let rootProcessIDs: Set<Int32>
        let sessions: [SessionSnapshot]
        let ownProcessID: Int32
        let userID: UInt32
        let applicationFolders: [String]
        let processes: [Process]
        let memory: MachineMemory?
        let processor: ProcessorTicks?
        let kept: String?
        let previous: String?
    }

    private struct Question: Encodable {
        let op = "sampleResources"
        let answers: Answers
    }

    private struct Answers: Encodable {
        private var paths: [Answered<String>] = []
        private var arguments: [Answered<[String]>] = []
        private var environments: [Answered<[String: String]>] = []
        private var folders: [Answered<String>] = []
        private var usages: [Answered<Usage>] = []

        mutating func add(_ need: Need, from kernel: Kernel) {
            func answered<Value>(_ processIDs: [Int32]?, _ read: (Int32) -> Value?) -> [Answered<Value>] {
                (processIDs ?? []).map { Answered(processID: $0, value: read($0)) }
            }
            paths += answered(need.paths, kernel.path)
            arguments += answered(need.arguments, kernel.arguments)
            let variables = Set(need.variables ?? [])
            environments += answered(need.environments) { kernel.environment($0, variables) }
            folders += answered(need.folders, kernel.folder)
            usages += answered(need.usages, kernel.usage)
        }
    }

    private struct Answered<Value: Encodable>: Encodable {
        let processID: Int32
        let value: Value?
    }

    private struct Need: Decodable {
        let paths: [Int32]?
        let arguments: [Int32]?
        let environments: [Int32]?
        let variables: [String]?
        let folders: [Int32]?
        let usages: [Int32]?
    }

    private struct Answer: Decodable {
        let need: Need?
        let report: ReportForm?
        let previous: String?
        let kept: String?
    }
}

/// A report as the core writes it, without the text it reads back (`resource_bridge::Shown`).
private struct ReportForm: Decodable {
    let sampledAt: Date
    let sessions: [SessionResources]
    let codexApplication: ResourceFigure?
    let agents: ResourceReport.AgentsText
    let machineLine: ResourceReport.MachineLine?

    func report(basis: String?) -> ResourceReport {
        ResourceReport(
            sampledAt: sampledAt, sessions: sessions, codexApplication: codexApplication, agents: agents,
            machineLine: machineLine, basis: basis)
    }
}

extension ResourceReport {
    /// The report of a table of processes the caller made up, for the tests: the app's own reports
    /// come from `ResourceSampling`. `nil` when the core cannot read the table.
    package static func counted(
        from table: some Encodable, sessions: [SessionSnapshot], previous: ResourceReport?
    ) -> ResourceReport? {
        let answer = RustCore.ask(
            TableQuestion(table: table, sessions: sessions, previous: previous?.basis), answering: TableAnswer.self)
        return answer.map { $0.report.report(basis: $0.previous) }
    }

    private struct TableQuestion<Table: Encodable>: Encodable {
        let op = "resourceReport"
        let table: Table
        let sessions: [SessionSnapshot]
        let previous: String?
    }

    private struct TableAnswer: Decodable {
        let report: ReportForm
        let previous: String
    }
}
