import AgentWatchCore
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// Recordings of real sessions (`Fixtures/Recorded`), played through everything the app has
/// between an agent and a row: the real sender, a real socket, the listener, the supervisor, the
/// transcript growing in a file and Claude Code's record of its process. The clock is moved, so
/// a session of a minute plays in seconds.
///
/// The Rust twin, `native/windows-app/tests/recorded_sessions.rs`, plays the same files through
/// the core alone. What only this one can catch is the order in which the Mac's own code asks
/// the core: a hook, a read that comes back and a record at the same moment.
@MainActor
final class RecordedSessionTests: XCTestCase {
    private struct Moment: Decodable {
        let at: Int
        let says: String
    }

    func testARecordedSessionSaysWhatAPersonSaw() async throws {
        let expected = try JSONDecoder().decode(
            [String: [Moment]].self, from: Data(contentsOf: FixtureFile.url("Recorded/expected.json"))
        )
        XCTAssertGreaterThanOrEqual(expected.count, 31)

        for (name, moments) in expected.sorted(by: { $0.key < $1.key }) {
            let play = try RecordedPlay(name: name)
            defer { play.end() }
            for moment in moments.sorted(by: { $0.at < $1.at }) {
                try await play.move(to: moment.at)
                XCTAssertEqual(play.shown, moment.says, "\(name) at \(moment.at)\(play.story)")
            }
        }
    }
}

/// One recording on its way through the app.
@MainActor
private final class RecordedPlay {
    private enum Failure: Error { case neverArrived(JSONValue) }

    private let start: Int
    private var entries: ArraySlice<(at: Int, entry: JSONValue)>
    private let source: AgentSource
    private let headless: Bool
    private let folder: URL
    private let transcript: URL
    private let socket: String
    private var clock: Int
    private var nextRecordRead: Int?
    private var nextMaintenance: Int
    private var arrived = 0
    private var supervisor: SessionSupervisor!
    private var ingress: HookIngressController!
    private(set) var story = ""

    init(name: String) throws {
        let lines = try String(contentsOf: FixtureFile.url("Recorded/\(name).jsonl"), encoding: .utf8)
            .split(separator: "\n").map { try JSONDecoder().decode(JSONValue.self, from: Data($0.utf8)) }
        source = try XCTUnwrap(lines[0]["agent"]?.stringValue.flatMap(AgentSource.init))
        headless = lines[0]["headless"]?.boolValue == true
        entries = lines.dropFirst().map { (at: Int($0["at"]?.numberValue ?? 0), entry: $0) }[...]
        let first = try XCTUnwrap(entries.first?.at)
        start = first
        clock = first
        nextMaintenance = first + Int(SessionSupervisor.maintenanceInterval * 1_000)
        let session = try XCTUnwrap(entries.lazy.compactMap { $0.entry["hook"]?["session_id"]?.stringValue }.first)

        folder = FileManager.default.temporaryDirectory.appendingPathComponent(
            "AgentWatchRecorded-\(UUID().uuidString)")
        // Shorter than the folder: a socket's path has a limit of 104 bytes.
        socket = "/private/tmp/aw-\(UUID().uuidString.prefix(8)).sock"
        let claude = folder.appendingPathComponent(".claude")
        transcript =
            source == .claude
            ? claude.appendingPathComponent("projects/work/\(session).jsonl")
            : folder.appendingPathComponent(
                ".codex/sessions/2026/12/22/rollout-2026-12-22T22-14-58-\(session).jsonl")
        for made in [transcript.deletingLastPathComponent(), claude.appendingPathComponent("sessions")] {
            try FileManager.default.createDirectory(at: made, withIntermediateDirectories: true)
        }

        // Codex writes the opening record of a thread before it runs the first hook, and the sender
        // reads there that a person started the thread. The recorder saw the file only afterwards.
        if source == .codex,
            let opening = entries.firstIndex(where: {
                $0.entry["thread"] == nil && $0.entry["line"]?["type"]?.stringValue == "session_meta"
            })
        {
            try write(entries.remove(at: opening).entry)
        }

        let settings = WidgetSettingsStore(
            preferences: PreferenceFile(directoryURL: folder.appendingPathComponent("support")))
        settings.setTranscriptPollInterval(5)
        supervisor = SessionSupervisor(
            settings: settings, home: folder,
            heard: AgentHeardStore(directoryURL: folder), history: SessionHistoryStore(directoryURL: folder),
            workspaceNotifications: NotificationCenter(),
            now: { [unowned self] in date }, liveAgentProcesses: { [] }, agentProcessStartedAt: { _ in nil },
            onChange: { _, _ in }, onNotableEvent: { _ in })
        ingress = HookIngressController(
            socketURL: { [socket] in URL(fileURLWithPath: socket) },
            ingest: { [unowned self] request in
                defer { arrived += 1 }
                return supervisor.ingest(asked(request))
            },
            reveal: {}, log: { _ in })
        ingress.start()
    }

    private var date: Date { Date(timeIntervalSince1970: Double(clock) / 1_000) }

