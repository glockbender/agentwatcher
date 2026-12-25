import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchCore

/// What a session brings back from a previous launch, and what it must leave behind.
final class SessionHistoryTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_700_000_000)

    func testRestoringContextKeepsTranscriptCountsAndDropsOldClaudeRelayFigures() {
        let tokensOnly = SessionContextTelemetry(totalInputTokens: 5_000)
        let withPercentage = SessionContextTelemetry(totalInputTokens: 10_000, usedPercentage: 4)
        var engine = SessionStateEngine()

        let restored = engine.restore([
            SessionSnapshot(
                id: "claude:relay", source: .claude, arrivalIndex: 0, phase: .completed, lastObservedAt: now,
                contextTelemetry: withPercentage),
            SessionSnapshot(
                id: "claude:transcript", source: .claude, arrivalIndex: 1, phase: .completed, lastObservedAt: now,
                contextTelemetry: tokensOnly),
            SessionSnapshot(
                id: "codex:transcript", source: .codex, arrivalIndex: 2, phase: .completed, lastObservedAt: now,
                contextTelemetry: withPercentage),
        ])
        let figures = Dictionary(uniqueKeysWithValues: restored.map { ($0.id, $0) })

        XCTAssertEqual(restored.count, 3)
        XCTAssertNil(figures["claude:relay"]?.contextTelemetry)
        XCTAssertEqual(figures["claude:transcript"]?.contextTelemetry, tokensOnly)
        XCTAssertEqual(figures["codex:transcript"]?.contextTelemetry, withPercentage)
    }

    /// The lifecycle is the half that cannot survive, and the reason is stronger than the
    /// invariant it also follows from: a session restored as `executing` has an empty
    /// activity list and an old age, which is exactly the shape the core's silence rule calls
    /// an unexplained silence. Every restart would raise a warning triangle on every session
    /// that had been working — an alarm that is always wrong.
    func testARestoredSessionKeepsNoLifecycleAndRaisesNoAlarm() {
        var engine = SessionStateEngine()
        let working = SessionSnapshot(
            id: "claude:abc",
            source: .claude,
            arrivalIndex: 0,
            phase: .executing,
            userInputRequestKind: .approval,
            awaitedDialogs: [AwaitedDialog(activityID: "call-1", kind: .approval)],
            activities: [SessionActivity(id: "call-1", kind: .shell, startedAt: now - 600)],
            lastObservedAt: now - 600,
            monitoringFault: .unexplainedSilence
        )

        let restored = engine.restore([working])

        XCTAssertEqual(restored.map(\.id), ["claude:abc"])
        let stored = engine.snapshots["claude:abc"]
        XCTAssertEqual(stored?.phase, .disconnected)
        XCTAssertEqual(stored?.activities, [])
        XCTAssertEqual(stored?.unansweredDialogs, [])
        XCTAssertNil(stored?.userInputRequestKind)
        XCTAssertNil(stored?.monitoringFault)
    }

    /// Work the last turn left running goes the same way its activities do, and for the same
    /// reason: nothing has been observed since, so nothing may be claimed.
    ///
    /// The row draws this list as a live fact — `still running in the background: 1 shell
    /// command` — and after a restart there is no one to correct it until the session speaks
    /// again. Kept, it would also draw two sessions in the same real state differently: the
    /// one whose `Stop` happened to report a list would carry a counter over the restart,
    /// while the one whose background call this app merely counted would not, because its
    /// activities were cleared.
    func testARestoredSessionClaimsNoBackgroundWorkNobodyHasSeenSince() {
        var working = SessionSnapshot(
            id: "claude:abc",
            source: .claude,
            arrivalIndex: 0,
            phase: .completed,
            lastObservedAt: now - 600
        )
        working.backgroundWork = [.shell]

        let remembered = SessionHistory.remembered(working)

        XCTAssertNil(remembered.backgroundWork)
    }

    /// Order is the one thing a restart could quietly ruin. The index a session was given
    /// when it first appeared is kept, so the rows come back where they were — and the
    /// engine's counter has to move past them, or the next new session would be handed an
    /// index a restored row already holds and the two would trade places on every rehash.
    func testRestoredRowsKeepTheirPlaceAndANewSessionJoinsAfterThem() throws {
        var engine = SessionStateEngine()

        let restored = engine.restore([
            remembered(id: "claude:second", arrivalIndex: 7),
            remembered(id: "claude:first", arrivalIndex: 5),
        ])

        XCTAssertEqual(restored.map(\.id), ["claude:first", "claude:second"])
        XCTAssertEqual(engine.snapshots["claude:first"]?.arrivalIndex, 5)
        XCTAssertEqual(engine.snapshots["claude:second"]?.arrivalIndex, 7)

        let fresh = try engine.ingest(event(sessionLabel: "third"))
        XCTAssertEqual(fresh.arrivalIndex, 8)
    }

    /// Restoring runs at launch, before the socket is listening, so this is a guard rather
    /// than an everyday case. It is still the one that matters: an event is the live truth
    /// and a memory of the same session is by definition older than it.
    func testAMemoryNeverOverwritesASessionTheAppHasAlreadyHeardFrom() throws {
        var engine = SessionStateEngine()
        let live = try engine.ingest(event(sessionLabel: "abc"))
        XCTAssertEqual(live.phase, .idle)

        let restored = engine.restore([remembered(id: live.id, arrivalIndex: 4)])

        XCTAssertEqual(restored, [])
        XCTAssertEqual(engine.snapshots[live.id]?.arrivalIndex, 0)
        XCTAssertEqual(engine.snapshots[live.id]?.phase, .idle)
    }

    /// The index is what keeps the rows still, so two rows must never hold the same one. A
    /// memory is skipped when its session is already here, but a memory of a *different*
    /// session still carries an index the engine may have handed out in the meantime — and
    /// the list is sorted by it, so a tie leaves the order to whatever a dictionary rehash
    /// gives, which is the shuffling `arrivalIndex` exists to stop.
    func testARestoredRowNeverTakesAnIndexTheEngineHasAlreadyHandedOut() throws {
        var engine = SessionStateEngine()
        let live = try engine.ingest(event(sessionLabel: "fresh"))
        XCTAssertEqual(live.arrivalIndex, 0)

        let restored = engine.restore([remembered(id: "claude:from-before", arrivalIndex: 0)])

        XCTAssertEqual(restored.count, 1)
        XCTAssertEqual(
            Set(engine.snapshots.values.map(\.arrivalIndex)).count,
            2,
            "two rows on one index leave their order to a rehash"
        )
    }

    /// A closed session has ended for good, so the memory written for the next launch leaves
    /// it out; only the sessions still open come back.
    func testAClosedSessionIsNotKeptForTheNextLaunch() {
        let open = SessionSnapshot(
            id: "claude:open", source: .claude, arrivalIndex: 0, phase: .idle, lastObservedAt: now)
        let closed = SessionSnapshot(
            id: "claude:closed", source: .claude, arrivalIndex: 1, phase: .sessionClosed, lastObservedAt: now)

        let kept = SessionHistory.records(of: [open, closed])

        XCTAssertEqual(kept.map(\.id), ["claude:open"])
    }

    private func remembered(id: String, arrivalIndex: Int) -> SessionSnapshot {
        SessionSnapshot(
            id: id,
            source: .claude,
            arrivalIndex: arrivalIndex,
            phase: .executing,
            lastObservedAt: now - 600
        )
    }

    private func event(sessionLabel: String) -> EventEnvelope {
        testEvent(sessionLabel: sessionLabel, observedAt: now)
    }
}

extension SessionHistory {
    /// The rows the next launch reads of these: the core writes the memory file and reads it back.
    static func records(
        of sessions: some Collection<SessionSnapshot>, awaiting: [String: RememberedWait] = [:],
        file: StaticString = #filePath, line: UInt = #line
    ) -> [SessionSnapshot] {
        guard
            let written = MemoryFilesCore.sessionMemoryWrite(
                sessions: Array(sessions), awaiting: awaiting, agentProcesses: [],
                at: Date(timeIntervalSince1970: 1_700_000_000), written: nil)?.file,
            let memory = MemoryFilesCore.readSessionMemory(Data(written.utf8))
        else {
            XCTFail("the core gave no memory file", file: file, line: line)
            return []
        }
        return memory.sessions
    }

    /// One row as the next launch reads it. A closed row has none: it is not written.
    static func remembered(
        _ snapshot: SessionSnapshot, file: StaticString = #filePath, line: UInt = #line
    ) -> SessionSnapshot {
        guard let record = records(of: [snapshot], file: file, line: line).first else {
            XCTFail("the row is not in the memory file", file: file, line: line)
            return snapshot
        }
        return record
    }
}
