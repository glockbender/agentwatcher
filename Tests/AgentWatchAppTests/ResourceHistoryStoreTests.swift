import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// A closed session keeps its peak memory and CPU time across a restart.
@MainActor
final class ResourceHistoryStoreTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)

    func testASessionThatEndsIsWrittenAndReadBackByTheNextLaunch() throws {
        let folder = try scratchFolder()
        let store = ResourceHistoryStore(directoryURL: folder)
        let session = measuredSession()
        store.sessionsChanged([session])
        store.add(testReport(footprint: 612 << 20, sessions: [session], at: now))
        XCTAssertFalse(fileExists(in: folder), "an open session's figures wait for its end")

        var closed = session
        closed.phase = .sessionClosed
        store.sessionsChanged([closed])

        XCTAssertEqual(try keptRecords(in: folder)[session.id]?.peakFootprint, 612 << 20)
        ResourceHistoryStore(directoryURL: folder).save()
        XCTAssertEqual(
            try keptRecords(in: folder)[session.id]?.peakFootprint, 612 << 20, "the next launch goes on from the file")
    }

    /// A row dismissed while its agent still runs has ended for the widget, and is written too.
    func testARowThatLeavesTheListIsWritten() throws {
        let folder = try scratchFolder()
        let store = ResourceHistoryStore(directoryURL: folder)
        let session = measuredSession()
        store.sessionsChanged([session])
        store.add(testReport(footprint: 1 << 20, sessions: [session], at: now))

        store.sessionsChanged([])

        XCTAssertTrue(fileExists(in: folder))
    }

    func testQuittingWritesTheOpenSessions() throws {
        let folder = try scratchFolder()
        let store = ResourceHistoryStore(directoryURL: folder)
        let session = measuredSession()
        store.sessionsChanged([session])
        store.add(testReport(footprint: 1 << 20, sessions: [session], at: now))

        store.save()

        XCTAssertNotNil(try keptRecords(in: folder)[session.id])
    }

    private func measuredSession() -> SessionSnapshot {
        testSession(phase: .executing, agentProcessID: 100, lastObservedAt: now)
    }

    private func fileExists(in folder: URL) -> Bool {
        FileManager.default.fileExists(atPath: folder.appendingPathComponent("session-resources.json").path)
    }

    private func scratchFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchResourceHistory.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}
