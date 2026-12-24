import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// When Claude Code's record of a process is read, asked of the core (`RecordWatchCore`) with the
/// watch the app keeps between the questions.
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

    func testTheWatchHandedBackDecidesTheNextList() throws {
        typealias List = (
            name: String, sessions: [SessionSnapshot], change: RecordWatchCore.Change, watched: [String: Int32]
        )
        let lists: [List] = [
            ("nobody is asked", [session("a", .executing, process: 1)], .stop, [:]),
            ("one is asked", [session("a", .waitingForUser, process: 1)], .startAndReadNow, ["a": 1]),
            (
                "a Codex row and a row with no process are not read",
                [
                    session("a", .waitingForUser, process: 1),
                    session("codex", .waitingForUser, process: 2, source: .codex),
                    session("b", .waitingForUser, process: nil),
                ], .keep, ["a": 1]
            ),
            (
                "of two rows with one name the first counts",
                [
                    session("a", .waitingForUser, process: 1), session("a", .waitingForUser, process: 9),
                    session("b", .waitingForUser, process: 3),
                ], .keep, ["a": 1, "b": 3]
            ),
            (
                "a row moves to another process",
                [session("a", .waitingForUser, process: 4), session("b", .waitingForUser, process: 3)], .keep,
                ["a": 4, "b": 3]
            ),
            ("one is answered", [session("b", .waitingForUser, process: 3)], .keep, ["b": 3]),
            ("nobody is asked again", [], .stop, [:]),
        ]
        var watched: [RecordWatchCore.Watched] = []
        var running = false
        for list in lists {
            let core = try XCTUnwrap(
                RecordWatchCore.update(sessions: list.sessions, watched: watched, running: running), list.name)
            XCTAssertEqual(core.change, list.change, list.name)
            XCTAssertEqual(
                Dictionary(uniqueKeysWithValues: core.watched.map { ($0.id, $0.processID) }), list.watched, list.name)
            watched = core.watched
            running = core.change != .stop
        }
    }

    /// The same reading twice is news once, also at a moment that comes back from nanoseconds as
    /// another number of seconds.
    func testAReadingIsNewsUntilTheNextOne() throws {
        let waiting = ClaudeSessionStatus(
            state: .waiting, updatedAt: Date(timeIntervalSinceReferenceDate: 0.123_456_789_1))
        let busy = ClaudeSessionStatus(state: .busy, updatedAt: Date(timeIntervalSinceReferenceDate: 787_000_001.5))
        var watched = try XCTUnwrap(
            RecordWatchCore.update(
                sessions: [session("a", .waitingForUser, process: 1)], watched: [], running: false)
        ).watched
        for (status, news) in [(waiting, true), (waiting, false), (busy, true), (busy, false), (waiting, true)] {
            let read = try XCTUnwrap(RecordWatchCore.reading(status, of: "a", processID: 1, watched: watched))
            XCTAssertEqual(read.news, news)
            XCTAssertEqual(read.watched.map(\.announced), [status], "handed back as it was written")
            watched = read.watched
        }
        for (id, process) in [("a", Int32(101)), ("nobody", 1)] {
            let read = try XCTUnwrap(RecordWatchCore.reading(busy, of: id, processID: process, watched: watched))
            XCTAssertFalse(read.news, "a record of another process, or of a row that is not watched")
            XCTAssertEqual(read.watched, watched)
        }
    }
}
