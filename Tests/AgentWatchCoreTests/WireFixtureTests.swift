import Foundation
import XCTest

@testable import AgentWatchCore

/// The Swift side of the files in `Fixtures/Wire`, which the Rust core in `native/core` reads
/// too.
///
/// While the core lives in two languages (ADR-0030) these files are what keeps the two from
/// drifting apart. This side runs on people's machines, so it is the reference: when this test
/// and the files disagree over a request, Rust is what gets fixed.
final class WireFixtureTests: XCTestCase {
    /// `labels.jsonl` was computed outside both implementations. A label the redactor spells
    /// differently is a transcript reader that silently correlates nothing.
    func testEveryIdentifierLandsOnTheLabelsTheVectorsSpell() throws {
        let vectors = try lines(of: "labels.jsonl").map { line in
            try JSONDecoder().decode(LabelVector.self, from: Data(line.utf8))
        }
        XCTAssertEqual(vectors.count, 5)

        for vector in vectors {
            let raw = String(reflecting: vector.raw)
            let fromTheHook = try HookCaptureRedactor.redact(
                declaredEvent: "Stop",
                payload: .object(["session_id": .string(vector.raw)])
            )
            let fromTheApp = try HookCaptureRedactor.redact(
                declaredEvent: fromTheHook.declaredEvent,
                payload: fromTheHook.payload
            )

            XCTAssertEqual(sessionID(in: fromTheHook.payload), .string(vector.acrossTheSocket), raw)
            XCTAssertEqual(HookCaptureRedactor.label(forRawIdentifier: vector.raw), vector.label, raw)
            XCTAssertEqual(sessionID(in: fromTheApp.payload), .string(vector.label), raw)
        }
    }

    /// `requests.jsonl` is what the Rust core writes. Each line must decode as the request
    /// built here from the same values, the payload going through this redactor rather than
    /// copied from the file: otherwise the labels, the counts of unknown fields and the
    /// redacted fields would never be compared. Compared as values, since the two encoders do
    /// not write the same bytes.
    func testEveryMessageTheRustCoreWritesDecodesAsTheRequestBuiltHere() throws {
        let messages = try lines(of: "requests.jsonl")
        let expected = try requestsTheRustCoreRecorded()
        XCTAssertEqual(messages.count, expected.count)

        for (index, (message, request)) in zip(messages, expected).enumerated() {
            XCTAssertEqual(
                try JSONDecoder().decode(HookIngressRequest.self, from: Data(message.utf8)),
                request,
                "line \(index + 1)"
            )
        }

        let reveal = try JSONDecoder().decode(
            HookIngressRequest.self,
            from: Data(try XCTUnwrap(messages.last).utf8)
        )
        XCTAssertTrue(LocalAgentWatchControl.isRevealExistingInstance(reveal))
        XCTAssertEqual(reveal, LocalAgentWatchControl.revealExistingInstanceRequest())
    }

    /// `readings.jsonl` holds requests the system decoder reads in its own way — a key written
    /// twice, an integer written with a fraction or an exponent — each with the request it
    /// reads as, or `null` for one refused. The lines are written by hand and the Rust core
    /// reads them too. Measured on macOS 27.2: a key written twice keeps its first value, at
    /// any depth, and only that value has to make sense; an integer field takes an integer it
    /// can hold and, below 2^53, a whole number written with a fraction or an exponent, and
    /// nothing else the file lists. A failure here means the decoder changed.
    func testEveryRequestWrittenInAnUnusualWayReadsAsTheFileSays() throws {
        let readings = try lines(of: "readings.jsonl").map { try decoded(Reading.self, $0) }

        XCTAssertEqual(readings.count, 40)
        for reading in readings {
            XCTAssertEqual(
                try? decoded(HookIngressRequest.self, reading.message),
                reading.readsAs,
                reading.name
            )
        }
    }

    /// Where the Rust core cannot follow. Measured on macOS 27.2: past 2^53 this decoder reads a
    /// whole number written with a fraction exactly, while the core has only the double its
    /// parser made and refuses one
    /// (`a_whole_number_past_two_to_the_fifty_third_written_with_a_fraction_is_refused`).
    func testAWholeNumberPastTwoToTheFiftyThirdWrittenWithAFractionReadsExactly() throws {
        for (written, version) in [
            ("9007199254740992.0", 9_007_199_254_740_992),
            ("9007199254740993.0", 9_007_199_254_740_993),
            ("-9007199254740993.0", -9_007_199_254_740_993),
        ] {
            let request = try decoded(
                HookIngressRequest.self,
                #"{"schemaVersion":\#(written),"source":"claude","declaredEvent":"Stop","payload":{}}"#
            )
            XCTAssertEqual(request.schemaVersion, version, written)
        }
    }

