import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

/// The one phase a restart may bring back, and the evidence it has to bring back with it.
///
/// A session waiting for a person is the state that does not decay — nothing but that person
/// can end it, and no hook announces it a second time — so it is both the most useful state
/// to restore and the most expensive one to get wrong: the row it produces is the widget's
/// attention state.
///
/// What counts as evidence, and which evidence keeps a wait, are the core's cases
/// (`native/core/tests/remembered_wait.rs`).
final class RememberedWaitTests: XCTestCase {
    private let waitedAt = Date(timeIntervalSince1970: 1_700_000_000)
    /// The dialog `waiting()` is waiting on, and what the transcript is asked about.
    private let dialog = AwaitedDialog(activityID: "call-1", kind: .approval)

    /// The seam: the file keeps the wait, the engine refuses to claim it. Two rules that used
    /// to be one function, and a row that came back saying "waiting for you" on a memory
    /// alone would be the alarm that is always wrong.
    func testTheFileKeepsTheWaitAndTheEngineStillWillNotClaimIt() throws {
        let waiting = self.waiting()

        let kept = SessionHistory.remembered(waiting)
        XCTAssertEqual(kept.phase, .waitingForUser)
        XCTAssertEqual(kept.unansweredDialogs.first?.activityID, "call-1")
        XCTAssertEqual(kept.userInputRequestKind, .approval)

        var engine = SessionStateEngine()
        let restored = try XCTUnwrap(engine.restore([kept]).first)

        XCTAssertEqual(restored.phase, .disconnected, "nothing has been heard, so nothing is claimed yet")
        XCTAssertNil(restored.userInputRequestKind)
        XCTAssertEqual(
            engine.rememberedWaitsAwaitingEvidence["claude:abc"]?.dialogs.first?.activityID,
            "call-1",
            "the wait is set aside, not thrown away"
        )
    }

