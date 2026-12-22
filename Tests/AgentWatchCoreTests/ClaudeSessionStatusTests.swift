import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchCore

/// Claude Code's own record of one of its processes, `~/.claude/sessions/<pid>.json`, as a
/// source of one fact and one only: the dialog this session was waiting on is gone.
///
/// Why it is needed at all: nothing else observes the moment a person answers. The hooks
/// report the request (`PermissionRequest`) and, much later, the end of the call that was
/// approved; the transcript writes nothing in between. Measured on this machine, a `git push`
/// approved at once left the row claiming "approval needed" for the 89 seconds the command
/// then ran.
final class ClaudeSessionStatusTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 2_000)

    func testTheRecordSayingNoDialogIsUpEndsAWait() throws {
        var engine = SessionStateEngine()
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .sessionStarted, observedAt: start))
        try engine.ingest(
            testEvent(sessionLabel: "alpha", kind: .turnStarted, observedAt: start + 1, mode: .standard))
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .userInputRequired, observedAt: start + 2))

        let updated = engine.apply(
            ClaudeSessionStatus(state: .busy, updatedAt: start + 3),
            toSessionWithID: "claude:alpha"
        )

        XCTAssertEqual(updated?.phase, .executing)
        XCTAssertNil(updated?.userInputRequestKind)
    }

    func testARecordStillShowingADialogLeavesTheWaitAlone() throws {
        var engine = SessionStateEngine()
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .sessionStarted, observedAt: start))
        try engine.ingest(
            testEvent(sessionLabel: "alpha", kind: .turnStarted, observedAt: start + 1, mode: .standard))
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .userInputRequired, observedAt: start + 2))

        let updated = engine.apply(
            ClaudeSessionStatus(state: .waiting, updatedAt: start + 3),
            toSessionWithID: "claude:alpha"
        )

        XCTAssertNil(updated)
        XCTAssertEqual(engine.snapshots["claude:alpha"]?.phase, .waitingForUser)
    }

    /// The ordering that decides the whole rule. `PermissionRequest` reaches this app before
    /// the dialog is on screen — read in Claude Code's own code, where the hook is consumed
    /// as part of the permission decision and the person is asked only afterwards — so at the
    /// moment the wait is raised the record still says `busy` from whenever the turn began.
    /// A rule that read the state alone would clear every wait as it was raised, and no
    /// dialog would ever light a lamp.
    func testAStatusFromBeforeTheDialogOpenedDoesNotEndTheWait() throws {
        var engine = SessionStateEngine()
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .sessionStarted, observedAt: start))
        try engine.ingest(
            testEvent(sessionLabel: "alpha", kind: .turnStarted, observedAt: start + 1, mode: .standard))
        try engine.ingest(testEvent(sessionLabel: "alpha", kind: .userInputRequired, observedAt: start + 2))

        let updated = engine.apply(
            ClaudeSessionStatus(state: .busy, updatedAt: start + 1),
            toSessionWithID: "claude:alpha"
        )

        XCTAssertNil(updated)
        XCTAssertEqual(engine.snapshots["claude:alpha"]?.phase, .waitingForUser)
    }

    /// A refused question ends the turn, and only the transcript says so. Its marker is written
    /// 9 ms before the record leaves `waiting`, and the record is heard first, so it must not make
    /// the marker old. Measured on Claude Code 2.1.354 on Windows.
    func testARecordAtRestDoesNotOutdateTheInterruptionThatLedToIt() throws {
        func phase(after state: ClaudeSessionStatus.State) throws -> SessionPhase? {
            var engine = SessionStateEngine()
            try engine.ingest(
                testEvent(sessionLabel: "alpha", kind: .turnStarted, observedAt: start, mode: .standard))
            try engine.ingest(testEvent(sessionLabel: "alpha", kind: .userInputRequired, observedAt: start + 1))
            XCTAssertNotNil(
                engine.apply(
                    ClaudeSessionStatus(state: state, updatedAt: start + 60.009), toSessionWithID: "claude:alpha"))
            engine.apply(.turnInterrupted(at: start + 60), toSessionWithID: "claude:alpha")
            return engine.snapshots["claude:alpha"]?.phase
        }

        XCTAssertEqual(try phase(after: .idle), .idle)
        XCTAssertEqual(try phase(after: .shell), .idle)
        XCTAssertEqual(
            try phase(after: .busy), .executing, "an answer after the interruption means it is already behind")
    }

    /// Codex keeps no such record, so a Codex row can only ever be reached by this through a
    /// mistake — a session label that collides, a caller that forgot to ask the source. The
    /// one door refuses it rather than trusting every caller to remember.
    func testACodexRowIsNeverTouchedByClaudeCodesRecord() throws {
        var engine = SessionStateEngine()
        try engine.ingest(
            testEvent(source: .codex, sessionLabel: "alpha", kind: .sessionStarted, observedAt: start))
        try engine.ingest(
            testEvent(
                source: .codex, sessionLabel: "alpha", kind: .turnStarted, observedAt: start + 1,
                mode: .standard))
        try engine.ingest(
            testEvent(source: .codex, sessionLabel: "alpha", kind: .userInputRequired, observedAt: start + 2))

        let updated = engine.apply(
            ClaudeSessionStatus(state: .busy, updatedAt: start + 3),
            toSessionWithID: "codex:alpha"
        )

        XCTAssertNil(updated)
        XCTAssertEqual(engine.snapshots["codex:alpha"]?.phase, .waitingForUser)
    }

    // MARK: - Reading the record

    /// The record as Claude Code 2.1.272 writes it, fields and all, taken from this machine
    /// while a dialog was up. `statusUpdatedAt` is milliseconds since the epoch.
    func testTheRecordIsReadAsClaudeCodeWritesIt() throws {
        let record = Data(
            """
            {"pid":22983,"sessionId":"464a8e07","cwd":"/somewhere","kind":"interactive",\
            "status":"waiting","waitingFor":"permission prompt",\
            "updatedAt":1789483499020,"statusUpdatedAt":1789483499020}
            """.utf8)

        let status = try XCTUnwrap(ClaudeSessionStatus(sessionRecord: record))

        XCTAssertEqual(status.state, .waiting)
        XCTAssertEqual(status.updatedAt, Date(timeIntervalSince1970: 1_789_483_499.020))
    }

    /// Only a record whose status and time are both certain is read: the time the status
    /// changed and not the time the record was written, one of the four words as written, a
    /// boolean, a string and a fraction for the time, a number no double holds, and a status
    /// written twice, in either order.
    func testARecordIsReadOnlyWhereItIsCertain() {
        func read(_ fields: String) -> ClaudeSessionStatus? {
            ClaudeSessionStatus(sessionRecord: Data("{\(fields)}".utf8))
        }
        func busy(atMilliseconds milliseconds: Double) -> ClaudeSessionStatus {
            ClaudeSessionStatus(state: .busy, updatedAt: Date(timeIntervalSince1970: milliseconds / 1000))
        }

        XCTAssertEqual(
            read(#""status":"busy","updatedAt":5,"statusUpdatedAt":1789483499021"#),
            busy(atMilliseconds: 1_789_483_499_021),
            "the time the status changed, not the time the record was written"
        )
        XCTAssertNil(read(#""status":"busy","updatedAt":1789483499021"#))
        XCTAssertNil(read(#""statusUpdatedAt":1789483499021"#))
        for word in ["nonsense", "", "Busy"] {
            XCTAssertNil(read(#""status":"\#(word)","statusUpdatedAt":1789483499021"#), word)
        }
        // A key written twice keeps its first value.
        XCTAssertNil(read(#""status":"nonsense","status":"busy","statusUpdatedAt":1789483499021"#))
        XCTAssertEqual(
            read(#""status":"busy","status":"nonsense","statusUpdatedAt":1789483499021"#),
            busy(atMilliseconds: 1_789_483_499_021)
        )
        // A boolean answers for the number one or nothing.
        XCTAssertEqual(read(#""status":"busy","statusUpdatedAt":true"#), busy(atMilliseconds: 1))
        XCTAssertEqual(read(#""status":"busy","statusUpdatedAt":false"#), busy(atMilliseconds: 0))
        XCTAssertNil(read(#""status":"busy","statusUpdatedAt":"1789483499021""#))
        XCTAssertNil(read(#""status":"busy","statusUpdatedAt":null"#))
        XCTAssertNil(read(#""status":"busy","statusUpdatedAt":1e400"#))
        XCTAssertEqual(
            read(#""status":"busy","statusUpdatedAt":1789483499020.5"#),
            busy(atMilliseconds: 1_789_483_499_020.5),
            "half a millisecond is half a millisecond"
        )
    }
}
