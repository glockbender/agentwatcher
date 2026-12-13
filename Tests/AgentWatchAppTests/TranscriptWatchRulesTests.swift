import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// Where a watched transcript is read from and what one read found, asked of the core
/// (`TranscriptWatchCore`), against the Swift copy the watcher keeps for when it is silent
/// (`TranscriptWatcher.WatchRules`).
final class TranscriptWatchRulesTests: XCTestCase {
    private typealias Rules = TranscriptWatcher.WatchRules

    private let limit = UInt64(TranscriptReader.maximumIncrementByteCount)

    /// Which rows are read, as the app picked them: every phase of either agent, with and
    /// without an open Codex question or a kind of request, fresh and silent around the moment a
    /// wait offers its `×`. The rows cross whole, so a field the core does not hear shows here.
    func testTheRowsReadAreTheOnesTheAppRead() throws {
        let now = Date(timeIntervalSince1970: 1_788_574_197)
        let threshold = SessionFreshnessEvaluator.defaultDisconnectAfter
        var sessions: [SessionSnapshot] = []
        for phase in SessionPhase.allCases {
            for source in [AgentSource.claude, .codex] {
                for age in [0, threshold - 1, threshold, threshold * 3] {
                    for kind in [nil, UserInputRequestKind.approval] {
                        for asked in [false, true] {
                            var session = testSession(
                                index: sessions.count, source: source, phase: phase, userInputRequestKind: kind,
                                lastObservedAt: now - age)
                            if asked {
                                session.pendingCodexQuestions = ["question": now - age]
                            }
                            sessions.append(session)
                        }
                    }
                }
            }
        }
        let core = try XCTUnwrap(TranscriptWatchCore.watchable(sessions, now: now))
        let swift = TranscriptWatcher.WatchRules.watchableSessions(sessions, now: now)
        XCTAssertFalse(core.contains(nil), "every row here is one the core can read")
        XCTAssertEqual(zip(sessions, core).filter { $1 == true }.map(\.0.id), swift.map(\.id))
        XCTAssertFalse(swift.isEmpty)
        XCTAssertLessThan(swift.count, sessions.count)
    }

    func testTheSavedOffsetAndTheFirstReadStartAsTheAppHadThem() throws {
        let pairs: [(UInt64, UInt64)] = [
            (0, 0), (10, 9), (10, 10), (0, limit), (0, limit + 1), (7, limit + 7), (7, limit + 8),
            (UInt64.max, 0), (0, UInt64.max), (UInt64.max, UInt64.max),
        ]
        for (offset, end) in pairs {
            XCTAssertEqual(
                try XCTUnwrap(TranscriptWatchCore.resynchronizes(offset: offset, end: end)),
                Rules.resynchronizes(offset: offset, end: end), "\(offset)…\(end)")
        }
        for end in [0, 1, limit - 1, limit, limit + 1, UInt64.max] {
            XCTAssertEqual(
                try XCTUnwrap(TranscriptWatchCore.firstReadStart(end: end)), Rules.firstReadStart(end: end), "\(end)")
        }
        // The edges themselves, so that both sides agreeing on the wrong edge is caught.
        XCTAssertEqual(TranscriptWatchCore.resynchronizes(offset: 0, end: limit), false)
        XCTAssertEqual(TranscriptWatchCore.resynchronizes(offset: 0, end: limit + 1), true)
        XCTAssertEqual(TranscriptWatchCore.firstReadStart(end: limit + 1), 1)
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

    private static let codex = [
        #"call_cut"}}"#,
        """
        {"type":"response_item","timestamp":"2026-09-05T02:09:55Z",\
        "payload":{"type":"function_call","call_id":"call_old","name":"shell"}}
        """,
        """
        {"type":"response_item","timestamp":"2026-09-05T02:09:56Z",\
        "payload":{"type":"function_call_output","call_id":"call_old"}}
        """,
        """
        {"type":"response_item","timestamp":"2026-09-05T02:10:30Z",\
        "payload":{"type":"custom_tool_call_output","call_id":"call_new"}}
        """,
    ]

    /// Every way to cut the samples: from each line on, with the last line whole or half
    /// written, read as an ordinary read and as a first read from inside a record.
    func testEveryReadFindsWhatTheAppFound() throws {
        let observedAt = Date(timeIntervalSince1970: 1_788_574_300)
        let boundary = Date(timeIntervalSince1970: 1_788_574_210)
        for (source, lines) in [(AgentSource.claude, Self.claude), (.codex, Self.codex)] {
            for first in lines.indices {
                for halfWritten in [false, true] {
                    var text = lines[first...].joined(separator: "\n")
                    if !halfWritten { text += "\n" }
                    let data = Data(text.utf8)
                    let label = "\(source) from \(first), \(halfWritten ? "half written" : "whole")"
                    let ordinary = try XCTUnwrap(
                        TranscriptWatchCore.ordinary(data, offset: 40, source: source, observedAt: observedAt)
                    ).found()
                    XCTAssertEqual(
                        ordinary, try Rules.ordinary(data, offset: 40, source: source, observedAt: observedAt), label)
                    for start: UInt64 in [0, 40] {
                        let read = try XCTUnwrap(
                            TranscriptWatchCore.firstRead(data, start: start, source: source, boundary: boundary)
                        ).found()
                        XCTAssertEqual(
                            read, try Rules.firstRead(data, start: start, source: source, boundary: boundary),
                            "\(label), first from \(start)")
                    }
                }
            }
        }
        // What the samples hold, so that both sides reading nothing is caught.
        let all = Data((Self.claude.joined(separator: "\n") + "\n").utf8)
        let first = try XCTUnwrap(
            TranscriptWatchCore.firstRead(all, start: 40, source: .claude, boundary: boundary)
        ).found()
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
            TranscriptWatchCore.firstRead(data, start: 0, source: .codex, boundary: Date()),
        ] {
            XCTAssertThrowsError(try XCTUnwrap(found).found()) { error in
                XCTAssertEqual(
                    error as? TranscriptReadError, .incrementTooLarge(actualByteCount: data.count))
            }
        }
        XCTAssertThrowsError(try Rules.ordinary(data, offset: 0, source: .claude, observedAt: Date())) { error in
            XCTAssertEqual(error as? TranscriptReadError, .incrementTooLarge(actualByteCount: data.count))
        }
    }