    /// The transcript agrees: the awaited call never reported back, and nothing at all has
    /// happened since. That is the case this feature exists for.
    func testAWaitTheTranscriptDoesNotContradictComesBack() throws {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])

        let restored = engine.confirmRememberedWait(
            forSessionWithID: "claude:abc",
            evidence: evidence(callEndedAt: nil)
        )

        XCTAssertEqual(restored?.phase, .waitingForUser)
        XCTAssertEqual(restored?.unansweredDialogs.first?.activityID, "call-1")
        XCTAssertEqual(restored?.userInputRequestKind, .approval)
        XCTAssertEqual(restored?.lastObservedAt, waitedAt, "the wait began then, and reading a file is not an event")
        XCTAssertTrue(engine.rememberedWaitsAwaitingEvidence.isEmpty)
    }

    /// The person answered while the app was down: the call reported back, so the wait is
    /// over and the row must not be put back into it.
    ///
    /// Dated at the wait itself rather than after it, which is what makes this the awaited
    /// call's own doing. A record the reader cannot date lands exactly here — so this is the
    /// case where "did anything happen since" says nothing and the identifier decides alone.
    func testAnAnsweredWaitDoesNotComeBack() {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])

        let restored = engine.confirmRememberedWait(
            forSessionWithID: "claude:abc",
            evidence: evidence(callEndedAt: waitedAt)
        )

        XCTAssertNil(restored)
        XCTAssertEqual(engine.snapshots["claude:abc"]?.phase, .disconnected)
    }

    /// A transcript that could not be found or read says nothing, and nothing is not weak
    /// evidence for a claim about a person.
    func testAWaitNoFileCanAnswerForIsDropped() {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])

        let restored = engine.confirmRememberedWait(forSessionWithID: "claude:abc", evidence: nil)

        XCTAssertNil(restored)
        XCTAssertEqual(engine.snapshots["claude:abc"]?.phase, .disconnected)
        XCTAssertTrue(engine.rememberedWaitsAwaitingEvidence.isEmpty, "answered either way, so nothing is left over")
    }

    /// An event is the live truth and is younger than any file the app is part-way through
    /// reading. The memory has to lose, and it has to lose without leaving anything behind.
    func testAHookArrivingFirstWinsAndTakesTheMemoryWithIt() throws {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])

        try engine.ingest(
            EventEnvelope(source: .claude, sessionID: "abc", observedAt: waitedAt + 600, kind: .turnStarted)
        )
        let refused = engine.confirmRememberedWait(
            forSessionWithID: "claude:abc",
            evidence: evidence(callEndedAt: nil)
        )

        XCTAssertNil(refused)
        XCTAssertEqual(engine.snapshots["claude:abc"]?.phase, .executing)
        XCTAssertTrue(engine.rememberedWaitsAwaitingEvidence.isEmpty)
    }

    /// Every other phase is still left behind, for the reason it always was: a phase claiming
    /// work with no activities and an old age is what the core's silence rule reports as a fault.
    /// A closed session is not written at all (`testAClosedSessionIsNotKeptForTheNextLaunch`).
    func testNoOtherPhaseIsKept() {
        for phase in SessionPhase.allCases where phase != .waitingForUser && phase != .sessionClosed {
            var snapshot = waiting()
            snapshot.phase = phase
            XCTAssertEqual(SessionHistory.remembered(snapshot).phase, .disconnected, "\(phase)")
            XCTAssertTrue(SessionHistory.remembered(snapshot).unansweredDialogs.isEmpty, "\(phase)")
        }
    }

    /// The window between restoring and the transcript answering, in which the file is
    /// rewritten anyway.
    ///
    /// `restore` demotes the row to `no signal` and holds the wait in memory alone, and the
    /// application publishes right there — a session leaving is written at once, so the write
    /// is not deferred. If the records took the demoted row at face value, the launch that
    /// exists to bring the wait back would be the thing that erased it, and quitting before
    /// the read finished would lose it for good.
    func testAWaitStillBeingCheckedIsNotErasedFromTheFileByTheLaunchThatRestoredIt() throws {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])

        let written = SessionHistory.records(
            of: engine.snapshots.values,
            awaiting: engine.rememberedWaitsAwaitingEvidence
        )

        let record = try XCTUnwrap(written.first)
        XCTAssertEqual(record.phase, .waitingForUser, "the file goes on saying what it said")
        XCTAssertEqual(record.unansweredDialogs.first?.activityID, "call-1")
        XCTAssertEqual(record.userInputRequestKind, .approval)
    }

    /// And once the question is settled the file follows the answer, rather than holding the
    /// wait open for the life of the process.
    func testOnceTheWaitIsAnsweredTheFileFollowsTheAnswer() throws {
        var engine = SessionStateEngine()
        engine.restore([SessionHistory.remembered(waiting())])
        engine.confirmRememberedWait(
            forSessionWithID: "claude:abc",
            evidence: evidence(callEndedAt: waitedAt + 1)
        )

        let written = SessionHistory.records(
            of: engine.snapshots.values,
            awaiting: engine.rememberedWaitsAwaitingEvidence
        )

        XCTAssertEqual(try XCTUnwrap(written.first).phase, .disconnected)
        XCTAssertTrue(try XCTUnwrap(written.first).unansweredDialogs.isEmpty)
    }

    /// A turn that failed takes its open Codex questions with it, a usage limit leaves them.
    func testARememberedCodexQuestionEndsWithAFailedTurnAndNotWithALimit() throws {
        let question = HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_fixture:0")
        let expected: [(error: String, open: Set<String>)] = [
            ("server_overloaded", []), ("usage_limit_exceeded", [question]),
        ]
        for (error, open) in expected {
            let tail = """
                {"timestamp":"2026-12-22T20:15:00Z","type":"event_msg","payload":{"type":"item_completed",\
                "item":{"type":"AgentMessage","id":"call_fixture","delivery":"async","questions":[{"title":"Which?"}]}}}
                {"timestamp":"2026-12-22T20:15:01Z","type":"event_msg","payload":{"type":"task_complete",\
                "error":{"message":"text","codex_error_info":"\(error)"}}}

                """
            let evidence = try XCTUnwrap(
                TranscriptWatchCore.tailWaitEvidence(Data(tail.utf8), source: .codex, dialogs: []) ?? nil)
            XCTAssertEqual(evidence.openCodexQuestions, open, error)
        }
    }

    func testUnnamedLiveWaitIgnoresOldEndingsButAcceptsCurrentOnes() throws {
        let offsets: [TimeInterval] = [-1, 0, 1]
        for offset in offsets {
            let at = waitedAt + offset
            let facts: [TranscriptFact] = [
                .callReturned(activityID: "old-call", at: at),
                .callFailed(activityID: "old-call", at: at),
                .workEnded(activityID: "old-call", at: at),
            ]
            for fact in facts {
                var engine = SessionStateEngine()
                let waiting = try engine.ingest(
                    EventEnvelope(
                        source: .claude, sessionID: "abc", observedAt: waitedAt,
                        kind: .userInputRequired, userInputRequestKind: .approval)
                )
                XCTAssertEqual(
                    waiting.unansweredDialogs, [AwaitedDialog(kind: .approval)],
                    "asked, with no call of its own to name")
                engine.apply(fact, toSessionWithID: waiting.id)
                XCTAssertEqual(
                    engine.snapshots[waiting.id]?.phase, offset < 0 ? .waitingForUser : .executing,
                    "\(fact)")
            }
        }
    }

    /// A word from a session the row has moved on from must not spend the wait.
    ///
    /// After `/bg` the parked original goes on reporting — the end of a turn that finished in
    /// the copy, and its own end when its terminal closes — and the engine drops every one of
    /// those: the copy is the conversation now. The wait is set aside for the *row*, and a
    /// message the row refuses to apply is not the row speaking for itself.
    func testAnEventTheRowRefusesDoesNotSpendItsRememberedWait() throws {
        var engine = SessionStateEngine()
        var waiting = self.waiting()
        waiting.continuedBy = ["copy"]
        engine.restore([SessionHistory.remembered(waiting)])
        XCTAssertNotNil(engine.rememberedWaitsAwaitingEvidence["claude:abc"], "set aside by the restore")

        _ = try engine.ingest(
            EventEnvelope(
                source: .claude, sessionID: "abc", observedAt: waitedAt + 60, kind: .sessionEnded)
        )

        XCTAssertEqual(
            engine.rememberedWaitsAwaitingEvidence["claude:abc"]?.dialogs.first?.activityID,
            "call-1",
            "the original's parting word changed nothing on the row, so it spent nothing"
        )
        XCTAssertEqual(engine.snapshots["claude:abc"]?.phase, .disconnected, "and the row is where it was")
    }

    /// A dialog belongs to one agent, and a restart that forgot which would hand the wait to
    /// the main thread: the next call by any other subagent would then read as the answer,
    /// which is the whole bug this owner exists to prevent — reintroduced by a restart.
    func testARestartRemembersWhichAgentTheDialogBelongsTo() throws {
        let asked = AwaitedDialog(agentID: "reviewer-a", activityID: "call-1", kind: .approval)
        var waiting = self.waiting()
        waiting.setAwaitedDialogs([asked])

        let kept = SessionHistory.remembered(waiting)
        XCTAssertEqual(kept.unansweredDialogs.first?.agentID, "reviewer-a")

        var engine = SessionStateEngine()
        engine.restore([kept])

        XCTAssertEqual(
            engine.rememberedWaitsAwaitingEvidence["claude:abc"]?.dialogs.first?.agentID,
            "reviewer-a",
            "the owner is set aside with the wait, not thrown away"
        )

        let restored = try XCTUnwrap(
            engine.confirmRememberedWait(
                forSessionWithID: "claude:abc",
                evidence: SessionHistory.RememberedWaitEvidence(
                    dialogs: [.init(dialog: asked, callEndedAt: nil)], newestInterruptionAt: nil)
            )
        )

        XCTAssertEqual(restored.phase, .waitingForUser)
        XCTAssertEqual(restored.unansweredDialogs.first?.agentID, "reviewer-a")
    }

    /// Every dialog crosses the restart, not just the first: two subagents can be asked at
    /// once, and the file is all that brings either of them back.
    func testARestartRemembersEveryDialogAndNotOnlyTheFirst() throws {
        let first = AwaitedDialog(agentID: "reviewer-a", activityID: "a-bash", kind: .approval)
        let second = AwaitedDialog(agentID: "reviewer-b", activityID: "b-bash", kind: .selection)
        var waiting = self.waiting()
        waiting.setAwaitedDialogs([first, second])

        let kept = SessionHistory.remembered(waiting)
        XCTAssertEqual(kept.unansweredDialogs, [first, second])

        var engine = SessionStateEngine()
        engine.restore([kept])

        XCTAssertEqual(
            engine.rememberedWaitsAwaitingEvidence["claude:abc"]?.dialogs,
            [first, second],
            "both are set aside, and the wait is over only when the last is answered"
        )
    }

    /// The transcript read about `dialog`, with no interruption in it.
    private func evidence(callEndedAt moment: Date?) -> SessionHistory.RememberedWaitEvidence {
        SessionHistory.RememberedWaitEvidence(
            dialogs: [.init(dialog: dialog, callEndedAt: moment)], newestInterruptionAt: nil)
    }

    private func waiting() -> SessionSnapshot {
        SessionSnapshot(
            id: "claude:abc",
            source: .claude,
            arrivalIndex: 0,
            phase: .waitingForUser,
            userInputRequestKind: .approval,
            awaitedDialogs: [dialog],
            activities: [SessionActivity(id: "call-1", kind: .shell, startedAt: waitedAt - 5)],
            lastObservedAt: waitedAt
        )
    }
}
