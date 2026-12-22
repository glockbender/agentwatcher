import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore

/// Which remembered Codex questions are still open after a restart, read back through the core
/// block by block (`CodexRecoveryCore`), against the Swift copy that reads when it is silent.
/// The files are the core's own cases (`tests/codex_recovery.rs`) and an empty file, kept in
/// memory.
final class CodexRecoveryRulesTests: XCTestCase {
    private let block = SessionDescriptionResolver.transcriptTailByteCount
    private let maximum = TranscriptReader.maximumIncrementByteCount

    private static let opening =
        #"{"type":"session_meta","timestamp":"2026-09-05T00:00:00.000Z","payload":{"session_id":"s","thread_source":"subagent","agent_nickname":"Darwin","git":{"branch":"survey-foundation"}}}"#
    private static let text =
        #"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"item_reply","content":[{"type":"text","text":"Continue."}]}}}"#

    private func label(_ call: String, _ index: Int) -> String {
        HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:\(call):\(index)")
    }

    private func asked(_ call: String) -> String {
        #"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"\#(call)","delivery":"async","questions":[{"title":"First"},{"title":"Second"}]}}}"#
    }

    private func ended(_ error: String) -> String {
        #"{"type":"event_msg","payload":{"type":"task_complete","error":{"codex_error_info":"\#(error)"}}}"#
    }

    private func reply(_ call: String, _ index: Int) throws -> String {
        let id = #"["request_user_input_async","\#(call)",\#(index)]"#
        let json = try JSONSerialization.data(withJSONObject: [["questionItemId": id, "answer": "ok"]])
        let block = [
            "type": "text",
            "text": "<send_user_message_question_reply>\n" + String(decoding: json, as: UTF8.self)
                + "\n</send_user_message_question_reply>\n",
        ]
        let item: [String: Any] = ["type": "UserMessage", "id": "item_reply", "content": [block]]
        let record: [String: Any] = ["type": "event_msg", "payload": ["type": "item_completed", "item": item]]
        return String(decoding: try JSONSerialization.data(withJSONObject: record), as: UTF8.self)
    }

    /// One record of `count` bytes the reader ignores, its newline included.
    private func padding(_ count: Int) -> String {
        let frame = #"{"type":"padding","body":""}"#.utf8.count + 1
        return #"{"type":"padding","body":""# + String(repeating: "x", count: count - frame) + #""}"#
    }

    private func file(_ lines: [String]) -> Data {
        Data(lines.map { $0 + "\n" }.joined().utf8)
    }

    private struct Case {
        let name: String
        let file: Data
        let questions: Set<String>
    }

    private func cases() throws -> [Case] {
        let first = label("call_saved", 0)
        let second = label("call_saved", 1)
        var cut = file([Self.opening, asked("call_saved"), try reply("call_saved", 1), padding(330_000)])
        cut.append(Data(try reply("call_saved", 0).utf8.prefix(15)))
        var noLine = Data(asked("call_saved").utf8)
        noLine.append(Data(padding(block).utf8))
        var fromBeginning = Data([0x0A])
        fromBeginning.append(file([padding(maximum)]))
        return [
            Case(name: "beyond the tail, a line still written", file: cut, questions: [first, second, "absent"]),
            Case(
                name: "a text closes the older questions",
                file: file([Self.opening, asked("call_old"), Self.text, asked("call_new")]),
                questions: [label("call_old", 0), label("call_new", 0)]),
            Case(
                name: "a failed turn closes its questions",
                file: file([Self.opening, asked("call_saved"), ended("server_overloaded")]), questions: [first]),
            Case(
                name: "a usage limit leaves them open",
                file: file([Self.opening, asked("call_saved"), ended("usage_limit_exceeded")]), questions: [first]),
            Case(
                name: "the newest record decides",
                file: file([asked("call_saved"), try reply("call_saved", 1)]), questions: [first, second]),
            Case(
                name: "no question", file: file([asked("call_saved"), padding(block * 2)]), questions: []),
            Case(name: "no complete line", file: noLine, questions: [first]),
            Case(
                name: "a block from inside a record",
                file: file([asked("call_saved"), padding(block - 50)]), questions: [first]),
            Case(
                name: "a long record doubles the block",
                file: file([asked("call_saved"), padding(block * 2), padding(block * 3)]), questions: [first]),
            Case(
                name: "a record past the reader's limit",
                file: file([asked("call_saved"), padding(maximum + block)]), questions: [first]),
            Case(name: "a block from the beginning past the limit", file: fromBeginning, questions: ["a"]),
            Case(name: "an empty file", file: Data(), questions: [first]),
        ]
    }

