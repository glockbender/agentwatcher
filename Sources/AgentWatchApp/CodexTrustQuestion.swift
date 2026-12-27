import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import Darwin
import Foundation

/// Asks Codex about Agent Watch's hooks in one of its folders, and has it trust them (ADR-0067):
/// the process half of `CodexTrustCore`, which says what is asked and which hooks are ours.
///
/// Each question starts Codex's `app-server` and ends it again: no prompt, and no request to a
/// model. A server left running would hold its databases open.
struct CodexTrustQuestion: Sendable {
    typealias Hook = CodexTrustCore.Hook
    typealias Problem = CodexTrustCore.Problem

    /// How long one whole exchange may take. The slow cases are the first start in a folder, where
    /// Codex makes its databases, and the first one after an update, which macOS holds while it looks
    /// the new program over: 3.5 seconds on a fast Mac and 40 in a virtual machine. Measured on Codex
    /// 0.180.0-alpha.5.1.
    static let defaultTimeout: TimeInterval = 60
    /// How long a server is given to end by itself once its input is closed.
    static let defaultGrace: TimeInterval = 2

    /// Finds the Codex to start. Asked off the main thread, because it checks a signature.
    var program: @Sendable () -> String?
    /// The account's home folder.
    let home: URL
    /// The folder of Codex's the hooks are in.
    let folder: URL
    /// Whether that is the account's own `~/.codex`. Codex is then started without `CODEX_HOME`,
    /// as a person starts it: it resolves the links of a folder it is given by name and not those
    /// of its default one, so the trust would be kept under a path it never looks for.
    let isDefaultFolder: Bool
    let senderPath: String
    /// The script Git protection's hook runs.
    let gitScript: String
    var timeout = Self.defaultTimeout
    var grace = Self.defaultGrace

    /// Agent Watch's hooks as Codex lists them. Writes nothing.
    ///
    /// Blocks for as long as Codex takes, so a caller on the main thread hands it off.
    func look() -> Result<[Hook], Problem> {
        exchange { server throws(Problem) in try list(server) }
    }

    /// Has Codex trust those of `shown` it does not trust yet, and asks again whether it does.
    /// When the hooks are not the ones shown any more, nothing is trusted. Blocks, as `look` does.
    func trust(_ shown: [Hook]) -> Result<Void, Problem> {
        exchange { server throws(Problem) in
            var listed = try list(server)
            let waiting = try answered(CodexTrustCore.stillShown(now: listed, shown: shown))
            if !waiting.isEmpty {
                _ = try server.request(.trust(waiting))
                listed = try list(server)
            }
            guard let problem = CodexTrustCore.problemLeft(in: listed) else { throw Self.noAnswer }
            if let problem { throw problem }
        }
    }

    func questionText(_ hooks: [Hook]) -> String? {
        CodexTrustCore.questionText(
            hooks, senderPath: senderPath, executor: gitScript, file: AgentInstallCore.codexHooks(in: folder).path)
    }

    private static var noAnswer: Problem { CodexTrustCore.problem(.noAnswer) }

    private func exchange<Value>(_ body: (Server) throws(Problem) -> Value) -> Result<Value, Problem> {
        do throws(Problem) {
            let server = try Server(self)
            defer { server.end() }
            return .success(try body(server))
        } catch {
            return .failure(error)
        }
    }

    private func list(_ server: Server) throws(Problem) -> [Hook] {
        let listing = try server.request(.list(folder: folder.path))
        let own = AgentFolders.canonicalPath(of: AgentInstallCore.codexHooks(in: folder))
        let files = (CodexTrustCore.listedFiles(in: listing) ?? []).filter {
            AgentFolders.canonicalPath(of: URL(fileURLWithPath: $0)) == own
        }
        return try answered(
            CodexTrustCore.ourHooks(in: listing, senderPath: senderPath, gitScript: gitScript, files: files))
    }

    private func answered(_ result: Result<[Hook], Problem>?) throws(Problem) -> [Hook] {
        guard let result else { throw Self.noAnswer }
        return try result.get()
    }