    private struct Reading: Decodable {
        let name: String
        let message: String
        let readsAs: HookIngressRequest?
    }

    /// The five requests of `the_messages_written_are_the_ones_recorded_for_the_swift_side` in
    /// `native/core/tests/wire.rs`, in its order and from its values.
    private func requestsTheRustCoreRecorded() throws -> [HookIngressRequest] {
        let full = HookIngressRequest(
            source: .claude,
            declaredEvent: "PreToolUse",
            payload: try redacted(
                "PreToolUse",
                #"""
                {"session_id": "5c1e0b7a-2d4f-4e8a-9b36-7f0a1c2d3e4f", "hook_event_name": "PreToolUse",
                 "tool_name": "Bash", "tool_use_id": "toolu_01CePmLevgH5XrWyBCgawVe9",
                 "tool_input": {"command": "cargo test", "run_in_background": true},
                 "cwd": "C:\\Users\\someone\\project", "permission_mode": "plan"}
                """#
            ),
            agentProcessID: 4242,
            clientKind: .cli,
            description: SessionDescription(
                title: "Port the core",
                projectName: "agentwatcher",
                gitBranch: "claude/rust-core"
            ),
            toolRunsInBackground: true,
            backgroundWork: [.shell],
            agentFolderLabel: "id_0123456789abcdef"
        )
        let background = HookIngressRequest(
            source: .claude,
            declaredEvent: "SessionStart",
            payload: try redacted(
                "SessionStart",
                #"""
                {"session_id": "b95a16c1-8449-41f9-8487-5b3e0ad5e052",
                 "forked_from_session_id": "ab007d7a-9ae2-4888-8b57-2920b3cc1bb9",
                 "source": "fork", "hook_event_name": "SessionStart"}
                """#
            ),
            agentProcessID: 77,
            clientKind: .background
        )
        let stop = HookIngressRequest(
            source: .codex,
            declaredEvent: "Stop",
            payload: try redacted(
                "Stop",
                #"""
                {"session_id": "019a0faa-5ddc-7903-814b-81816ff7adb8", "turn_id": "turn-7", "stop_hook_active": false,
                 "last_assistant_message": "done", "hook_event_name": "Stop", "permission_mode": "workspace-write",
                 "duration_ms": 2026, "model": "something"}
                """#
            ),
            clientKind: .desktop,
            backgroundWork: [.shell, .subagent, .monitor, .workflow, .other]
        )
        let headless = HookIngressRequest(
            source: .claude,
            declaredEvent: "UserPromptSubmit",
            payload: .object([:]),
            clientKind: .headless
        )
        return [full, background, stop, headless, LocalAgentWatchControl.revealExistingInstanceRequest()]
    }

    private func redacted(_ declaredEvent: String, _ payload: String) throws -> JSONValue {
        try HookCaptureRedactor.redact(
            declaredEvent: declaredEvent,
            payload: decoded(JSONValue.self, payload)
        ).payload
    }

    /// `cuts.jsonl` holds text cut at a character made of several code points: a flag, a letter
    /// with its accent written separately, a family joined by zero-width joiners. The rows are
    /// what this side makes of them, and the core's `sanitized_text` must cut the same way.
    func testEveryCutInTheFixtureKeepsWholeCharacters() throws {
        let cuts = try lines(of: "cuts.jsonl").map { try decoded(Cut.self, $0) }
        XCTAssertEqual(cuts.count, 5)
        for cut in cuts {
            XCTAssertEqual(HookIngressRequest.sanitizedText(cut.text, limit: cut.limit), cut.cutsTo, cut.name)
        }
    }

    private func decoded<Value: Decodable>(_ type: Value.Type, _ text: String) throws -> Value {
        try JSONDecoder().decode(type, from: Data(text.utf8))
    }

    private func sessionID(in payload: JSONValue) -> JSONValue? {
        guard case let .object(fields) = payload else {
            return nil
        }
        return fields["session_id"]
    }

    private func lines(of name: String) throws -> [String] {
        let url =
            URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures/Wire/\(name)")
        return try String(contentsOf: url, encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map(String.init)
    }
}

private struct LabelVector: Decodable {
    let raw: String
    let acrossTheSocket: String
    let label: String
}

private struct Cut: Decodable {
    let name: String
    let text: String
    let limit: Int
    let cutsTo: String
}
