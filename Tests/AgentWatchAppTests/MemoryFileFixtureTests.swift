import AgentWatchCore
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Memory/`, which the Rust core in `native/core` reads and writes
/// too: the two files the app keeps between launches, read through the stores that read them.
///
/// The files `JSONEncoder` wrote are the format; the ones ending in `-by-rust` are what the core
/// makes of the same sessions, and have to read back as the same values. `readings.jsonl` holds
/// inputs neither ever writes and what `JSONDecoder` made of each, measured on macOS 27.2: the
/// stores read every row the same, but for the ones named here (`docs/rust-core-files.md`). A row
/// that fails means the reader changed, and the file is not to be edited to match.
@MainActor
final class MemoryFileFixtureTests: XCTestCase {
    /// The rows the core reads as nothing where `JSONDecoder` reads a value: moments outside
    /// 1678–2261, and a whole number written from 2^53 on as a fraction or a power.
    private static let theCoreReadsAsNothing: Set<String> = [
        "moment 1e12", "moment -1e12", "moment 1e300", "footprint 1e19",
    ]

    func testWhatRustWritesReadsBackAsWhatThisAppWrote() throws {
        let swift = try sessions(from: "sessions-remembered-by-the-store.json")
        let rust = try sessions(from: "sessions-remembered-by-rust.json")

        XCTAssertEqual(rust.remembered, swift.remembered)
        XCTAssertEqual(rust.rememberedAgentProcesses, swift.rememberedAgentProcesses)
        XCTAssertEqual(rust.remembered.count, 1, "a file that read as nothing would also compare equal")
        XCTAssertEqual(rust.rememberedAgentProcesses.count, 2)

        let swiftResources = try resources(from: "session-resources.json")
        let rustResources = try resources(from: "session-resources-by-rust.json")
        XCTAssertEqual(rustResources, swiftResources)
        XCTAssertEqual(rustResources.count, 2)
    }

    func testEveryFileThisAppWroteReadsBack() throws {
        XCTAssertEqual(try sessions(from: "sessions-remembered-every-field.json").remembered.count, 1)
        XCTAssertEqual(try sessions(from: "sessions-remembered-required-only.json").remembered.count, 1)
        XCTAssertEqual(
            try sessions(from: "sessions-remembered-required-only.json").rememberedAgentProcesses, [],
            "a file with no pairings has none to give back")
    }

    func testEveryUnusualInputReadsAsTheFileSays() throws {
        let rows = try readings()

        XCTAssertEqual(rows.count, 26)
        for row in rows {
            let directory = try makeDirectory()
            defer { try? FileManager.default.removeItem(at: directory) }
            switch row.file {
            case "sessions":
                try Data(row.document.utf8).write(to: directory.appendingPathComponent("sessions-remembered.json"))
                let remembered = SessionHistoryStore(directoryURL: directory).remembered
                guard let expected = row.swift, !Self.theCoreReadsAsNothing.contains(row.name) else {
                    XCTAssertEqual(remembered, [], row.name)
                    continue
                }
                XCTAssertEqual(remembered.count, 1, row.name)
                guard let session = remembered.first else {
                    continue
                }
                if let title = expected.title {
                    XCTAssertEqual(session.title, title, row.name)
                }
                if let agentProcessID = expected.agentProcessID {
                    XCTAssertEqual(session.agentProcessID, agentProcessID, row.name)
                }
                if let lastObservedAt = expected.lastObservedAt {
                    XCTAssertEqual(session.lastObservedAt.timeIntervalSinceReferenceDate, lastObservedAt, row.name)
                }
                if let arrivalIndex = expected.arrivalIndex {
                    XCTAssertEqual(session.arrivalIndex, arrivalIndex, row.name)
                }
            case "resources":
                try Data(row.document.utf8).write(to: directory.appendingPathComponent("session-resources.json"))
                ResourceHistoryStore(directoryURL: directory).save()
                let records = try keptRecords(in: directory)
                guard let expected = row.swift, !Self.theCoreReadsAsNothing.contains(row.name) else {
                    XCTAssertEqual(records, [:], row.name)
                    continue
                }
                XCTAssertEqual(records.count, 1, row.name)
                if let peakFootprint = expected.peakFootprint {
                    XCTAssertEqual(records.values.first?.peakFootprint, peakFootprint, row.name)
                }
            default:
                XCTFail("\(row.name): no file called \(row.file)")
            }
        }
    }

    private struct Row: Decodable {
        let name: String
        let file: String
        let document: String
        let swift: Expectation?
    }

    /// What a row gives back, field by field: a key that is absent is not checked, and a
    /// key that is `null` expects no value.
    private struct Expectation: Decodable {
        let title: String??
        let agentProcessID: Int32??
        let lastObservedAt: Double?
        let arrivalIndex: Int?
        let peakFootprint: UInt64?

        private enum CodingKeys: String, CodingKey {
            case title, agentProcessID, lastObservedAt, arrivalIndex, peakFootprint
        }

        init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            title = try Self.nullable(String.self, .title, in: container)
            agentProcessID = try Self.nullable(Int32.self, .agentProcessID, in: container)
            lastObservedAt = try container.decodeIfPresent(Double.self, forKey: .lastObservedAt)
            arrivalIndex = try container.decodeIfPresent(Int.self, forKey: .arrivalIndex)
            peakFootprint = try container.decodeIfPresent(UInt64.self, forKey: .peakFootprint)
        }

        private static func nullable<T: Decodable>(
            _ type: T.Type, _ key: CodingKeys, in container: KeyedDecodingContainer<CodingKeys>
        ) throws -> T?? {
            guard container.contains(key) else {
                return nil
            }
            return .some(try container.decodeIfPresent(type, forKey: key))
        }
    }

    private func sessions(from name: String) throws -> SessionHistoryStore {
        let directory = try makeDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        try FileManager.default.copyItem(
            at: fixture(name), to: directory.appendingPathComponent("sessions-remembered.json"))
        return SessionHistoryStore(directoryURL: directory)
    }

    private func resources(from name: String) throws -> [String: KeptResourceRecord] {
        let directory = try makeDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        try FileManager.default.copyItem(
            at: fixture(name), to: directory.appendingPathComponent("session-resources.json"))
        ResourceHistoryStore(directoryURL: directory).save()
        return try keptRecords(in: directory)
    }

    private func readings() throws -> [Row] {
        let decoder = JSONDecoder()
        return try String(contentsOf: fixture("readings.jsonl"), encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map { try decoder.decode(Row.self, from: Data($0.utf8)) }
    }

    private func fixture(_ name: String) -> URL {
        FixtureFile.url("Memory/\(name)")
    }

    private func makeDirectory() throws -> URL {
        try FileManager.default.url(
            for: .itemReplacementDirectory,
            in: .userDomainMask,
            appropriateFor: FileManager.default.temporaryDirectory,
            create: true
        )
    }
}
