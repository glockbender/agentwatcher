import AgentWatchCore
import AgentWatchLookup
import AgentWatchSender
import Darwin
import Foundation

@main
enum AgentWatchSendMain {
    static func main() {
        guard let options = Options(arguments: Array(CommandLine.arguments.dropFirst())) else {
            return
        }

        let input = readInput(until: deadline(after: options.timeoutMilliseconds))

        guard
            let input,
            let payload = try? JSONDecoder().decode(JSONValue.self, from: input),
            case .object = payload
        else {
            return
        }

        if let request = makeRequest(options: options, payload: payload),
            let socketPath = options.socketPath ?? HookEventSender.defaultSocketPath()
        {
            _ = try? HookEventSender.send(
                request,
                to: socketPath,
                timeoutMilliseconds: options.timeoutMilliseconds
            )
        }
    }

    private static func deadline(after timeoutMilliseconds: Int32) -> UInt64 {
        PosixSocket.deadline(afterMilliseconds: timeoutMilliseconds)
    }

    private static func readInput(until deadline: UInt64) -> Data? {
        let flags = fcntl(STDIN_FILENO, F_GETFL)
        guard flags >= 0, fcntl(STDIN_FILENO, F_SETFL, flags | O_NONBLOCK) == 0 else {
            return nil
        }

        var input = Data()
        let chunkSize = 65_536
        var buffer = [UInt8](repeating: 0, count: chunkSize)

        while true {
            let byteCount = buffer.withUnsafeMutableBytes { buffer in
                read(STDIN_FILENO, buffer.baseAddress, chunkSize)
            }
            if byteCount > 0 {
                input.append(buffer, count: byteCount)
                if input.count > HookCaptureRedactor.maximumInputByteCount {
                    return nil
                }
                continue
            }
            if byteCount == 0 {
                return input
            }
            if errno == EINTR {
                continue
            }
            guard errno == EAGAIN || errno == EWOULDBLOCK else {
                return nil
            }
            guard waitForInput(STDIN_FILENO, deadline: deadline) else {
                return nil
            }
        }
    }

    private static func makeRequest(options: Options, payload: JSONValue) -> RedactedHookIngressRequest? {
        let description: SessionDescription?
        var isHeadlessCodexRun = false
        if options.source == .codex {
            let codexSession = SessionDescriptionResolver.resolveCodexSession(payload: payload)
            // ChatGPT.app also runs the configured hooks for the internal session that names a
            // new thread. Withholding it here keeps that turn out of session state at all.
            guard codexSession.isAdmitted else {
                return nil
            }
            description = codexSession.description
            isHeadlessCodexRun = codexSession.isHeadlessRun
        } else {
            description = SessionDescriptionResolver.resolve(source: options.source, payload: payload)
        }
        // Codex says it is `codex exec` in its transcript, which is surer than its arguments:
        // they take options with values before the word. Such a run is its process's only
        // thread, so its process is named wherever the program is installed — even the copy
        // inside ChatGPT.app, whose other hooks name none.
        return RedactedHookIngressRequest.make(
            source: options.source,
            declaredEvent: options.event,
            payload: payload,
            agentProcessID: isHeadlessCodexRun
                ? AgentProcessLocator.currentHeadlessRunProcessID(for: .codex)
                : AgentProcessLocator.currentAgentProcessID(for: options.source),
            clientKind: isHeadlessCodexRun ? .headless : AgentProcessLocator.currentClientKind(for: options.source),
            description: description,
            // On every hook, not only the start: the app may not have been running when the
            // copy started, and the first event it hears has to be the one that says so.
            forkedFromSessionID: sessionID(in: payload).flatMap {
                AgentProcessLocator.currentForkedFromSessionID(for: options.source, forSessionID: $0)
            },
            // Which of this agent's folders ran the hook, so the app can tell a folder whose
            // hooks run from one whose hooks were never approved. The path is read here and
            // stays here; only its label leaves this process.
            agentFolderLabel: AgentFolders.label(
                of: AgentFolders.reportingFolder(
                    source: options.source,
                    transcriptPath: string("transcript_path", in: payload),
                    environment: ProcessInfo.processInfo.environment,
                    home: AgentWatchPaths.homeDirectory()
                )
            )
        )
    }

    /// The session the hook is about, raw, before anything is redacted. Read here only to be
    /// compared with the process's own arguments; it leaves this process redacted like every
    /// other identifier.
    private static func sessionID(in payload: JSONValue) -> String? {
        string("session_id", in: payload)
    }

    private static func string(_ key: String, in payload: JSONValue) -> String? {
        guard case let .object(fields) = payload, case let .string(value)? = fields[key] else {
            return nil
        }
        return value
    }

    /// A closed input counts as ready: the last `read` then returns zero and ends the loop.
    private static func waitForInput(_ descriptor: Int32, deadline: UInt64) -> Bool {
        guard let revents = PosixSocket.waitForEvents(Int16(POLLIN), on: descriptor, until: deadline) else {
            return false
        }
        return revents & Int16(POLLIN | POLLHUP) != 0
    }
}

private struct Options {
    let source: AgentSource
    let event: String
    let socketPath: String?
    let timeoutMilliseconds: Int32

    init?(arguments: [String]) {
        guard
            let values = CommandLineOptions.parse(arguments),
            let sourceValue = values["--source"],
            let source = AgentSource(rawValue: sourceValue),
            let event = values["--event"],
            HookEventName.allNames.contains(event)
        else {
            return nil
        }

        self.source = source
        self.event = event
        socketPath = values["--socket"]
        if let timeoutValue = values["--timeout-ms"] {
            guard let timeout = Int32(timeoutValue), timeout > 0 else {
                return nil
            }
            timeoutMilliseconds = timeout
        } else {
            timeoutMilliseconds = HookEventSender.defaultTimeoutMilliseconds
        }
    }
}
