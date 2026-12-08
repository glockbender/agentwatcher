import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

/// The Swift side of `Fixtures/Transcript/lines.jsonl`, which the Rust core in `native/core`
/// reads too.
///
/// Each row holds one transcript line written in an unusual way, a timestamp above all, and the
/// moment this reader dates it by, in milliseconds, or `null` where it carries no timestamp a
/// reader can read. The numbers are this reader's answers, so a row that fails here means the
/// reader changed, and the file is not to be edited to match.
final class TranscriptFixtureTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 100_000)

    func testEveryLineWrittenInAnUnusualWayIsDatedAsTheFileSays() throws {
        let rows = try rows()

        XCTAssertEqual(rows.count, 118)
        for row in rows {
            let data = Data((row.line + "\n").utf8)
            for source in [AgentSource.claude, .codex] {
                let increment = try TranscriptReader.read(increment: data, source: source, observedAt: now)

                XCTAssertEqual(
                    increment.newestRecordAt.map { Int64(($0.timeIntervalSince1970 * 1_000).rounded()) },
                    row.newestRecordAt,
                    "\(row.name), \(source)"
                )
                XCTAssertEqual(increment.facts, [], "\(row.name), \(source)")
                XCTAssertEqual(increment.consumedByteCount, data.count, "\(row.name), \(source)")
            }
        }
    }

    private struct Row: Decodable {
        let name: String
        let line: String
        let newestRecordAt: Int64?
    }

    private func rows() throws -> [Row] {
        let url =
            URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures/Transcript/lines.jsonl")
        let decoder = JSONDecoder()
        return try String(contentsOf: url, encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map { try decoder.decode(Row.self, from: Data($0.utf8)) }
    }
}
