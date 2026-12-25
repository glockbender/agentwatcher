import AgentWatchCore
import Foundation

/// Which processes of this machine are the agents', asked of the core
/// (`process_search_bridge`). The caller lists the processes and reads Claude Code's records once;
/// what the rules want to know of a few processes only, they ask for as they go.
public struct ProcessSearch {
    /// What is cheap to know of every process.
    public struct Process: Encodable, Equatable, Sendable {
        public let processID: Int32
        public let parentProcessID: Int32
        /// The name the kernel keeps, for a process it names no path for: past an update that
        /// deleted the version it runs, that process is the agent itself.
        public let name: String
        public let path: String?
        public let startedAt: Date

        public init(processID: Int32, parentProcessID: Int32, name: String, path: String?, startedAt: Date) {
            self.processID = processID
            self.parentProcessID = parentProcessID
            self.name = name
            self.path = path
            self.startedAt = startedAt
        }
    }

    /// A file of Claude Code's records, by the process its name gives. Whether that process wrote
    /// it is the core's to say.
    public struct Record: Encodable, Equatable, Sendable {
        public let processID: Int32
        public let text: String

        public init(processID: Int32, text: String) {
            self.processID = processID
            self.text = text
        }
    }

    /// What the rules ask about one process, `nil` when the kernel will not say.
    public struct Kernel {
        public let arguments: (Int32) -> [String]?
        /// The folder a process works in. Only its name comes back (ADR-0001).
        public let folder: (Int32) -> String?

        public init(arguments: @escaping (Int32) -> [String]?, folder: @escaping (Int32) -> String?) {
            self.arguments = arguments
            self.folder = folder
        }
    }

    private let machine: Data
    private let kernel: Kernel

    public init(processes: [Process], records: [Record], kernel: Kernel) {
        // Written once for every pass of the search. Bytes that are no table are refused by the
        // core, and the search then finds nothing.
        machine = (try? JSONEncoder().encode(Machine(processes: processes, records: records))) ?? Data()
        self.kernel = kernel
    }

    /// Every live session that can be found from its process, in the order of their numbers.
    /// Only Claude's count: one process of Codex holds many threads
    /// (`docs/agent-processes.md`, «Почему живой агент находится только у Claude»). `nil` when the
    /// core gave no answer, which says nothing about what runs: an empty list says nothing does.
    public func liveSessions(ownProcessID: Int32) -> [DiscoveredAgentProcess]? {
        search(Search(search: "liveSessions", ownProcessID: ownProcessID))?.sessions
    }

    /// Whether some Claude was started with exactly these words after the program —
    /// `["attach", "3345bfdf"]` for a viewer of that job. `nil` when the core gave no answer.
    public func isClaudeRunning(withWords words: [String]) -> Bool? {
        search(Search(search: "claudeRunning", words: words))?.isRunning
    }

    /// Asks until the rules lack nothing. What a pass learns may lead it to a process it did not
    /// ask about before, so the passes are not counted: each has to want a fact not yet given. One
    /// that wants nothing new means the two sides disagree, and there is no answer.
    private func search(_ search: Search) -> Answer? {
        var answers = Answers()
        while true {
            let question = Question(search: search, answers: answers)
            guard let answer = RustCore.ask(question, about: machine, answering: Answer.self) else {
                return nil
            }
            guard let need = answer.need else {
                return answer
            }
            let arguments = (need.arguments ?? []).filter { answers.arguments[$0] == nil }
            let folders = (need.folders ?? []).filter { answers.folders[$0] == nil }
            guard !arguments.isEmpty || !folders.isEmpty else {
                assertionFailure("The core asks again for what it was told about the processes")
                return nil
            }
            for processID in arguments {
                answers.arguments[processID] = Answered(processID: processID, value: kernel.arguments(processID))
            }
            for processID in folders {
                answers.folders[processID] = Answered(processID: processID, value: kernel.folder(processID))
            }
        }
    }

    // MARK: - Forms, under the labels the core reads

    private struct Machine: Encodable {
        let processes: [Process]
        let records: [Record]
    }

    private struct Question: Encodable {
        let op = "searchProcesses"
        let search: Search
        let answers: Answers
    }

    private struct Search: Encodable {
        let search: String
        var ownProcessID: Int32?
        var words: [String]?
    }

    private struct Answers: Encodable {
        var arguments: [Int32: Answered<[String]>] = [:]
        var folders: [Int32: Answered<String>] = [:]

        private enum Key: CodingKey {
            case arguments, folders
        }

        func encode(to encoder: any Encoder) throws {
            var form = encoder.container(keyedBy: Key.self)
            try form.encode(Array(arguments.values), forKey: .arguments)
            try form.encode(Array(folders.values), forKey: .folders)
        }
    }

    private struct Answered<Value: Encodable>: Encodable {
        let processID: Int32
        let value: Value?
    }

    private struct Answer: Decodable {
        struct Need: Decodable {
            let arguments: [Int32]?
            let folders: [Int32]?
        }
        let need: Need?
        let sessions: [DiscoveredAgentProcess]?
        let isRunning: Bool?
    }
}
