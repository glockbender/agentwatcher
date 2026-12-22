import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

/// The record shapes here are copied from real transcripts, reduced to the fields the reader
/// looks at. Inventing them would prove only that the reader agrees with the test's author.
final class TranscriptReaderTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 100_000)
    private let rawToolUseID = "toolu_01CePmLevgH5XrWyBCgawVe9"
    /// The `srvtoolu_` prefix is the whole reason advisor is here: it marks a tool that runs
    /// on Anthropic's side rather than in the client, so no hook fires for it.
    private let rawAdvisorID = "srvtoolu_01JUmUTCNnZSEzFXFAkQQASJ"

    private func read(_ lines: [String], source: AgentSource = .claude) throws -> TranscriptIncrement {
        let text = lines.joined(separator: "\n") + "\n"
        return try TranscriptReader.read(
            increment: XCTUnwrap(text.data(using: .utf8)),
            source: source,
            observedAt: now
        )
    }

    // MARK: - What the reader is for

    /// The ending that `PostToolUse` reports only when the call succeeded. In the measured
    /// case the call was refused, the hook stayed silent, and this line was the only record.
    func testAToolResultEndsTheCall() throws {
        let increment = try read([
            """
            {"type":"user","timestamp":"2026-09-05T02:09:56.557Z","message":{"role":"user","content":\
            [{"type":"tool_result","tool_use_id":"\(rawToolUseID)","is_error":true}]}}
            """
        ])

        XCTAssertEqual(
            toTheMillisecond(increment.facts),
            toTheMillisecond([
                .callFailed(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: rawToolUseID),
                    at: Date(timeIntervalSince1970: 1_788_574_196.557)
                )
            ])
        )
    }

    /// The only observation anywhere of a background command's real end. `status` is read as
    /// nothing more than "it is over": `killed` and `completed` both end the work.
    func testATaskNotificationEndsWorkThatOutlivedItsCall() throws {
        let increment = try read([
            """
            {"type":"user","promptSource":"system","origin":{"kind":"task-notification"},\
            "timestamp":"2026-09-05T02:09:56Z","message":{"role":"user","content":\
            "<task-notification>\\n<task-id>b9qwjr452</task-id>\\n\
            <tool-use-id>\(rawToolUseID)</tool-use-id>\\n<status>killed</status>\\n</task-notification>"}}
            """
        ])

        XCTAssertEqual(
            increment.facts,
            [rawToolUseID, "b9qwjr452"].map {
                .workEnded(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: $0),
                    at: Date(timeIntervalSince1970: 1_788_574_196)
                )
            }
        )
    }

    // MARK: - Advisor

    /// The start of an advisor call, and the one fact this reader produces that opens an
    /// activity rather than closing one. Nothing else has to: everything the widget shows as
    /// running was announced by a hook first.
    func testAnAdvisorCallStartsAnActivityNoHookAnnounced() throws {
        let increment = try read([
            """
            {"type":"assistant","timestamp":"2026-09-03T23:22:49.253Z","message":{"role":"assistant",\
            "content":[{"type":"server_tool_use","id":"\(rawAdvisorID)","name":"advisor","input":{}}]}}
            """
        ])

        XCTAssertEqual(
            toTheMillisecond(increment.facts),
            toTheMillisecond([
                .callStarted(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: rawAdvisorID),
                    kind: .advisor,
                    at: Date(timeIntervalSince1970: 1_788_477_769.253)
                )
            ])
        )
    }

    /// `advisor` is not the only tool that runs on Anthropic's side — a web search is written
    /// the same way. Counting those as advisor would put a lamp on work the widget has nothing
    /// to say about, and would name it wrongly besides.
    func testAnotherServerToolIsNotAnAdvisorCall() throws {
        let increment = try read([
            """
            {"type":"assistant","timestamp":"2026-09-03T23:22:49.253Z","message":{"role":"assistant",\
            "content":[{"type":"server_tool_use","id":"srvtoolu_websearch","name":"web_search","input":{}}]}}
            """
        ])

        XCTAssertEqual(increment.facts, [])
    }

    /// The end of an advisor call. Its record sits in `message.content` beside the
    /// `tool_result` above and names the call the same way, so this reader is the only place
    /// that can ever see it.
    func testAnAdvisorResultEndsTheCall() throws {
        let increment = try read([
            """
            {"type":"assistant","timestamp":"2026-09-03T23:24:17.096Z","message":{"role":"assistant",\
            "content":[{"type":"advisor_tool_result","tool_use_id":"\(rawAdvisorID)","content":{}}]}}
            """
        ])

        XCTAssertEqual(
            toTheMillisecond(increment.facts),
            toTheMillisecond([
                .callReturned(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: rawAdvisorID),
                    at: Date(timeIntervalSince1970: 1_788_477_857.096)
                )
            ])
        )
    }

    /// Measured with a control: an interrupted turn delivers no hook at all, while the same
    /// session delivered `Stop` twice for turns that ended normally.
    func testTheInterruptionMarkerEndsTheTurn() throws {
        let increment = try read([
            """
            {"type":"user","interruptedMessageId":"message-1","timestamp":"2026-09-05T02:05:53Z","message":{"role":"user","content":\
            [{"type":"text","text":"[Request interrupted by user]"}]}}
            """,
            """
            {"type":"user","interruptedMessageId":"message-2","timestamp":"2026-09-05T02:05:53Z","message":{"role":"user","content":\
            [{"type":"text","text":"[Request interrupted by user for tool use]"}]}}
            """,
        ])

        XCTAssertEqual(increment.facts.count, 2, "both wordings mean the turn is over")
        XCTAssertEqual(increment.facts.first, .turnInterrupted(at: Date(timeIntervalSince1970: 1_788_573_953)))
    }

    /// Codex pairs a call with its output by `call_id`, in two shapes. Measured on a live
    /// rollout file: 11 calls and 11 outputs, 3 and 3.
    func testCodexOutputsEndTheirCalls() throws {
        let increment = try read(
            [
                """
                {"type":"response_item","timestamp":"2026-09-05T02:09:56Z",\
                "payload":{"type":"custom_tool_call_output","call_id":"call_abc"}}
                """,
                """
                {"type":"response_item","timestamp":"2026-09-05T02:09:57Z",\
                "payload":{"type":"function_call_output","call_id":"call_def"}}
                """,
                """
                {"type":"response_item","timestamp":"2026-09-05T02:09:58Z",\
                "payload":{"type":"custom_tool_call","call_id":"call_ghi"}}
                """,
            ],
            source: .codex
        )

        XCTAssertEqual(
            increment.facts.map(\.endedActivityID),
            [
                HookCaptureRedactor.label(forRawIdentifier: "call_abc"),
                HookCaptureRedactor.label(forRawIdentifier: "call_def"),
            ],
            "a call opening is the hook's job; only its output ends anything here"
        )
    }

    /// A Codex shell command is not a tool call: it is an item inside `item_completed` with
    /// its own identifier. Measured against the app's event log, the `call_id` rule alone
    /// matched none of 56 shell calls, which is what sent me looking for this record.
    func testACodexShellCommandEndsThroughItsCompletedItem() throws {
        let increment = try read(
            [
                """
                {"type":"event_msg","timestamp":"2026-09-05T02:09:56Z","payload":{"type":"item_completed",                "item":{"type":"CommandExecution","id":"item_abc","client_id":"c"}}}
                """
            ],
            source: .codex
        )

        XCTAssertEqual(
            increment.facts,
            [
                .callReturned(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: "item_abc"),
                    at: Date(timeIntervalSince1970: 1_788_574_196)
                )
            ]
        )
    }

    func testCodexQuestionsAreAddressedByIndexIncludingFreeFormQuestions() throws {
        let asked = try completedCodexItem([
            "type": "AgentMessage", "id": "call_fixture", "phase": "final_answer", "delivery": "async",
            "content": [["type": "Text", "text": "This text need not contain a question."]],
            "questions": [
                ["title": "First", "options": ["One", "Two"]],
                ["title": "Second", "options": NSNull()],
            ],
        ])
        let first = HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_fixture:0")
        let second = HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_fixture:1")
        XCTAssertEqual(
            try read([asked], source: .codex).facts,
            [.codexQuestionAsked(activityID: first, at: now), .codexQuestionAsked(activityID: second, at: now)]
        )

        let reply = try codexReply([
            ["questionItemId": #"["request_user_input_async","call_fixture",1]"#, "question": "Second", "answer": "A"],
            ["questionItemId": #"["request_user_input_async","call_fixture",0]"#, "question": "First", "answer": "B"],
        ])
        let answered = try completedCodexItem([
            "type": "UserMessage", "id": "item_reply", "client_id": "client",
            "content": [["type": "text", "text": reply, "text_elements": []]],
        ])
        XCTAssertEqual(
            try read([answered], source: .codex).facts,
            [.codexQuestionAnswered(activityID: second, at: now), .codexQuestionAnswered(activityID: first, at: now)]
        )
    }

    func testOnlyEachAnsweredIndexIsReturnedOnceEvenWithMalformedNeighbours() throws {
        let invalid = [
            #"["request_user_input","call_fixture",0]"#,
            #"["request_user_input_async","",0]"#,
            #"["request_user_input_async","call_",0]"#,
            #"["request_user_input_async","call_fixture",-1]"#,
            #"["request_user_input_async","call_fixture",true]"#,
            #"["request_user_input_async","call_fixture",0.5]"#,
            #"["request_user_input_async","call_fixture","0"]"#,
            #"["request_user_input_async","call_fixture"]"#,
            #"["request_user_input_async","call_fixture",0,1]"#,
            "bad JSON",
        ]
        let valid = ["questionItemId": #"["request_user_input_async","call_fixture",2]"#, "answer": "A"]
        let entries = invalid.map { ["questionItemId": $0, "answer": "ignored"] }
        let envelope = try codexReply(
            entries + [["questionItemId": #"["request_user_input_async","call_fixture",1]"#]] + [valid, valid])
        let reply = try completedCodexItem([
            "type": "UserMessage", "id": "item_reply", "content": [["type": "text", "text": envelope]],
        ])
        let third = HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_fixture:2")
        XCTAssertEqual(try read([reply], source: .codex).facts, [.codexQuestionAnswered(activityID: third, at: now)])
    }

    func testOnlyUserTextCanResetTheQuestionBeaconWithoutAnExactAnswer() throws {
        let envelope = try codexReply([
            ["questionItemId": #"["request_user_input_async","call_fixture",0]"#, "answer": "A"]
        ])
        let content = [["type": "text", "text": envelope]]
        let questions = [["title": "Answer this?"]]
        let nonReplies: [[String: Any]] = [
            ["type": "AgentMessage", "id": "call_fixture", "delivery": "async", "content": content],
            ["type": "AgentMessage", "id": "call_fixture", "questions": questions, "content": content],
            ["type": "AgentMessage", "id": "call_fixture", "delivery": "async", "questions": [], "content": content],
            ["type": "UserMessage", "id": "item_empty", "content": [["type": "text", "text": " \n"]]],
            ["type": "UserMessage", "id": "item_image", "content": [["type": "image", "url": "example"]]],
        ]
        for item in nonReplies {
            let id = try XCTUnwrap(item["id"] as? String)
            XCTAssertEqual(
                try read([completedCodexItem(item)], source: .codex).facts,
                [.callReturned(activityID: HookCaptureRedactor.label(forRawIdentifier: id), at: now)])
        }
        let textItems: [[String: Any]] = [
            [
                "type": "UserMessage", "id": "item_reply", "client_id": "client",
                "content": [["type": "text", "text": String(repeating: "Continue. ", count: 10)]],
            ],
            [
                "type": "UserMessage", "id": "item_reply",
                "content": [["type": "text", "text": "Example:\n" + envelope]],
            ],
            [
                "type": "UserMessage", "id": "item_reply",
                "content": [["type": "text", "text": "    " + envelope]],
            ],
            [
                "type": "UserMessage", "id": "item_reply",
                "content": content + [["type": "text", "text": "quoted above"]],
            ],
        ]
        for item in textItems {
            XCTAssertEqual(
                try read([completedCodexItem(item)], source: .codex).facts,
                [.codexTextSubmitted(at: now)])
        }
        let ack =
            #"{"type":"response_item","payload":{"type":"function_call_output","call_id":"call_fixture","output":"Questions submitted"}}"#
        XCTAssertEqual(
            try read([ack], source: .codex).facts,
            [.callReturned(activityID: HookCaptureRedactor.label(forRawIdentifier: "call_fixture"), at: now)])
    }

    private func completedCodexItem(_ item: [String: Any]) throws -> String {
        let event: [String: Any] = ["type": "event_msg", "payload": ["type": "item_completed", "item": item]]
        return String(decoding: try JSONSerialization.data(withJSONObject: event), as: UTF8.self)
    }

    private func codexReply(_ entries: [[String: String]]) throws -> String {
        let json = String(decoding: try JSONSerialization.data(withJSONObject: entries), as: UTF8.self)
        return "<send_user_message_question_reply>\n" + json + "\n</send_user_message_question_reply>\n"
    }

    // MARK: - Reading a file that is being written

    func testAHalfWrittenLastLineIsLeftForTheNextRead() throws {
        let complete = """
            {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"\(rawToolUseID)"}]}}

            """
        let fragment = "{\"type\":\"user\",\"mess"
        let data = try XCTUnwrap((complete + fragment).data(using: .utf8))

        let increment = try TranscriptReader.read(increment: data, source: .claude, observedAt: now)

        XCTAssertEqual(increment.facts.count, 1)
        XCTAssertEqual(
            increment.consumedByteCount,
            complete.utf8.count,
            "the fragment is the same line arriving later, not a line to skip"
        )
    }

    /// The format is undocumented and has changed before. One unfamiliar line must not take
    /// the whole session's monitoring down, and it must not be read again forever either.
    func testAnUnreadableLineIsSkippedButStillConsumed() throws {
        let increment = try read([
            "not json at all",
            """
            {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"\(rawToolUseID)"}]}}
            """,
        ])

        XCTAssertEqual(increment.facts.count, 1)
        XCTAssertGreaterThan(increment.consumedByteCount, 0)
    }

    func testAnEmptyLineStillMovesTheOffset() throws {
        let data = try XCTUnwrap("\n\n\n".data(using: .utf8))

        let increment = try TranscriptReader.read(increment: data, source: .claude, observedAt: now)

        XCTAssertTrue(increment.facts.isEmpty)
        XCTAssertEqual(increment.consumedByteCount, 3, "or the same bytes are re-read on every tick")
    }

    /// Normal growth between reads is 25–50 KB. Anything at this scale means the offset is
    /// wrong, and parsing megabytes to discover that would block the main thread for nothing.
    func testAnImplausiblyLargeIncrementIsRefusedRatherThanParsed() throws {
        let data = Data(repeating: UInt8(ascii: "\n"), count: TranscriptReader.maximumIncrementByteCount + 1)

        XCTAssertThrowsError(try TranscriptReader.read(increment: data, source: .claude, observedAt: now)) { error in
            XCTAssertEqual(
                error as? TranscriptReadError,
                .incrementTooLarge(actualByteCount: TranscriptReader.maximumIncrementByteCount + 1)
            )
        }
    }

    func testARecordWithNoTimestampIsDatedByTheRead() throws {
        let increment = try read([
            """
            {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"\(rawToolUseID)"}]}}
            """
        ])

        XCTAssertEqual(
            increment.facts.first, .callReturned(activityID: increment.facts.first!.endedActivityID!, at: now))
    }

    /// Most of a transcript is prompts, command output and file contents. The reader walks
    /// past all of it by shape, and this is the check that it keeps doing so.
    func testRecordsTheReaderHasNoBusinessWithProduceNothing() throws {
        let increment = try read([
            #"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"a long answer"}]}}"#,
            #"{"type":"ai-title","aiTitle":"Something the model named the session","sessionId":"s"}"#,
            #"{"type":"file-history-snapshot","messageId":"m"}"#,
            #"{"type":"system","subtype":"turn_duration","stopReason":""}"#,
        ])

        XCTAssertTrue(increment.facts.isEmpty)
        XCTAssertGreaterThan(increment.consumedByteCount, 0)
    }

    // MARK: - What a session says about itself

    /// The one signal both agents write, which is what lets it be the same line in either row.
    func testClaudeNamesItsModelOnEveryAssistantRecord() throws {
        let increment = try read([
            """
            {"type":"assistant","timestamp":"2026-09-05T02:09:56.557Z","message":{"role":"assistant",\
            "model":"claude-opus-5","content":[{"type":"text","text":"an answer"}]}}
            """
        ])

        XCTAssertEqual(increment.signals.modelName, "claude-opus-5")
        XCTAssertTrue(increment.facts.isEmpty, "naming a model is not something happening")
    }

    func testClaudeUsesTheLatestMainThreadInputAndBothCacheCounts() throws {
        let increment = try read([
            #"{"type":"assistant","message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":800000}}}"#,
            """
            {"type":"assistant","requestedModel":"claude-sonnet-4-6[1m]","isSidechain":false,
            "message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":2,
            "cache_read_input_tokens":332169,"cache_creation_input_tokens":640,"output_tokens":439}}}
            """.replacingOccurrences(of: "\n", with: ""),
            #"{"type":"assistant","isSidechain":true,"message":{"model":"child","usage":{"input_tokens":1}}}"#,
            #"{"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0}}}"#,
            #"{"type":"user","message":{"usage":{"input_tokens":200000}}}"#,
        ])

        XCTAssertEqual(increment.signals.modelName, "claude-sonnet-4-6")
        XCTAssertEqual(increment.signals.contextInputTokens, 332_811)
        XCTAssertNil(increment.signals.contextWindowTokens)
    }

    func testClaudeAcceptsZeroFreshInputWithCachedTokens() throws {
        let increment = try read([
            #"{"type":"assistant","message":{"usage":{"input_tokens":0,"cache_read_input_tokens":10}}}"#
        ])

        XCTAssertEqual(increment.signals.contextInputTokens, 10)
    }

    func testClaudeRejectsInvalidOrExcessiveTokenCounts() throws {
        for usage in [
            #"{"cache_read_input_tokens":100}"#,
            #"{"input_tokens":true}"#,
            #"{"input_tokens":-5}"#,
            #"{"input_tokens":1.5}"#,
            #"{"input_tokens":1e30}"#,
            #"{"input_tokens":100,"cache_read_input_tokens":"10"}"#,
            #"{"input_tokens":100000000,"cache_creation_input_tokens":1}"#,
        ] {
            let increment = try read([
                #"{"type":"assistant","message":{"usage":\#(usage)}}"#
            ])
            XCTAssertNil(increment.signals.contextInputTokens, usage)
        }
    }

    func testCodexNamesItsModelAndEffortOnEveryTurn() throws {
        let increment = try read(
            [
                """
                {"type":"turn_context","timestamp":"2026-09-05T02:09:56.557Z","payload":{"turn_id":"t",\
                "cwd":"/somewhere","model":"gpt-5.6-terra","effort":"high","approval_policy":"never"}}
                """
            ],
            source: .codex
        )

        XCTAssertEqual(increment.signals.modelName, "gpt-5.6-terra")
        XCTAssertEqual(increment.signals.reasoningEffort, "high")
    }

    /// The record carries two counts and only one of them is a context size. `total` sums
    /// every turn of the session — measured at 3.6 million against a window of 258 400, which
    /// would have been shown as 1398% — while `last` is what the model was actually holding.
    func testTheContextSizeIsTheTurnsOwnCountAndNotTheRunningTotal() throws {
        let increment = try read(
            [
                """
                {"type":"event_msg","timestamp":"2026-09-05T02:09:56.557Z","payload":{"type":"token_count",\
                "info":{"total_token_usage":{"input_tokens":3612721,"total_tokens":3700000},\
                "last_token_usage":{"input_tokens":124247,"cached_input_tokens":120000},\
                "model_context_window":258400}}}
                """
            ],
            source: .codex
        )

        XCTAssertEqual(increment.signals.contextInputTokens, 124_247)
        XCTAssertEqual(increment.signals.contextWindowTokens, 258_400)
    }

    /// A transcript is a file on disk that anything can write to, and these numbers reach a
    /// row where they decide its width.
    func testACountNoContextCouldHoldIsNotACount() throws {
        let increment = try read(
            [
                """
                {"type":"event_msg","payload":{"type":"token_count","info":{\
                "last_token_usage":{"input_tokens":1e30},"model_context_window":-5}}}
                """
            ],
            source: .codex
        )

        XCTAssertNil(increment.signals.contextInputTokens)
        XCTAssertNil(increment.signals.contextWindowTokens)
    }

    /// A count below one token is no count. The whole part of anything else is the count, so
    /// 0.5 used to come out as zero tokens: a context size no model has.
    func testACountOfLessThanOneTokenIsNotACount() throws {
        let cases: [(input: String, window: String, expected: (input: Int?, window: Int?))] = [
            ("0.5", "0.999", (nil, nil)),
            ("0", "1e-9", (nil, nil)),
            ("1", "1.999", (1, 1)),
            ("124247.8", "258400", (124_247, 258_400)),
        ]
        for (input, window, expected) in cases {
            let signals = try read(
                [
                    """
                    {"type":"event_msg","payload":{"type":"token_count","info":{\
                    "last_token_usage":{"input_tokens":\(input)},"model_context_window":\(window)}}}
                    """
                ],
                source: .codex
            ).signals

            XCTAssertEqual(signals.contextInputTokens, expected.input, "\(input)")
            XCTAssertEqual(signals.contextWindowTokens, expected.window, "\(window)")
        }
    }

    // MARK: - The opening record

    /// Stated once at the top of the file and never repeated, which is why no amount of
    /// tailing will ever find it.
    func testTheOpeningRecordSaysTheBranchAndWhoseThreadItIs() throws {
        let head = try opening(
            """
            {"type":"session_meta","timestamp":"2026-09-03T20:38:04.750Z","payload":{"session_id":"s",\
            "cwd":"/somewhere","thread_source":"subagent","agent_nickname":"Darwin",\
            "git":{"branch":"survey-foundation","commit_hash":"abc"}}}
            """
        )

        XCTAssertEqual(head.gitBranch, "survey-foundation")
        XCTAssertEqual(head.threadKind, .subagent)
        XCTAssertEqual(head.threadNickname, "Darwin")
    }

    func testAPersonsOwnThreadSaysSoAndAReviewThreadSaysThat() throws {
        XCTAssertEqual(
            try opening(#"{"type":"session_meta","payload":{"thread_source":"user"}}"#).threadKind,
            .user
        )
        XCTAssertEqual(
            try opening(#"{"type":"session_meta","payload":{"thread_source":"guardian_review"}}"#).threadKind,
            .review
        )
    }

    /// The vocabulary is undocumented and will grow. Rounding an unfamiliar kind to the
    /// nearest one this app knows would state something nobody said.
    func testAnUnfamiliarThreadKindIsNotGuessedAt() throws {
        XCTAssertNil(try opening(#"{"type":"session_meta","payload":{"thread_source":"something_new"}}"#).threadKind)
    }

    /// Claude's branch reaches the app through the hook sender, which reads the same records.
    /// Reading it here as well would put two writers on one field.
    func testAClaudeOpeningIsLeftToTheHookSender() throws {
        let head = TranscriptReader.readOpening(
            try XCTUnwrap(#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"#.data(using: .utf8)),
            source: .claude
        )

        XCTAssertTrue(head.isEmpty)
    }

    /// The case above hands over a record with no newline after it, and a record cut short says
    /// nothing in a transcript of either agent. Here the record is whole.
    func testAClaudeOpeningWithAWholeRecordIsStillLeftToTheHookSender() throws {
        let head = Data((#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"# + "\n").utf8)

        XCTAssertTrue(TranscriptReader.readOpening(head, source: .claude).isEmpty)
        XCTAssertEqual(TranscriptReader.readOpening(head, source: .codex).gitBranch, "main")
    }

    /// A head that says nothing costs these values and nothing else. The lifecycle facts come
    /// from the other end of the file, and they are why the reader exists at all.
    func testAnOpeningWithNoRecordOfItsOwnIsSimplyEmpty() throws {
        XCTAssertTrue(try opening(#"{"type":"turn_context","payload":{"model":"gpt-5.6-terra"}}"#).isEmpty)
        XCTAssertTrue(TranscriptReader.readOpening(Data(), source: .codex).isEmpty)
    }

    private func opening(_ line: String) throws -> TranscriptSignals {
        TranscriptReader.readOpening(try XCTUnwrap("\(line)\n".data(using: .utf8)), source: .codex)
    }

    // MARK: - Rules the other cases leave open

    /// The largest increment is still read. Only one byte more is refused.
    func testAnIncrementOfExactlyTheLargestSizeIsRead() throws {
        var data = Data(repeating: UInt8(ascii: " "), count: TranscriptReader.maximumIncrementByteCount - 1)
        data.append(UInt8(ascii: "\n"))

        let increment = try TranscriptReader.read(increment: data, source: .claude, observedAt: now)

        XCTAssertEqual(increment.consumedByteCount, TranscriptReader.maximumIncrementByteCount)
    }

    /// The newest record is the latest by its own timestamp, wherever in the increment it stands.
    func testTheNewestRecordIsTheLatestOneAndNotTheLast() throws {
        let increment = try read([
            #"{"timestamp":"2026-09-05T02:09:57Z"}"#,
            #"{"timestamp":"2026-09-05T02:09:56Z"}"#,
            #"{"type":"user"}"#,
        ])

        XCTAssertEqual(increment.newestRecordAt, Date(timeIntervalSince1970: 1_788_574_197))
    }

    /// A result ends a call only in the record of the side that writes results: a tool's in a
    /// person's, the advisor's in the assistant's. The same part in the other side's record is
    /// a quotation, and so is an advisor call in a person's.
    func testACallOrAResultInTheOtherSidesRecordIsAQuotation() throws {
        let quotedToolResult =
            #"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_result","tool_use_id":""#
            + rawToolUseID + #""}]}}"#
        let quotedAdvisorResult =
            #"{"type":"user","message":{"role":"user","content":[{"type":"advisor_tool_result","tool_use_id":""#
            + rawAdvisorID + #"","content":{}}]}}"#
        let quotedAdvisorCall =
            #"{"type":"user","message":{"role":"user","content":[{"type":"server_tool_use","id":""#
            + rawAdvisorID + #"","name":"advisor","input":{}}]}}"#

        for line in [quotedToolResult, quotedAdvisorResult, quotedAdvisorCall] {
            XCTAssertEqual(try read([line]).facts, [], line)
        }
    }

    /// A question with an empty title asks nothing, like one with none, and the questions
    /// beside it keep their places.
    func testACodexQuestionWithAnEmptyTitleAsksNothing() throws {
        let asked = try completedCodexItem([
            "type": "AgentMessage", "id": "call_fixture", "delivery": "async",
            "questions": [["title": ""], ["title": "Second"], ["options": ["One"]]],
        ])

        XCTAssertEqual(
            try read([asked], source: .codex).facts,
            [
                .codexQuestionAsked(
                    activityID: HookCaptureRedactor.label(forRawIdentifier: "request_user_input_async:call_fixture:1"),
                    at: now)
            ]
        )
    }

    /// A reply whose answers cannot be read answers nothing. It is still a reply: not text a
    /// person typed, and not a call that returned.
    func testACodexReplyThatCannotBeReadAnswersNothingAndIsNotText() throws {
        for answers in ["not json", #"{"questionItemId":"x"}"#, ""] {
            let envelope =
                "<send_user_message_question_reply>\n\(answers)\n</send_user_message_question_reply>\n"
            let reply = try completedCodexItem([
                "type": "UserMessage", "id": "item_reply",
                "content": [["type": "text", "text": envelope]],
            ])

            XCTAssertEqual(try read([reply], source: .codex).facts, [], answers.debugDescription)
        }
    }

    /// Only the first eight records of a file are looked through for the one that opens it.
    func testAnOpeningRecordPastTheFirstEightIsNotLookedFor() {
        func openingAfter(_ others: Int) -> String? {
            var lines = Array(repeating: #"{"type":"turn_context","payload":{}}"#, count: others)
            lines.append(#"{"type":"session_meta","payload":{"git":{"branch":"main"}}}"#)
            let head = lines.joined(separator: "\n") + "\n"
            return TranscriptReader.readOpening(Data(head.utf8), source: .codex).gitBranch
        }

        XCTAssertEqual(openingAfter(7), "main")
        XCTAssertNil(openingAfter(8))
    }

    /// A context of nothing is not a context, and `null` stands for a count only where the
    /// count is one of the cache's.
    func testClaudeRejectsAContextOfNothingAndANullForFreshInput() throws {
        for usage in [
            #"{"input_tokens":0}"#,
            #"{"input_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":null}"#,
            #"{"input_tokens":null,"cache_read_input_tokens":100}"#,
        ] {
            let line = #"{"type":"assistant","message":{"usage":"# + usage + "}}"
            XCTAssertNil(try read([line]).signals.contextInputTokens, usage)
        }
    }

    /// A turn the provider refused ends with no hook: only its last record says so.
    func testACodexTurnThatEndsWithAnErrorSaysSo() throws {
        func ended(_ error: String) throws -> [TranscriptFact] {
            try read(
                [#"{"type":"event_msg","payload":{"type":"task_complete","error":\#(error)}}"#], source: .codex
            ).facts
        }

        XCTAssertEqual(
            try ended(#"{"message":"text","codex_error_info":"usage_limit_exceeded"}"#), [.turnRateLimited(at: now)])
        XCTAssertEqual(
            try ended(#"{"message":"text","codex_error_info":"server_overloaded"}"#), [.turnFailed(at: now)])
        XCTAssertEqual(try ended(#"{"message":"text"}"#), [.turnFailed(at: now)])
        XCTAssertEqual(try ended("null"), [], "a turn that ended well has a hook")
    }

    /// A name says something and is short: 64 characters at most.
    func testANameIsNeitherEmptyNorLongerThanSixtyFourCharacters() throws {
        func named(_ model: String) throws -> String? {
            let line = String(
                decoding: try JSONSerialization.data(
                    withJSONObject: ["type": "assistant", "message": ["model": model]]),
                as: UTF8.self)
            return try read([line]).signals.modelName
        }

        XCTAssertEqual(try named(String(repeating: "m", count: 64)), String(repeating: "m", count: 64))
        XCTAssertNil(try named(String(repeating: "m", count: 65)))
        XCTAssertNil(try named(""))
    }
}

extension TranscriptFact {
    /// The activity a fact ends, for tests that care which one rather than which case.
    fileprivate var endedActivityID: String? {
        switch self {
        case let .callReturned(id, _), let .callFailed(id, _), let .workEnded(id, _): id
        case .callStarted, .turnInterrupted, .turnRateLimited, .turnFailed, .codexQuestionAsked, .codexQuestionAnswered,
            .codexTextSubmitted:
            nil
        }
    }
}

/// Facts with their dates to the millisecond, the precision a transcript writes. The core hands
/// a moment back as the double not later than it (`file_seconds`), which can be a step below the
/// double `Date(timeIntervalSince1970:)` rounds the same moment to.
private func toTheMillisecond(_ facts: [TranscriptFact]) -> [TranscriptFact] {
    facts.map { fact in
        let at = Date(timeIntervalSince1970: (fact.at.timeIntervalSince1970 * 1_000).rounded() / 1_000)
        switch fact {
        case let .callReturned(id, _): return .callReturned(activityID: id, at: at)
        case let .callFailed(id, _): return .callFailed(activityID: id, at: at)
        case let .workEnded(id, _): return .workEnded(activityID: id, at: at)
        case let .callStarted(id, kind, _): return .callStarted(activityID: id, kind: kind, at: at)
        case let .codexQuestionAsked(id, _): return .codexQuestionAsked(activityID: id, at: at)
        case let .codexQuestionAnswered(id, _): return .codexQuestionAnswered(activityID: id, at: at)
        case .codexTextSubmitted: return .codexTextSubmitted(at: at)
        case .turnInterrupted: return .turnInterrupted(at: at)
        case .turnRateLimited: return .turnRateLimited(at: at)
        case .turnFailed: return .turnFailed(at: at)
        }
    }
}
