import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchCoreBridge

/// The Swift side of `Fixtures/Tooling/heard.json`: `agents-heard.json` as a file the store reads,
/// and the changes and questions that follow, each with what the store held after it and whether
/// it wrote. The Rust core reads the same file and answers the same steps
/// (`engine_bridge`, `every_heard_step_answers_as_swift_did`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=AgentHeardFixtureTests swift test --filter AgentHeardFixtureTests`
/// writes it again.
@MainActor
final class AgentHeardFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Tooling/heard.json")

    private static let start = Date(timeIntervalSinceReferenceDate: 800_000_000)

    private enum Step {
        case edit(ToolingCore.HeardEdit)
        case delivery(AgentSource, HeardFolder)
        case hasHeard(AgentSource)
    }

    private struct Scenario {
        let name: String
        let file: String?
        let steps: [Step]
    }

    private struct Recorded: Encodable {
        let name: String
        let file: String?
        let read: ToolingCore.HeardDocument
        let steps: [RecordedStep]
    }

    private struct RecordedStep: Encodable {
        let change: ToolingCore.HeardQuestion.Change
        /// For a change: `{"write": …, "document": …}`; for a question, its answer.
        let answer: Answer
    }

    private enum Answer: Encodable {
        case change(write: Bool, document: ToolingCore.HeardDocument)
        case delivery(String)
        case heard(Bool)

        private enum Keys: String, CodingKey { case write, document }

        func encode(to encoder: any Encoder) throws {
            switch self {
            case let .change(write, document):
                var container = encoder.container(keyedBy: Keys.self)
                try container.encode(write, forKey: .write)
                try container.encode(document, forKey: .document)
            case let .delivery(named):
                var container = encoder.singleValueContainer()
                try container.encode(named)
            case let .heard(heard):
                var container = encoder.singleValueContainer()
                try container.encode(heard)
            }
        }
    }

    private static func at(_ seconds: TimeInterval) -> Date { start.addingTimeInterval(seconds) }

    private static let scenarios: [Scenario] = [
        Scenario(
            name: "events closer than a minute, then a minute after the one held, then the clock back",
            file: nil,
            steps: [
                .delivery(.claude, .default),
                .edit(.record(.claude, label: nil, at: at(0))),
                .edit(.record(.claude, label: nil, at: at(59))),
                .edit(.record(.claude, label: nil, at: at(118))),
                .edit(.record(.claude, label: nil, at: at(178))),
                .edit(.record(.claude, label: nil, at: at(100))),
                .delivery(.claude, .default),
                .hasHeard(.codex),
            ]),
        Scenario(
            name: "an install claimed twice and given up twice",
            file: nil,
            steps: [
                .edit(.recordInstall(.codex, label: nil)),
                .edit(.recordInstall(.codex, label: nil)),
                .delivery(.codex, .default),
                .edit(.forgetInstall(.codex, label: nil)),
                .edit(.forgetInstall(.codex, label: nil)),
                .delivery(.codex, .default),
            ]),
        Scenario(
            name: "a listed folder heard first",
            file: nil,
            steps: [
                .edit(.recordInstall(.codex, label: "id_0123456789abcdef")),
                .delivery(.codex, .listed(label: "id_0123456789abcdef")),
                .edit(.record(.codex, label: "id_0123456789abcdef", at: at(0))),
                .hasHeard(.codex),
                .delivery(.codex, .default),
                .delivery(.codex, .listed(label: "id_0123456789abcdef")),
                .edit(.record(.codex, label: nil, at: at(1))),
            ]),
        Scenario(
            name: "a file with keys this app never wrote",
            file: #"{"heard":{"claude":1789483499.5,"gemini":1,"nobody@x":2},"installed":["codex","nobody"]}"#,
            steps: [
                .delivery(.claude, .default),
                .delivery(.codex, .default),
                .edit(.record(.claude, label: nil, at: Date(timeIntervalSince1970: 1_789_483_529.5))),
                .edit(.record(.codex, label: nil, at: Date(timeIntervalSince1970: 1_789_483_529.5))),
            ]),
        Scenario(
            name: "a number out of double range",
            file: #"{"heard":{"claude":1e400},"installed":["claude"]}"#,
            steps: [.delivery(.claude, .default), .hasHeard(.claude)]),
        Scenario(
            name: "a key written twice keeps its first value",
            file: #"{"heard":{"claude":1,"claude":2},"installed":[]}"#,
            steps: [.edit(.record(.claude, label: nil, at: Date(timeIntervalSince1970: 61.5)))]),
        Scenario(
            name: "half a file",
            file: #"{"heard":{}}"#,
            steps: [.hasHeard(.claude), .edit(.recordInstall(.claude, label: nil))]),
        Scenario(
            name: "a moment before 1970",
            file: #"{"heard":{"codex":-5},"installed":[]}"#,
            steps: [
                .hasHeard(.codex),
                .edit(.record(.codex, label: nil, at: Date(timeIntervalSince1970: 54))),
                .edit(.record(.codex, label: nil, at: Date(timeIntervalSince1970: 55))),
            ]),
    ]

    private func recording(swiftRules: Bool) throws -> Data {
        let recorded = try AgentHeardStore.$usesSwiftRules.withValue(swiftRules) {
            try Self.scenarios.map { scenario in
                let directory = FileManager.default.temporaryDirectory
                    .appendingPathComponent("agent-heard-fixture-\(UUID().uuidString)")
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                defer { try? FileManager.default.removeItem(at: directory) }
                if let file = scenario.file {
                    try Data(file.utf8).write(to: directory.appendingPathComponent("agents-heard.json"))
                }
                let store = AgentHeardStore(directoryURL: directory)
                var wrote = false
                store.onWrite = { _ in wrote = true }
                let read = store.document
                let steps = scenario.steps.map { step -> RecordedStep in
                    wrote = false
                    switch step {
                    case let .edit(edit):
                        switch edit {
                        case let .recordInstall(source, label):
                            store.recordInstall(source, folder: label.map { .listed(label: $0) } ?? .default)
                        case let .forgetInstall(source, label):
                            store.forgetInstall(source, folder: label.map { .listed(label: $0) } ?? .default)
                        case let .record(source, label, at):
                            store.record(source, folder: label.map { .listed(label: $0) } ?? .default, at: at)
                        }
                        return RecordedStep(
                            change: .edit(edit), answer: .change(write: wrote, document: store.document))
                    case let .delivery(source, folder):
                        let delivery =
                            switch store.delivery(for: source, folder: folder) {
                            case .arrived: "arrived"
                            case .nothingSinceInstall: "nothingSinceInstall"
                            case .unknown: "unknown"
                            }
                        return RecordedStep(change: .delivery(source, label: folder.label), answer: .delivery(delivery))
                    case let .hasHeard(source):
                        return RecordedStep(change: .hasHeard(source), answer: .heard(store.hasHeard(from: source)))
                    }
                }
                return Recorded(name: scenario.name, file: scenario.file, read: read, steps: steps)
            }
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(recorded)
    }

    /// The Swift rules write the fixture; the store asking the core must hold and write the same.
    func testEveryStepIsWhatWasRecorded() throws {
        let swift = try recording(swiftRules: true)
        if recordsFixtures(of: Self.self) {
            try swift.write(to: Self.fixture)
            return
        }
        let recorded = String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self)
        XCTAssertEqual(String(decoding: swift, as: UTF8.self), recorded, "the Swift rules")
        XCTAssertEqual(String(decoding: try recording(swiftRules: false), as: UTF8.self), recorded, "the core")
    }

    /// The bytes the store writes are the core's, and the Swift rules read them back as they were.
    func testTheFileTheCoreWritesReadsBackInSwift() throws {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("agent-heard-fixture-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = AgentHeardStore(directoryURL: directory)
        store.record(.codex, folder: .listed(label: "id_0123456789abcdef"), at: Self.at(0.25))
        store.recordInstall(.claude)
        let written = try Data(contentsOf: directory.appendingPathComponent("agents-heard.json"))
        XCTAssertEqual(
            String(decoding: written, as: UTF8.self),
            #"{"heard":{"codex@id_0123456789abcdef":1778307200.25},"installed":["claude"]}"#)
        let back = AgentHeardStore.$usesSwiftRules.withValue(true) { AgentHeardStore(directoryURL: directory) }
        XCTAssertEqual(back.document, store.document)
    }
}
