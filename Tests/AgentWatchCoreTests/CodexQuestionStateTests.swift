import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchCore

final class CodexQuestionStateTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1234)
    private func event(_ kind: EventKind, after seconds: TimeInterval, activity: String? = nil) -> EventEnvelope {
        EventEnvelope(
            source: .codex, sessionID: "thread", activityID: activity, observedAt: start + seconds, kind: kind)
    }

    func testQuestionsOutliveDeliveryOtherWorkAndPartialReplies() throws {
        var engine = SessionStateEngine()
        let id = try XCTUnwrap(engine.ingest(event(.turnStarted, after: 0))).id
        engine.apply(.codexQuestionAsked(activityID: "first", at: start + 1), toSessionWithID: id)
        engine.apply(.codexQuestionAsked(activityID: "second", at: start + 1), toSessionWithID: id)
        engine.apply(.callReturned(activityID: "first", at: start + 2), toSessionWithID: id)
        try engine.ingest(event(.activityStarted, after: 3, activity: "shell"))
        XCTAssertTrue(try XCTUnwrap(engine.snapshots[id]).attention == .needsPerson)
        try engine.ingest(event(.turnCompleted, after: 4))
        engine.apply(.codexQuestionAnswered(activityID: "first", at: start + 5), toSessionWithID: id)
        XCTAssertEqual(engine.snapshots[id]?.attention, .needsPerson)
        engine.apply(.codexQuestionAnswered(activityID: "second", at: start + 6), toSessionWithID: id)
        XCTAssertEqual(engine.snapshots[id]?.phase, .completed)
        XCTAssertEqual(engine.snapshots[id]?.attention, .done)
    }

    func testCancelledQuestionCannotReopenFromALateRead() throws {
        var engine = SessionStateEngine()
        let id = try XCTUnwrap(engine.ingest(event(.turnStarted, after: 0))).id
        engine.apply(.codexQuestionAsked(activityID: "question", at: start + 1), toSessionWithID: id)
        try engine.ingest(event(.turnInterrupted, after: 2))
        engine.apply(.codexQuestionAsked(activityID: "question", at: start + 1), toSessionWithID: id)
        XCTAssertFalse(try XCTUnwrap(engine.snapshots[id]).attention == .needsPerson)
    }
    func testEarlierInterruptionDoesNotClearANewerQuestionOrRewindTheCutoff() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        engine.apply(.codexQuestionAsked(activityID: "newer", at: start + 3), toSessionWithID: id)
        try engine.ingest(event(.turnInterrupted, after: 2))
        XCTAssertTrue(try XCTUnwrap(engine.snapshots[id]).attention == .needsPerson)
        try engine.ingest(event(.turnInterrupted, after: 5))
        try engine.ingest(event(.turnInterrupted, after: 2))
        engine.apply(.codexQuestionAsked(activityID: "stale", at: start + 5), toSessionWithID: id)
        XCTAssertFalse(try XCTUnwrap(engine.snapshots[id]).attention == .needsPerson)
    }

    func testRestartRestoresOnlyQuestionsStillOpenInTheTranscript() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        let first = TranscriptFact.codexQuestionAsked(activityID: "first", at: start + 1)
        let second = TranscriptFact.codexQuestionAsked(activityID: "second", at: start + 2)
        engine.apply(first, toSessionWithID: id)
        engine.apply(second, toSessionWithID: id)
        let history = SessionHistory.records(of: engine.snapshots.values)
        var restored = SessionStateEngine()
        XCTAssertFalse(try XCTUnwrap(restored.restore(history).first).attention == .needsPerson)
        let evidence = SessionHistory.RememberedWaitEvidence(
            dialogs: [], newestInterruptionAt: nil, openCodexQuestions: ["second"])
        let row = try XCTUnwrap(restored.confirmRememberedWait(forSessionWithID: id, evidence: evidence))
        XCTAssertTrue(row.attention == .needsPerson)
        XCTAssertEqual(row.pendingCodexQuestions, ["second": start + 2])
        restored.apply(.codexQuestionAnswered(activityID: "second", at: start + 6), toSessionWithID: id)
        XCTAssertFalse(try XCTUnwrap(restored.snapshots[id]).attention == .needsPerson)
    }

    /// An event after a restart that neither answers nor cancels a question leaves the
    /// remembered ones where they were: only the transcript can say whether they are still open.
    func testAnEventAfterARestartLeavesTheRememberedQuestionsToTheTranscript() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        let first = TranscriptFact.codexQuestionAsked(activityID: "first", at: start + 1)
        engine.apply(first, toSessionWithID: id)
        var restored = SessionStateEngine()
        restored.restore(SessionHistory.records(of: engine.snapshots.values))

        try restored.ingest(event(.activityStarted, after: 4, activity: "command"))

        let waiting = try XCTUnwrap(
            restored.rememberedWaitsAwaitingEvidence[id], "the questions are still to be answered for")
        XCTAssertEqual(waiting.dialogs, [])
        XCTAssertEqual(waiting.codexQuestions, ["first": start + 1])
        let evidence = SessionHistory.RememberedWaitEvidence(
            dialogs: [], newestInterruptionAt: nil, openCodexQuestions: ["first"])
        let row = try XCTUnwrap(
            restored.confirmRememberedWait(forSessionWithID: id, evidence: evidence),
            "the question the transcript confirmed")
        XCTAssertEqual(row.pendingCodexQuestions, ["first": start + 1])
    }

    /// An interruption after a restart cancels the questions the memory held, as it would have
    /// cancelled them before the restart: nothing is left for the transcript to confirm.
    func testAnInterruptionAfterARestartSpendsTheRememberedQuestions() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        engine.apply(.codexQuestionAsked(activityID: "first", at: start + 1), toSessionWithID: id)
        var restored = SessionStateEngine()
        restored.restore(SessionHistory.records(of: engine.snapshots.values))

        try restored.ingest(event(.turnInterrupted, after: 4))

        XCTAssertEqual(restored.rememberedWaitsAwaitingEvidence, [:])
    }

    func testTextClearsEarlierQuestionsInThatChatAndDoesNotClearALaterQuestion() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        let other = try engine.ingest(
            EventEnvelope(source: .codex, sessionID: "other", observedAt: start, kind: .turnStarted)
        ).id
        let older = TranscriptFact.codexQuestionAsked(activityID: "older", at: start + 1)
        engine.apply(older, toSessionWithID: id)
        engine.apply(older, toSessionWithID: other)
        try engine.ingest(event(.turnStarted, after: 2))
        XCTAssertTrue(engine.snapshots[id]?.attention == .needsPerson)
        engine.apply(.codexQuestionAsked(activityID: "newer", at: start + 4), toSessionWithID: id)
        engine.apply(.codexTextSubmitted(at: start + 3), toSessionWithID: id)
        engine.apply(older, toSessionWithID: id)
        XCTAssertEqual(engine.snapshots[id]?.pendingCodexQuestions, ["newer": start + 4])
        XCTAssertEqual(engine.snapshots[other]?.pendingCodexQuestions, ["older": start + 1])

        engine.apply(.codexTextSubmitted(at: start + 5), toSessionWithID: id)
        XCTAssertFalse(try XCTUnwrap(engine.snapshots[id]).attention == .needsPerson)
    }

    func testManualResetSurvivesRestartAndKeepsABlockingPermission() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        let asked = TranscriptFact.codexQuestionAsked(activityID: "prior", at: start + 1)
        engine.apply(asked, toSessionWithID: id)
        try engine.ingest(
            EventEnvelope(
                source: .codex, sessionID: "thread", observedAt: start + 2, kind: .userInputRequired,
                userInputRequestKind: .approval))

        let reset = try XCTUnwrap(engine.resetCodexQuestionBeacon(forSessionWithID: id, at: start + 3))
        XCTAssertNil(reset.pendingCodexQuestions)
        XCTAssertEqual(reset.phase, .waitingForUser)
        XCTAssertEqual(reset.unansweredDialogs.map(\.kind), [.approval])
        XCTAssertEqual(reset.lastObservedAt, start + 2)
        engine.apply(asked, toSessionWithID: id)
        XCTAssertNil(engine.snapshots[id]?.pendingCodexQuestions)

        var restored = SessionStateEngine()
        restored.restore(SessionHistory.records(of: engine.snapshots.values))
        XCTAssertTrue(restored.rememberedWaitsAwaitingEvidence[id]?.codexQuestions.isEmpty == true)

        engine.apply(.codexQuestionAsked(activityID: "fresh", at: start + 4), toSessionWithID: id)
        XCTAssertEqual(engine.snapshots[id]?.pendingCodexQuestions, ["fresh": start + 4])
    }

    func testQuestionAfterTextCanHaveTheSameTimestamp() throws {
        var engine = SessionStateEngine()
        let id = try engine.ingest(event(.turnStarted, after: 0)).id
        let records = """
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_before","delivery":"async","questions":[{"title":"Before"}]}}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"item_reply","content":[{"type":"text","text":"Continue."}]}}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_after","delivery":"async","questions":[{"title":"After"}]}}}
            """
        let increment = try TranscriptReader.read(
            increment: Data((records + "\n").utf8), source: .codex, observedAt: start + 2)
        for fact in increment.facts { engine.apply(fact, toSessionWithID: id) }
        engine.apply(.codexTextSubmitted(at: start + 1), toSessionWithID: id)
        let after = HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_after:0")
        XCTAssertEqual(engine.snapshots[id]?.pendingCodexQuestions, [after: start + 2])
    }

}