    /// Every read asked for, in order.
    private final class Reads {
        var asked: [[Int]] = []
    }

    private func bytes(of file: Data, reads: Reads = Reads()) -> (UInt64, Int) throws -> Data {
        { start, count in
            reads.asked.append([Int(start), count])
            let from = Int(start)
            guard from + count <= file.count else { throw CocoaError(.fileReadCorruptFile) }
            return file.subdata(in: from..<from + count)
        }
    }

    func testEveryReadBackFindsWhatTheAppFound() throws {
        for example in try cases() {
            let end = UInt64(example.file.count)
            let (coreReads, swiftReads) = (Reads(), Reads())
            let core = try XCTUnwrap(
                CodexQuestionRecovery.asked(
                    through: end, questions: example.questions, bytes: bytes(of: example.file, reads: coreReads)),
                example.name)
            let swift = try CodexQuestionRecovery.unanswered(
                through: end, questions: example.questions, bytes: bytes(of: example.file, reads: swiftReads))
            XCTAssertEqual(core.open, swift.open, example.name)
            XCTAssertEqual(core.offset, swift.offset, example.name)
            // The same blocks in the same order: how far back a restart reads is part of the rule.
            XCTAssertEqual(coreReads.asked, swiftReads.asked, example.name)
        }
    }

    /// What the cases find, so that both sides finding nothing is caught.
    func testTheCasesFindWhatTheCoreSays() throws {
        let found = Dictionary(
            uniqueKeysWithValues: try cases().map { example in
                (
                    example.name,
                    try CodexQuestionRecovery.read(
                        through: UInt64(example.file.count), questions: example.questions,
                        bytes: bytes(of: example.file))
                )
            })
        XCTAssertEqual(found["beyond the tail, a line still written"]?.open, [label("call_saved", 0)])
        XCTAssertEqual(found["a text closes the older questions"]?.open, [label("call_new", 0)])
        XCTAssertEqual(found["a failed turn closes its questions"]?.open, [])
        XCTAssertEqual(found["a usage limit leaves them open"]?.open, [label("call_saved", 0)])
        XCTAssertEqual(found["the newest record decides"]?.open, [label("call_saved", 0)])
        XCTAssertEqual(found["no complete line"]?.offset, 0)
        XCTAssertEqual(found["a long record doubles the block"]?.open, [label("call_saved", 0)])
        XCTAssertEqual(found["a record past the reader's limit"]?.open, [])
        XCTAssertEqual(found["a block from inside a record"]?.open, [label("call_saved", 0)])
        XCTAssertEqual(found["a block from the beginning past the limit"]?.open, [])
        XCTAssertEqual(found["no question"]?.open, [])
        XCTAssertEqual(found["an empty file"]?.offset, 0)
    }

    /// A read that comes back short fails, rather than reading what is there: on both paths,
    /// before the core would see the bytes.
    func testAShortReadFails() throws {
        let file = file([asked("call_saved")])
        let short: (UInt64, Int) throws -> Data = { _, count in Data(count: count - 1) }
        XCTAssertThrowsError(
            try CodexQuestionRecovery.asked(through: UInt64(file.count), questions: ["a"], bytes: short))
        XCTAssertThrowsError(
            try CodexQuestionRecovery.unanswered(through: UInt64(file.count), questions: ["a"], bytes: short))
    }
}
