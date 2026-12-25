import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// Where a watched transcript is read from and what one read found, as they come back from the
/// core (`TranscriptWatchCore`): the numbers, moments and errors that cross. The rules themselves
/// are the core's cases (`native/core/tests/transcript_watch.rs`).
final class TranscriptWatchRulesTests: XCTestCase {
    private let limit = UInt64(TranscriptReader.maximumIncrementByteCount)

    func testTheSavedOffsetAndTheFirstReadStartAreAnsweredAtTheirEdges() {
        let offsets: [(offset: UInt64, end: UInt64, resynchronizes: Bool)] = [
            (0, 0, false), (10, 9, true), (10, 10, false), (0, limit, false), (0, limit + 1, true),
            (7, limit + 7, false), (7, limit + 8, true), (UInt64.max, 0, true), (0, UInt64.max, true),
            (UInt64.max, UInt64.max, false),
        ]
        for (offset, end, resynchronizes) in offsets {
            XCTAssertEqual(
                TranscriptWatchCore.resynchronizes(offset: offset, end: end), resynchronizes, "\(offset)…\(end)")
        }
        let ends: [(end: UInt64, start: UInt64)] = [
            (0, 0), (1, 0), (limit - 1, 0), (limit, 0), (limit + 1, 1), (UInt64.max, UInt64.max - limit),
        ]
        for (end, start) in ends {
            XCTAssertEqual(TranscriptWatchCore.firstReadStart(end: end), start, "\(end)")
        }
    }

    private static let claude = [
        // The cut a first read starts inside of.
        #"ool_use_id":"toolu_cut"}]}}"#,
        """
        {"type":"assistant","timestamp":"2026-09-05T02:09:55Z","message":{"role":"assistant",\
        "content":[{"type":"tool_use","id":"toolu_old","name":"Bash","input":{}}]}}
        """,
        """
        {"type":"user","timestamp":"2026-09-05T02:09:56Z","message":{"role":"user","content":\
        [{"type":"tool_result","tool_use_id":"toolu_old"}]}}
        """,
        """
        {"type":"assistant","message":{"role":"assistant",\
        "content":[{"type":"tool_use","id":"toolu_undated","name":"Bash","input":{}}]}}
        """,
        """
        {"type":"user","timestamp":"2026-09-05T02:10:30Z","gitBranch":"main","message":{"role":"user","content":\
        [{"type":"tool_result","tool_use_id":"toolu_new","is_error":true}]}}
        """,
        """
        {"type":"user","interruptedMessageId":"message-1","timestamp":"2026-09-05T02:10:31Z","message":\
        {"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}
        """,
        // Exactly at the boundary of a first read: not after it.
        """
        {"type":"user","timestamp":"2026-09-05T02:10:10Z","message":{"role":"user","content":\
        [{"type":"tool_result","tool_use_id":"toolu_boundary"}]}}
        """,
        // Undated, and last: a read of it alone is dated by the read itself.
        """
        {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_undated"}]}}
        """,
    ]

    func testAReadFindsWhatTheSampleHolds() throws {
        let observedAt = Date(timeIntervalSince1970: 1_788_574_300)
        let boundary = Date(timeIntervalSince1970: 1_788_574_210)
        let all = Data((Self.claude.joined(separator: "\n") + "\n").utf8)
        let first = try XCTUnwrap(
            TranscriptWatchCore.firstRead(
                all, start: 40, source: .claude, boundary: boundary, opening: TranscriptSignals(gitBranch: "main"))
        ).found()
        XCTAssertEqual(first.signals.gitBranch, "main", "what the file's opening said stays")
        XCTAssertEqual(first.parsedFrom, Self.claude[0].utf8.count + 1)
        XCTAssertEqual(first.offset, 40 + UInt64(all.count))
        XCTAssertEqual(first.facts.count, 2, "the error and the interruption, after the boundary")
        let ordinary = try XCTUnwrap(
            TranscriptWatchCore.ordinary(all, offset: 40, source: .claude, observedAt: observedAt)
        ).found()
        XCTAssertEqual(ordinary.facts.count, 5, "every dated and undated fact")
        let undated = Data((Self.claude[Self.claude.count - 1] + "\n").utf8)
        let alone = try XCTUnwrap(
            TranscriptWatchCore.ordinary(undated, offset: 0, source: .claude, observedAt: observedAt)
        ).found()
        XCTAssertEqual(alone.newestRecordAt, observedAt, "a read of undated lines alone dates them")
    }

    func testBytesPastTheLimitAreRefusedAsTheReaderRefusesThem() throws {
        let data = Data(count: TranscriptReader.maximumIncrementByteCount + 1)
        for found in [
            TranscriptWatchCore.ordinary(data, offset: 0, source: .claude, observedAt: Date()),
            TranscriptWatchCore.firstRead(
                data, start: 0, source: .codex, boundary: Date(), opening: TranscriptSignals()),
        ] {
            XCTAssertThrowsError(try XCTUnwrap(found).found()) { error in
                XCTAssertEqual(
                    error as? TranscriptReadError, .incrementTooLarge(actualByteCount: data.count))
            }
        }
    }

    func testATailSaysWhichDialogsEndedAndWhenTheTurnWasInterrupted() throws {
        let label = HookCaptureRedactor.label(forRawIdentifier:)
        let dialogs = [
            AwaitedDialog(activityID: label("toolu_old"), kind: .approval),
            AwaitedDialog(agentID: "agent-1", activityID: label("toolu_elsewhere")),
        ]
        // The older interruption is undated: the newer one counts.
        let undated =
            #"{"type":"user","interruptedMessageId":"old","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#
        let tail = Data(([undated] + Self.claude.dropFirst()).map { $0 + "\n" }.joined().utf8)
        let evidence = try XCTUnwrap(
            TranscriptWatchCore.tailWaitEvidence(tail, source: .claude, dialogs: dialogs) ?? nil)
        XCTAssertEqual(evidence.dialogs.map(\.dialog), dialogs)
        XCTAssertEqual(evidence.dialogs.map(\.callEndedAt), [Date(timeIntervalSince1970: 1_788_574_196), nil])
        XCTAssertEqual(evidence.newestInterruptionAt, Date(timeIntervalSince1970: 1_788_574_231))
        XCTAssertEqual(evidence.openCodexQuestions, [])
        let tooLarge = Data(count: TranscriptReader.maximumIncrementByteCount + 1)
        XCTAssertEqual(TranscriptWatchCore.tailWaitEvidence(tooLarge, source: .claude, dialogs: dialogs), .some(nil))
    }

    func testATailSaysWhichCodexQuestionsAreOpen() throws {
        let asked =
            #"{"type":"event_msg","timestamp":"2026-09-05T02:10:30Z","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_q","delivery":"async","questions":[{"title":"First"},{"title":"Second"}]}}}"#
        let evidence = try XCTUnwrap(
            TranscriptWatchCore.tailWaitEvidence(Data((asked + "\n").utf8), source: .codex, dialogs: []) ?? nil)
        XCTAssertEqual(
            evidence.openCodexQuestions,
            Set([0, 1].map { HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_q:\($0)") }))
    }
}