    /// One running `codex app-server`.
    private final class Server {
        private let process = Process()
        private let input = Pipe()
        private let output = Pipe()
        private let lines = Lines()
        private let exited = DispatchSemaphore(value: 0)
        private let deadline: DispatchTime
        private let grace: TimeInterval
        private var nextID: UInt32 = 1

        init(_ question: CodexTrustQuestion) throws(Problem) {
            guard let program = question.program() else { throw CodexTrustCore.problem(.noProgram) }
            deadline = .now() + question.timeout
            grace = question.grace
            process.executableURL = URL(fileURLWithPath: program)
            process.arguments = CodexTrustCore.words.arguments
            process.currentDirectoryURL = question.folder
            var environment = ClaudeUsageProbe.environment(home: question.home, executable: program)
            if !question.isDefaultFolder {
                environment["CODEX_HOME"] = question.folder.path
            }
            process.environment = environment
            process.standardInput = input
            process.standardOutput = output
            process.standardError = FileHandle.nullDevice
            output.fileHandleForReading.readabilityHandler = { [lines] handle in
                let data = handle.availableData
                lines.append(data)
                if data.isEmpty { handle.readabilityHandler = nil }
            }
            process.terminationHandler = { [exited] _ in exited.signal() }
            do {
                try process.run()
            } catch {
                output.fileHandleForReading.readabilityHandler = nil
                // The core ends the sentence itself.
                let said = error.localizedDescription.trimmingCharacters(in: CharacterSet(charactersIn: ". "))
                throw CodexTrustCore.problem(.didNotStart(said))
            }
            // A Codex that ended before reading would otherwise end the app with SIGPIPE.
            _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
            do throws(Problem) {
                _ = try request(.initialize)
                try say(.initialized, id: 0)
            } catch {
                end()
                throw error
            }
        }

        /// The line that answers.
        func request(_ ask: CodexTrustCore.Ask) throws(Problem) -> String {
            let id = nextID
            nextID += 1
            try say(ask, id: id)
            // The deadline also counts while notices keep coming: only the answer matters.
            while let line = lines.next(until: deadline) {
                if try CodexTrustCore.answers(line, id: id) == true { return line }
            }
            throw noAnswer
        }

        private func say(_ ask: CodexTrustCore.Ask, id: UInt32) throws(Problem) {
            guard let line = CodexTrustCore.request(ask, id: id) else { throw noAnswer }
            do {
                try input.fileHandleForWriting.write(contentsOf: Data(line.utf8))
            } catch {
                throw noAnswer
            }
        }

        /// Closing the input ends the server; one that stays is stopped.
        func end() {
            try? input.fileHandleForWriting.close()
            if exited.wait(timeout: .now() + grace) == .timedOut {
                process.terminate()
                if exited.wait(timeout: .now() + grace) == .timedOut {
                    kill(process.processIdentifier, SIGKILL)
                }
            }
            output.fileHandleForReading.readabilityHandler = nil
        }
    }

    /// What the server wrote, a line at a time, for a caller that waits with a deadline.
    private final class Lines: @unchecked Sendable {
        private let lock = NSLock()
        private let changed = DispatchSemaphore(value: 0)
        private var buffer = Data()
        private var ready: [String] = []
        private var hasEnded = false

        /// Nothing more comes after an empty `data`.
        func append(_ data: Data) {
            lock.withLock {
                hasEnded = hasEnded || data.isEmpty
                buffer.append(data)
                while let newline = buffer.firstIndex(of: UInt8(ascii: "\n")) {
                    ready.append(String(decoding: buffer[buffer.startIndex..<newline], as: UTF8.self))
                    buffer.removeSubrange(buffer.startIndex...newline)
                }
            }
            changed.signal()
        }

        /// The next line, or `nil` once the time ran out or the server ended.
        func next(until deadline: DispatchTime) -> String? {
            while DispatchTime.now() < deadline {
                let (line, isOver) = lock.withLock {
                    ready.isEmpty ? (nil, hasEnded) : (ready.removeFirst(), false)
                }
                if let line { return line }
                if isOver || changed.wait(timeout: deadline) == .timedOut { return nil }
            }
            return nil
        }
    }
}