    /// The request as the sender made it, but for what it learned from the processes above it:
    /// above this one is the test, or the agent that runs the tests. The process has to be a
    /// living one, or the row closes at once.
    private func asked(_ request: HookIngressRequest) -> HookIngressRequest {
        HookIngressRequest(
            source: request.source, declaredEvent: request.declaredEvent, payload: request.payload,
            agentProcessID: getpid(), clientKind: headless ? .headless : nil, description: request.description,
            toolRunsInBackground: request.toolRunsInBackground, backgroundWork: request.backgroundWork)
    }

    /// Plays everything up to this many milliseconds from the start, in the order it is due.
    func move(to moment: Int) async throws {
        let end = start + moment
        while true {
            let entry = entries.first?.at ?? .max
            let read =
                supervisor.transcripts.nextReadAt.map { Int(($0.timeIntervalSince1970 * 1_000).rounded(.up)) } ?? .max
            if supervisor.sessionRecords.isWatching {
                nextRecordRead = nextRecordRead ?? clock + 500
            } else {
                nextRecordRead = nil
            }
            let due = min(entry, read, nextRecordRead ?? .max, nextMaintenance)
            guard due <= end else { break }
            clock = max(clock, due)
            if due == entry {
                try await play(entries.removeFirst().entry)
            } else if due == read {
                supervisor.transcripts.timerFired()
                await supervisor.transcripts.readTask?.value
            } else if due == nextRecordRead {
                supervisor.sessionRecords.poll()
                nextRecordRead = due + 500
            } else {
                supervisor.runMaintenance()
                nextMaintenance += Int(SessionSupervisor.maintenanceInterval * 1_000)
            }
            // They count the machine's seconds, not these.
            supervisor.transcripts.timer?.invalidate()
            supervisor.sessionRecords.timer?.invalidate()
            supervisor.maintenanceTimer?.invalidate()
            note()
        }
        clock = end
    }

    private func play(_ entry: JSONValue) async throws {
        if let hook = entry["hook"] {
            try await send(hook)
        } else if entry["line"] != nil {
            try write(entry)
        } else if case .object(var record)? = entry["record"] {
            record["pid"] = .number(Double(getpid()))
            try JSONEncoder().encode(JSONValue.object(record)).write(
                to: folder.appendingPathComponent(".claude/sessions/\(getpid()).json"), options: .atomic)
        }
    }

    /// Adds the recorded line to the file its agent wrote it in.
    private func write(_ entry: JSONValue) throws {
        guard let line = entry["line"] else { return }
        // A Codex subagent writes a file of its own.
        let file =
            entry["thread"]?.stringValue.map {
                transcript.deletingLastPathComponent()
                    .appendingPathComponent("rollout-2026-12-22T22-14-59-\($0).jsonl")
            } ?? transcript
        if !FileManager.default.fileExists(atPath: file.path) { try Data().write(to: file) }
        let handle = try FileHandle(forWritingTo: file)
        try handle.seekToEnd()
        try handle.write(contentsOf: JSONEncoder().encode(line) + Data("\n".utf8))
        try handle.close()
    }

    private func send(_ hook: JSONValue) async throws {
        let process = Process()
        process.executableURL = FixtureFile.sender
        process.arguments = [
            "--source", source.rawValue, "--event", try XCTUnwrap(hook["hook_event_name"]?.stringValue),
            "--socket", socket, "--timeout-ms", "30000",
        ]
        let input = Pipe()
        process.standardInput = input
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        guard case .object(var payload) = hook else { return XCTFail("a hook that is not an object") }
        payload["transcript_path"] = .string(transcript.path)
        let message = try JSONEncoder().encode(JSONValue.object(payload))
        let expected = arrived + 1
        try process.run()
        try input.fileHandleForWriting.write(contentsOf: message)
        try input.fileHandleForWriting.close()
        let limit = ContinuousClock.now + .seconds(60)
        while arrived < expected {
            guard ContinuousClock.now < limit else { throw Failure.neverArrived(hook) }
            try await Task.sleep(for: .milliseconds(2))
        }
        process.waitUntilExit()
    }

    /// The row in the words of `expected.json`.
    var shown: String {
        guard let row = supervisor.sessions.first else { return "no row" }
        var words = row.phase.rawValue
        for dialog in row.unansweredDialogs {
            words += ", asks \(dialog.kind?.rawValue ?? "unnamed")\(dialog.agentID == nil ? "" : " by a subagent")"
        }
        for kind in ActivityKind.allCases {
            let running = row.activities.count { $0.kind == kind }
            if running > 0 { words += ", \(running) \(kind.rawValue)" }
        }
        if let behind = row.backgroundWork?.count, behind > 0 { words += ", \(behind) left running" }
        return words
    }

    private func note() {
        guard !story.hasSuffix("  \(shown)") else { return }
        story += "\n  \(clock - start)  \(shown)"
    }

    func end() {
        ingress.stop()
        supervisor.stop()
        try? FileManager.default.removeItem(at: folder)
    }
}

extension JSONValue {
    fileprivate subscript(_ key: String) -> JSONValue? {
        if case .object(let fields) = self { fields[key] } else { nil }
    }

    fileprivate var stringValue: String? {
        if case .string(let value) = self { value } else { nil }
    }

    fileprivate var numberValue: Double? {
        if case .number(let value) = self { value } else { nil }
    }

    fileprivate var boolValue: Bool? {
        if case .bool(let value) = self { value } else { nil }
    }
}
