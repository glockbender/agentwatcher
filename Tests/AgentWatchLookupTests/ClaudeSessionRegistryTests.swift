import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchLookup

/// Where Claude Code's records of its processes are found. What a record says, and whose it is, is
/// checked in the core (`claude_record`, `claude_record_recognition`).
final class ClaudeSessionRegistryTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("agent-watch-session-registry-tests-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: folder)
    }

    /// Beside every record Claude Code keeps a `<pid>.<hash>.key` file, a record can outlive its
    /// process, and a folder that is not there at all is a machine without Claude Code.
    func testOnlyRecordsOfRunningProcessesAreReadAndAMissingFolderHoldsNone() throws {
        try record("kept", as: "39806.json")
        try record("a key", as: "39806.db773a6c.key")
        try record("no number", as: "notes.json")
        try record("gone", as: "7.json")

        XCTAssertEqual(
            ClaudeSessionRegistry.records(of: [39806, 40], inFolders: [folder]),
            [ProcessSearch.Record(processID: 39806, text: "kept")])
        XCTAssertEqual(
            ClaudeSessionRegistry.records(
                of: [39806], inFolders: [folder.appendingPathComponent("absent", isDirectory: true)]),
            [])
    }

    /// Measured on Claude Code 2.1.294: a Claude started with `CLAUDE_CONFIG_DIR` keeps its
    /// record in that folder and none under `~/.claude`. Every listed folder is read, in order.
    func testARecordInAnotherFolderIsFound() throws {
        let other = folder.appendingPathComponent("other", isDirectory: true)
        try record("default", as: "1.json")
        try record("other", as: "2.json", in: other)
        try record("left behind", as: "1.json", in: other)

        let found = ClaudeSessionRegistry.records(of: [1, 2], inFolders: [folder, other])
        XCTAssertEqual(found.first, ProcessSearch.Record(processID: 1, text: "default"))
        XCTAssertEqual(Set(found.map(\.text)), ["default", "other", "left behind"])
    }

    /// A process that died without removing its record leaves the file, and its number may go to
    /// a process of another folder: the live one's record is read, whichever folder comes first.
    func testADeadProcesssFileDoesNotHideTheLiveOnes() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let folders = ["default", "added"].map { root.appendingPathComponent($0, isDirectory: true) }
        let files = folders.map { $0.appendingPathComponent("sessions/7.json") }
        func chosen(startedAt seconds: TimeInterval?) -> String? {
            ClaudeSessionRegistry.recordURL(
                ofProcess: 7, inFolders: folders,
                startTime: { _ in seconds.map(Date.init(timeIntervalSince1970:)) })?.path
        }
        for folder in folders {
            try FileManager.default.createDirectory(
                at: folder.appendingPathComponent("sessions"), withIntermediateDirectories: true)
        }

        XCTAssertEqual(chosen(startedAt: 9_000), files[0].path, "no record yet: where most of them are")
        try Data(#"{"pid":7}"#.utf8).write(to: files[1])
        XCTAssertEqual(chosen(startedAt: 9_000), files[1].path, "the only file is read without asking")

        try Data(#"{"pid":7,"startedAt":1000000}"#.utf8).write(to: files[0])
        try Data(#"{"pid":7,"startedAt":9000000}"#.utf8).write(to: files[1])
        XCTAssertEqual(chosen(startedAt: 9_000), files[1].path)
        XCTAssertEqual(chosen(startedAt: 1_000), files[0].path)
        XCTAssertEqual(chosen(startedAt: 5_000), files[0].path, "neither is this process's: the first one")
        XCTAssertEqual(chosen(startedAt: nil), files[0].path)
    }

    private func record(_ contents: String, as name: String, in folder: URL? = nil) throws {
        let directory = ClaudeSessionRegistry.directory(inFolder: folder ?? self.folder)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data(contents.utf8).write(to: directory.appendingPathComponent(name))
    }
}
