import AgentWatchCore
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/EventLog/`: the line the event log writes about each kind of
/// event, how it bounds an entry, what it reads back from a file it finds, and what it does with
/// the file as entries arrive — growing it, rewriting it, waiting out a disk that refuses, and
/// bringing back a file somebody deleted. The Rust core's `event_log` checks itself against these
/// files (`native/core/tests/event_log_fixture.rs`).
///
/// Recorded on macOS 27.2 by `HookIngressController` and `EventDebugLog` on a real file, with the
/// app's own rules (`EventLogRules.Swift`) — the rules the log had before it moved to the core in
/// step 3.6 of the Windows plan. Each test checks both: the app's rules, and the core as the app
/// asks it through the bridge.
/// `AGENT_WATCH_RECORD_FIXTURES=EventLogFixtureTests swift test --filter
/// EventLogFixtureTests` writes them again from the app's rules.
@MainActor
final class EventLogFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/EventLog")

    func testTheLineAboutAnEventIsWhatWasRecorded() throws {
        XCTAssertEqual(Set(Self.kinds).count, Self.kinds.count, "a kind listed twice leaves another out")
        try check("lines.json") { try Self.encoder.encode(Self.lines) }
    }

    func testABoundedEntryIsWhatWasRecorded() throws {
        try check("entries.json") { try Self.encoder.encode(Self.entries) }
    }

    func testAStampedEntryIsWhatWasRecorded() throws {
        try check("stamped.json") { try Self.encoder.encode(Self.stamped) }
    }

    /// The fixtures' comparison of the core passes on the app's rules too, should the core
    /// refuse in a build without the debug stop; this asks the core alone.
    func testTheCoreAnswersEachQuestionItself() throws {
        let event = EventEnvelope(
            source: .claude, sessionID: "id_one", activityID: "", observedAt: .now, kind: .activityStarted,
            activityKind: .shell, agentID: "agent_a")
        XCTAssertEqual(EventLogRules.Core.line(for: event), "Claude · id_one · activityStarted shell ·  · from agent_a")
        XCTAssertEqual(EventLogRules.Core.entry(time: "09:41:05", message: "a\nb"), "09:41:05  a b")
        XCTAssertEqual(EventLogRules.Core.bounded(["x\ry", ""]), ["x y", ""])
        for (tail, cut, entries, rewrite) in [
            ("", true, [String](), true), ("no line feed", true, [], true), ("", false, [], false),
            ("half\none\n", true, ["one"], true), ("one\ntwo", false, ["one", "two"], false),
        ] {
            let stored = try XCTUnwrap(EventLogRules.Core.stored(tail: Data(tail.utf8), cut: cut))
            XCTAssertEqual(stored.entries, entries, tail)
            XCTAssertEqual(stored.needsRewrite, rewrite, tail)
            let swift = EventLogRules.Swift.stored(tail: Data(tail.utf8), cut: cut)
            XCTAssertEqual(swift.entries, entries, tail)
            XCTAssertEqual(swift.needsRewrite, rewrite, tail)
        }
    }

    func testTheFileIsKeptAsRecorded() throws {
        try check("file.json") { try Self.encoder.encode(try Self.scenarios.map(self.run)) }
    }

    // MARK: - The line about an event

    private struct Line: Encodable {
        let source: String
        let sessionID: String
        let kind: String
        let activityKind: String?
        let activityID: String?
        let agentID: String?
        let line: String
    }

    /// Every kind of event, every kind of activity, and each optional part alone and together.
    private static var lines: [Line] {
        var events: [EventEnvelope] = []
        let at = Date(timeIntervalSinceReferenceDate: 800_000_000)
        for kind in kinds {
            events.append(EventEnvelope(source: .claude, sessionID: "id_one", observedAt: at, kind: kind))
        }
        for activity in ActivityKind.allCases {
            events.append(
                EventEnvelope(
                    source: .codex, sessionID: "id_two", activityID: "call_\(activity.rawValue)", observedAt: at,
                    kind: .activityStarted, activityKind: activity))
        }
        events.append(
            EventEnvelope(
                source: .claude, sessionID: "id_three", observedAt: at, kind: .userInputRequired, agentID: "agent_a"))
        events.append(
            EventEnvelope(
                source: .codex, sessionID: "", activityID: "", observedAt: at, kind: .activityCompleted,
                activityKind: .shell, agentID: ""))
        events.append(
            EventEnvelope(
                source: .claude, sessionID: "id · dot", activityID: "call · 1", observedAt: at, kind: .activityFailed,
                activityKind: .subagent, agentID: "agent · b"))
        return events.map { event in
            Line(
                source: event.source.rawValue, sessionID: event.sessionID, kind: event.kind.rawValue,
                activityKind: event.activityKind?.rawValue, activityID: event.activityID, agentID: event.agentID,
                line: HookIngressController.describe(event))
        }
    }

    private static let kinds: [EventKind] = [
        .sessionStarted, .sessionEnded, .turnStarted, .activityStarted, .activityCompleted, .activityFailed,
        .userInputRequired, .turnCompleted, .turnFailed, .turnRateLimited, .turnInterrupted,
    ]

    /// Fails to build when `EventKind` gains a case, so that `kinds` is extended with it.
    private static func listed(_ kind: EventKind) {
        switch kind {
        case .sessionStarted, .sessionEnded, .turnStarted, .activityStarted, .activityCompleted, .activityFailed,
            .userInputRequired, .turnCompleted, .turnFailed, .turnRateLimited, .turnInterrupted:
            break
        }
    }

    // MARK: - A bounded entry

    private struct Entry: Encodable {
        let entry: String
        let bounded: String
    }

    /// The byte limit met by one-, two-, three- and four-byte characters at each side of it, and
    /// line breaks of every kind.
    private static var entries: [Entry] {
        var texts = ["", "plain", "a\nb", "a\rb", "a\r\nb", "\r\n", "\n\n", "tab\there", "\u{2028}line separator"]
        for length in [1020, 1021, 1022, 1023, 1024, 1025, 1026, 2000] {
            texts.append(String(repeating: "a", count: length))
        }
        for character in ["é", "€", "😀", "e\u{301}"] {
            for pad in 0..<5 {
                texts.append(String(repeating: "a", count: 1018 + pad) + String(repeating: character, count: 3))
            }
        }
        texts.append(String(repeating: "a", count: 1019) + "\r\n" + String(repeating: "b", count: 10))
        texts.append(String(repeating: "\n", count: 1100))
        // All at once, as the window bounds its backlog; one at a time, the file's scenarios.
        return zip(texts, EventLogRules.bounded(texts)).map { Entry(entry: $0, bounded: $1) }
    }

    // MARK: - A stamped entry

    private struct Stamped: Encodable {
        let time: String
        let message: String
        let entry: String
    }

    /// A message stamped as the log stamps it: the time, two spaces, the message bounded, and
    /// the whole bounded again — so a message at the limit loses its end to the stamp.
    private static var stamped: [Stamped] {
        var messages = ["", "plain", "a\r\nb", "Codex · id · turnStarted"]
        for length in [1012, 1013, 1014, 1015, 1024, 1025, 2000] {
            messages.append(String(repeating: "a", count: length))
        }
        messages.append(String(repeating: "é", count: 600))
        return ["09:41:05", "", "23:59:59"].flatMap { time in
            messages.map { Stamped(time: time, message: $0, entry: EventLogRules.entry(time: time, message: $0)) }
        }
    }

    // MARK: - The file

    /// What a file starts as, built the same way by the core's test: literal text, bytes in
    /// hexadecimal, or `count` numbered lines each `width` bytes long with its line feed.
    private enum Part: Encodable {
        case text(String)
        case hex(String)
        case lines(count: Int, width: Int)

        var bytes: Data {
            switch self {
            case let .text(text):
                return Data(text.utf8)
            case let .hex(hex):
                return Data(hex.split(separator: " ").compactMap { UInt8($0, radix: 16) })
            case let .lines(count, width):
                var data = Data()
                for index in 0..<count {
                    let number = String(format: "line %05d ", index)
                    data.append(
                        Data(
                            (number + String(repeating: "x", count: max(0, width - number.utf8.count - 1)) + "\n").utf8)
                    )
                }
                return data
            }
        }

        private enum Keys: String, CodingKey { case text, hex, count, width }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .text(text): try container.encode(text, forKey: .text)
            case let .hex(hex): try container.encode(hex, forKey: .hex)
            case let .lines(count, width):
                try container.encode(count, forKey: .count)
                try container.encode(width, forKey: .width)
            }
        }
    }

    /// One thing done to the log: `count` entries numbered on from the last, one entry of this
    /// text, bytes added to the file by somebody else, the file deleted, the folder made to
    /// refuse new files or to take them again, or the app started again on what the file holds.
    private enum Step: Encodable {
        case append(Int)
        case appendText(String)
        case grow([Part])
        case deleteFile
        case refuseRewrites(Bool)
        case reopen

        private enum Keys: String, CodingKey { case append, appendText, grow, deleteFile, refuseRewrites, reopen }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .append(count): try container.encode(count, forKey: .append)
            case let .appendText(text): try container.encode(text, forKey: .appendText)
            case let .grow(parts): try container.encode(parts, forKey: .grow)
            case .deleteFile: try container.encode(true, forKey: .deleteFile)
            case let .refuseRewrites(refuses): try container.encode(refuses, forKey: .refuseRewrites)
            case .reopen: try container.encode(true, forKey: .reopen)
            }
        }
    }

    private struct Scenario {
        let name: String
        /// `nil`: no file at all.
        let file: [Part]?
        let steps: [Step]
    }

    /// The log's window and the file, after opening and after each step. A list of up to twelve
    /// is given whole; a longer one by its count, its first three and its last three.
    private struct State: Encodable {
        let storedLineCount: Int
        let recent: Listing
        /// `nil` when there is no file.
        let file: Listing?
        let fileBytes: Int?
    }

    private struct Listing: Encodable {
        let count: Int
        let items: [String]

        init(_ all: [String]) {
            count = all.count
            items = all.count <= 12 ? all : Array(all.prefix(3)) + Array(all.suffix(3))
        }
    }

    private struct Run: Encodable {
        let name: String
        let file: [Part]?
        let steps: [Step]
        /// After opening, then after each step.
        let states: [State]
    }

    private static let scenarios: [Scenario] = [
        Scenario(name: "no-file", file: nil, steps: [.append(1)]),
        Scenario(name: "empty", file: [.text("")], steps: []),
        Scenario(name: "only-line-feeds", file: [.text("\n\n\n")], steps: []),
        Scenario(name: "three-lines", file: [.text("one\ntwo\nthree\n")], steps: [.append(1)]),
        Scenario(name: "no-last-line-feed", file: [.text("one\ntwo")], steps: [.append(1)]),
        Scenario(name: "carriage-returns", file: [.text("a\r\nb\r\nc\rd\n\r\n")], steps: []),
        Scenario(
            name: "invalid-utf8", file: [.text("ok\n"), .hex("ff fe 41 0a c3 28 0a e2 82"), .text("\nend\n")], steps: []
        ),
        Scenario(name: "long-line", file: [.text(String(repeating: "z", count: 3000) + "\nshort\n")], steps: []),
        Scenario(name: "line-of-1024", file: [.text(String(repeating: "y", count: 1024) + "\n")], steps: []),
        Scenario(name: "line-of-1025", file: [.text(String(repeating: "y", count: 1025) + "\n")], steps: []),
        Scenario(name: "thousand-lines", file: [.lines(count: 1000, width: 20)], steps: [.append(1)]),
        Scenario(name: "thousand-and-one-lines", file: [.lines(count: 1001, width: 20)], steps: []),
        Scenario(name: "past-a-megabyte", file: [.lines(count: 2000, width: 600)], steps: [.append(1)]),
        Scenario(
            name: "grows-and-compacts", file: nil, steps: [.append(999), .append(1), .append(1), .append(600)]),
        Scenario(
            name: "refused-rewrite-waits", file: nil,
            steps: [
                .append(1000), .refuseRewrites(true), .append(1), .append(499), .append(1), .append(1),
                .refuseRewrites(false), .append(499), .append(1), .append(1),
            ]),
        // The size an append is refused at, to the byte: a file twelve bytes short takes one more
        // entry and refuses the next; eleven short refuses the first.
        Scenario(
            name: "file-twelve-bytes-short", file: [.lines(count: 10, width: 20)],
            steps: [
                .grow([
                    .lines(count: 1000, width: 1040), .lines(count: 8, width: 1040),
                    .text(String(repeating: "x", count: 43) + "\n"),
                ]),
                .append(1), .append(1),
            ]),
        Scenario(
            name: "file-eleven-bytes-short", file: [.lines(count: 10, width: 20)],
            steps: [
                .grow([
                    .lines(count: 1000, width: 1040), .lines(count: 8, width: 1040),
                    .text(String(repeating: "x", count: 44) + "\n"),
                ]),
                .append(1),
            ]),
        // Where reading back starts, to the byte. Lines of 4 KiB keep the file under the 500 lines
        // a rewrite keeps, so what is read back shows whether the first line was kept: a file of exactly a
        // megabyte is read whole; a byte more starts the read one byte into the first line, which
        // is dropped; and a read that starts exactly at the start of a line drops that line too.
        Scenario(name: "exactly-a-megabyte", file: [.lines(count: 256, width: 4096)], steps: []),
        Scenario(
            name: "a-megabyte-and-a-byte",
            file: [.lines(count: 1, width: 4097), .lines(count: 255, width: 4096)], steps: []),
        Scenario(name: "cut-at-a-line-start", file: [.lines(count: 257, width: 4096)], steps: []),
        // A folder that refuses new files still lets the file take appends; a deleted file then
        // cannot come back, and the log waits.
        Scenario(
            name: "appends-while-the-folder-refuses", file: nil,
            steps: [
                .append(1), .refuseRewrites(true), .append(3), .deleteFile, .append(1), .append(500),
                .refuseRewrites(false), .append(1),
            ]),
        Scenario(
            name: "deleted-file-comes-back", file: nil, steps: [.append(10), .deleteFile, .append(1), .append(5)]),
        Scenario(name: "reopen-keeps-the-tail", file: nil, steps: [.append(1200), .reopen, .append(3)]),
        Scenario(
            name: "long-and-broken-entries", file: nil,
            steps: [
                .appendText(String(repeating: "é", count: 600)), .appendText("a\r\nb\nc"), .appendText(""),
                .appendText(String(repeating: "\n", count: 3)), .reopen,
            ]),
        // A log of at most a thousand lines of at most a kilobyte stays under a megabyte, so only
        // a file that grew by other hands reaches the size an append is refused at.
        Scenario(
            name: "file-grown-past-its-size", file: [.lines(count: 10, width: 20)],
            steps: [
                .append(1), .grow([.lines(count: 1000, width: 1040)]), .append(1),
                .grow([.lines(count: 10, width: 1040)]), .append(1), .append(1),
            ]),
    ]

    private func run(_ scenario: Scenario) throws -> Run {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("event-log-fixture-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer {
            try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
            try? FileManager.default.removeItem(at: directory)
        }
        let fileURL = directory.appendingPathComponent("event-debug.log")
        if let parts = scenario.file {
            try parts.reduce(into: Data()) { $0.append($1.bytes) }.write(to: fileURL)
        }
        var log = EventDebugLog(directoryURL: directory)
        var states = [state(of: log, fileURL: fileURL)]
        var number = 0
        var refuses = false
        for step in scenario.steps {
            switch step {
            case let .append(count):
                for _ in 0..<count {
                    number += 1
                    log.append(String(format: "entry %05d", number))
                }
            case let .appendText(text):
                log.append(text)
            case let .grow(parts):
                let handle = try FileHandle(forWritingTo: fileURL)
                try handle.seekToEnd()
                try handle.write(contentsOf: parts.reduce(into: Data()) { $0.append($1.bytes) })
                try handle.close()
            case .deleteFile:
                // Removing a file takes a folder that can be written, so a refusing folder opens
                // for the removal alone, as when somebody deletes the file in Finder.
                try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
                try FileManager.default.removeItem(at: fileURL)
                try FileManager.default.setAttributes(
                    [.posixPermissions: refuses ? 0o500 : 0o700], ofItemAtPath: directory.path)
            case let .refuseRewrites(refusing):
                refuses = refusing
                try FileManager.default.setAttributes(
                    [.posixPermissions: refuses ? 0o500 : 0o700], ofItemAtPath: directory.path)
            case .reopen:
                log = EventDebugLog(directoryURL: directory)
            }
            states.append(state(of: log, fileURL: fileURL))
        }
        return Run(name: scenario.name, file: scenario.file, steps: scenario.steps, states: states)
    }

    private func state(of log: EventDebugLog, fileURL: URL) -> State {
        let data = try? Data(contentsOf: fileURL)
        let lines = data.map {
            String(decoding: $0, as: UTF8.self).components(separatedBy: "\n").filter { !$0.isEmpty }
        }
        return State(
            storedLineCount: log.storedLineCount, recent: Listing(log.recentEntries()), file: lines.map(Listing.init),
            fileBytes: data?.count)
    }

    // MARK: -

    nonisolated private static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }()

    /// Records `name` from the app's rules, or compares it with what the app's rules and the core
    /// each make now.
    private func check(_ name: String, _ make: () throws -> Data) throws {
        let url = Self.fixtures.appendingPathComponent(name)
        let swift = try EventLogRules.$usesSwiftRules.withValue(true) { try make() }
        if recordsFixtures(of: Self.self) {
            try FileManager.default.createDirectory(at: Self.fixtures, withIntermediateDirectories: true)
            try swift.write(to: url)
            return
        }
        let recorded = String(decoding: try Data(contentsOf: url), as: UTF8.self)
        XCTAssertEqual(String(decoding: swift, as: UTF8.self), recorded, "\(name), the app's rules")
        XCTAssertEqual(String(decoding: try make(), as: UTF8.self), recorded, "\(name), the core")
    }
}
