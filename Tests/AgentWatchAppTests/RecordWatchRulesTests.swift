import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// When Claude Code's record of a process is read, asked of the core (`RecordWatchCore`), against
/// the Swift copy the watcher keeps for when it is silent.
final class RecordWatchRulesTests: XCTestCase {
    private func session(
        _ id: String, _ phase: SessionPhase, process: Int32?, source: AgentSource = .claude
    ) -> SessionSnapshot {
        var session = SessionSnapshot(
            id: id, source: source, arrivalIndex: 0, title: nil, projectName: nil, phase: phase,
            lastObservedAt: Date(timeIntervalSinceReferenceDate: 0), clientKind: .cli)
        session.agentProcessID = process
        return session
    }

    func testEveryListAndReadingIsDecidedAsTheAppDecidedIt() throws {
        let lists: [(String, [SessionSnapshot])] = [
            ("nobody is asked", [session("a", .executing, process: 1)]),
            ("one is asked", [session("a", .waitingForUser, process: 1)]),
            (
                "a Codex row and a row with no process are not read",
                [
                    session("a", .waitingForUser, process: 1),
                    session("codex", .waitingForUser, process: 2, source: .codex),
                    session("b", .waitingForUser, process: nil),
                ]
            ),
            (
                "a second is asked",
                [session("b", .waitingForUser, process: 3), session("a", .waitingForUser, process: 1)]
            ),
            (
                "of two rows with one name the first counts",
                [
                    session("a", .waitingForUser, process: 1), session("a", .waitingForUser, process: 9),
                    session("b", .waitingForUser, process: 3),
                ]
            ),
            (
                "a row moves to another process",
                [session("a", .waitingForUser, process: 4), session("b", .waitingForUser, process: 3)]
            ),
            ("one is answered", [session("b", .waitingForUser, process: 3)]),
            ("nobody is asked again", []),
        ]
        let readings: [ClaudeSessionStatus] = [
            // A moment that comes back from nanoseconds as another number of seconds.
            ClaudeSessionStatus(state: .waiting, updatedAt: Date(timeIntervalSinceReferenceDate: 0.123_456_789_1)),
            ClaudeSessionStatus(state: .busy, updatedAt: Date(timeIntervalSinceReferenceDate: 787_000_001.5)),
        ]
        var watched: [RecordWatchCore.Watched] = []
        var running = false
        for (label, sessions) in lists {
            let core = try XCTUnwrap(RecordWatchCore.update(sessions: sessions, watched: watched, running: running))
            XCTAssertEqual(
                core, SessionRecordWatcher.Swift.update(sessions: sessions, watched: watched, running: running), label)
            watched = core.watched
            running = core.change != .stop
            for entry in watched {
                // Each reading twice in a row: the second is the one that is no news.
                for reading in [readings[0], readings[0], readings[1], readings[1], readings[0]] {
                    let read = try XCTUnwrap(
                        RecordWatchCore.reading(reading, of: entry.id, processID: entry.processID, watched: watched))
                    XCTAssertEqual(
                        read,
                        SessionRecordWatcher.Swift.reading(
                            reading, of: entry.id, processID: entry.processID, watched: watched), label)
                    watched = read.watched
                }
                let stale = try XCTUnwrap(
                    RecordWatchCore.reading(
                        readings[1], of: entry.id, processID: entry.processID + 100, watched: watched))
                XCTAssertEqual(
                    stale,
                    SessionRecordWatcher.Swift.reading(
                        readings[1], of: entry.id, processID: entry.processID + 100, watched: watched), label)
                XCTAssertFalse(stale.news, label)
            }
            let stranger = try XCTUnwrap(
                RecordWatchCore.reading(readings[0], of: "nobody", processID: 1, watched: watched))
            XCTAssertFalse(stranger.news, label)
            XCTAssertEqual(stranger.watched, watched, label)
        }
        XCTAssertFalse(running)
    }
}