    func testATailSaysAboutAWaitWhatTheAppHeard() throws {
        let label = HookCaptureRedactor.label(forRawIdentifier:)
        let dialogs = [
            AwaitedDialog(activityID: label("toolu_old"), kind: .approval),
            AwaitedDialog(activityID: label("toolu_new"), kind: .selection),
            AwaitedDialog(agentID: "agent-1", activityID: label("toolu_elsewhere")),
            AwaitedDialog(),
        ]
        // The undated line is dated at the start of the span a moment is held in, on both sides.
        let dated = Self.claude.dropFirst().filter { !$0.contains("toolu_undated") }
        let undated = [
            #"{"type":"user","interruptedMessageId":"old","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#
        ]
        // The last list holds two interruptions: the newer one counts.
        for lines in [
            Array(dated), Array(dated.prefix(2)), [], undated, Array(Self.claude.dropFirst()), undated + dated,
        ] {
            let tail = Data((lines.joined(separator: "\n") + "\n").utf8)
            let core = try XCTUnwrap(TranscriptWatchCore.tailWaitEvidence(tail, source: .claude, dialogs: dialogs))
            XCTAssertEqual(core, Rules.tailWaitEvidence(tail, source: .claude, dialogs: dialogs), "\(lines.count)")
        }
        let whole = Data((dated.joined(separator: "\n") + "\n").utf8)
        let evidence = try XCTUnwrap(TranscriptWatchCore.tailWaitEvidence(whole, source: .claude, dialogs: dialogs))
        XCTAssertNotNil(evidence?.dialogs.first?.callEndedAt)
        XCTAssertNotNil(evidence?.newestInterruptionAt)
        let tooLarge = Data(count: TranscriptReader.maximumIncrementByteCount + 1)
        XCTAssertEqual(TranscriptWatchCore.tailWaitEvidence(tooLarge, source: .claude, dialogs: dialogs), .some(nil))
        XCTAssertNil(Rules.tailWaitEvidence(tooLarge, source: .claude, dialogs: dialogs))
    }

    func testOpenCodexQuestionsAreReadAsTheAppReadThem() throws {
        let asked =
            #"{"type":"event_msg","timestamp":"2026-09-05T02:10:30Z","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_q","delivery":"async","questions":[{"title":"First"},{"title":"Second"}]}}}"#
        let tail = Data((asked + "\n").utf8)
        let core = try XCTUnwrap(TranscriptWatchCore.tailWaitEvidence(tail, source: .codex, dialogs: []))
        XCTAssertEqual(core, Rules.tailWaitEvidence(tail, source: .codex, dialogs: []))
        XCTAssertEqual(core?.openCodexQuestions.count, 2, "the sample asks two questions")
    }
}
