import Foundation
import XCTest

@testable import AgentWatchLookup

/// The reads of a file's two ends, on real files.
final class TitleFileSystemTests: XCTestCase {
    func testTheLiveReadReturnsOnlyTheTailOfALongFile() throws {
        let url = try makeTemporaryFile(contents: String(repeating: "a", count: 500) + "TAIL")

        let data = TitleFileSystem.live.readTail(url.path, 16)

        XCTAssertEqual(data.map { String(decoding: $0, as: UTF8.self) }, "aaaaaaaaaaaaTAIL")
    }

    func testTheLiveReadReturnsAShortFileWhole() throws {
        let url = try makeTemporaryFile(contents: "короткий")

        let data = TitleFileSystem.live.readTail(url.path, 64 * 1024)

        XCTAssertEqual(data.map { String(decoding: $0, as: UTF8.self) }, "короткий")
    }

    func testTheLiveReadHandlesAnEmptyFileAndAMissingOne() throws {
        let url = try makeTemporaryFile(contents: "")

        // `readToEnd` reports nothing rather than empty data at EOF; either way there is
        // no title to find, which is all the caller needs.
        XCTAssertTrue(TitleFileSystem.live.readTail(url.path, 1_024)?.isEmpty ?? true)
        XCTAssertNil(TitleFileSystem.live.readTail("/nonexistent/session_index.jsonl", 1_024))
        XCTAssertNil(TitleFileSystem.live.readTail(url.path, 0))
    }

    private func makeTemporaryFile(contents: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("agent-watch-title-\(UUID().uuidString).jsonl")
        try Data(contents.utf8).write(to: url)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }
}
