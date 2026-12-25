import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchLookup

final class CodexProfileUsageTests: XCTestCase {
    private let id = "12f5d82b-d8fb-48f9-9326-44b856929fbe"

    private func line(
        percent: Int, at time: String, bucket: String = "codex", minutes: Int = 300,
        tokens: Int = 25, reset: Double = 2_000_000_000
    ) throws -> Data {
        let limits: [String: Any] = [
            "limit_id": bucket, "secondary": ["window_minutes": minutes, "used_percent": percent, "resets_at": reset],
        ]
        let payload: [String: Any] = [
            "type": "token_count", "rate_limits": limits,
            "info": ["total_token_usage": ["total_tokens": tokens]],
        ]
        var data = try JSONSerialization.data(withJSONObject: [
            "type": "event_msg", "timestamp": time, "payload": payload,
        ])
        data.append(10)
        return data
    }

    func testNewestDatedStandardWindowIsUsedEvenWithOutOfOrderAndPartialRecords() throws {
        var data = Data("incomplete head\n".utf8)
        data += try line(percent: 35, at: "2026-11-01T12:00:02.125Z")
        data += try line(percent: 15, at: "2026-11-01T12:00:01Z")
        data += try line(percent: 90, at: "2026-11-01T12:00:03Z", bucket: "other-model")
        data += try line(percent: 50, at: "2026-11-01T12:00:04Z", minutes: 60)
        data += try line(percent: 201, at: "2026-11-01T12:00:05Z")
        data += try line(percent: 90, at: "yesterday")
        let reading = try XCTUnwrap(CodexProfileUsage.latest(inTail: data, sessionLabel: "chat"))
        XCTAssertEqual(
            reading.limits.fiveHour, .init(usedPercentage: 35, resetsAt: Date(timeIntervalSince1970: 2_000_000_000)))
        XCTAssertNil(reading.limits.sevenDay)
        XCTAssertEqual(reading.chatTokens, 25)
    }

    // The Swift side of the cases in `native/core/src/codex_quota.rs`: the same lines, the
    // same answers.

    private static func raw(
        _ timestamp: String, _ limitID: String, _ primary: String, _ secondary: String, _ tokens: String
    ) -> String {
        #"{"type":"event_msg","timestamp":"\#(timestamp)","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":\#(tokens)}},"rate_limits":{\#(limitID)"primary":\#(primary),"secondary":\#(secondary)}}}"#
    }

    private static let five = #"{"used_percent":12.5,"window_minutes":300,"resets_at":1800003600}"#
    private static let seven = #"{"used_percent":40,"window_minutes":10080,"resets_at":1800500000}"#

    private static func reading(_ lines: [String]) -> CodexProfileUsage? {
        CodexProfileUsage.latest(inTail: Data(lines.joined(separator: "\n").utf8), sessionLabel: "label")
    }

    func testTheNewestDefaultReadingWinsWithBothWindowsAndTheChatsTokens() throws {
        let reading = try XCTUnwrap(
            Self.reading([
                Self.raw("2027-01-15T08:00:00Z", "", Self.five, Self.seven, "100"),
                Self.raw("2027-01-15T08:10:00.250Z", #""limit_id":"codex","#, Self.seven, Self.five, "250"),
                Self.raw("2027-01-15T08:20:00Z", #""limit_id":"other","#, Self.five, Self.seven, "999"),
                #"not json "rate_limits""#,
            ]))
        XCTAssertEqual(reading.limits.observedAt, Date(timeIntervalSince1970: 1_800_000_600.25))
        XCTAssertEqual(
            reading.limits.fiveHour, .init(usedPercentage: 12.5, resetsAt: Date(timeIntervalSince1970: 1_800_003_600)))
        XCTAssertEqual(
            reading.limits.sevenDay, .init(usedPercentage: 40, resetsAt: Date(timeIntervalSince1970: 1_800_500_000)))
        XCTAssertEqual(reading.chatTokens, 250)
        XCTAssertEqual(reading.sessionLabel, "label")
    }

    func testAReadingWithoutEitherWindowOrOutOfRangeIsNone() {
        let hourly = #"{"used_percent":5,"window_minutes":60}"#
        let over = #"{"used_percent":101,"window_minutes":300}"#
        XCTAssertNil(
            Self.reading([
                Self.raw("2027-01-15T08:00:00Z", "", hourly, "null", "1"),
                Self.raw("2027-01-15T08:00:00Z", "", over, "null", "1"),
            ]))
    }

    func testAFieldOfTheWrongTypeCostsTheRecordAndNegativeTokensAreDropped() throws {
        let reading = try XCTUnwrap(
            Self.reading([
                Self.raw("2027-01-15T08:00:00Z", "", Self.five, "null", "-3"),
                Self.raw("2027-01-15T08:30:00Z", #""limit_id":7,"#, Self.five, Self.seven, "1"),
            ]))
        XCTAssertEqual(reading.limits.observedAt, Date(timeIntervalSince1970: 1_800_000_000))
        XCTAssertNil(reading.chatTokens)
        XCTAssertNil(reading.limits.sevenDay)
    }

    func testATailWithoutTheKeyIsNotParsed() {
        XCTAssertNil(CodexProfileUsage.latest(inTail: Data(#"{"type":"event_msg"}"#.utf8), sessionLabel: "label"))
    }

    func testOfTwoReadingsAtTheSameMomentTheLaterLineWins() throws {
        let reading = try XCTUnwrap(
            Self.reading([
                Self.raw("2027-01-15T08:00:00Z", "", Self.five, "null", "1"),
                Self.raw("2027-01-15T08:00:00Z", "", Self.seven, "null", "2"),
            ]))
        XCTAssertEqual(reading.chatTokens, 2)
    }

    /// `Fixtures/CodexQuota/decoding.json`: which records `JSONDecoder` keeps when a number is
    /// written in an unusual way. The core reads the same file (`codex_quota_fixture.rs`).
    func testUnusualNumbersKeepOrCostTheRecordAsTheFixtureSays() throws {
        struct Fixture: Decodable {
            let cases: [Case]
            struct Case: Decodable {
                let note: String
                let line: String
                let kept: Bool
                let tokens: Int?
            }
        }
        let bytes = try Data(contentsOf: FixtureFile.url("CodexQuota/decoding.json"))
        let cases = try JSONDecoder().decode(Fixture.self, from: bytes).cases
        XCTAssertEqual(cases.count, 12)
        for row in cases {
            let reading = Self.reading([row.line])
            XCTAssertEqual(reading != nil, row.kept, row.note)
            XCTAssertEqual(reading?.chatTokens, row.tokens, row.note)
        }
    }

    func testSamplesBelongToTheFolderThatHoldsTheObservedChat() throws {
        let scratch =
            ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"]
            .map { URL(fileURLWithPath: $0, isDirectory: true) } ?? FileManager.default.temporaryDirectory
        let home = scratch.appendingPathComponent(UUID().uuidString)
        let folders = ["personal", "work"].map { home.appendingPathComponent($0) }
        let label = HookCaptureRedactor.label(forRawIdentifier: id)
        for (i, folder) in folders.enumerated() {
            let root = TranscriptLocator.root(for: .codex, inFolder: folder)
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            let data = try line(percent: 30 + i, at: "2026-11-01T12:00:01Z", minutes: 10_080, tokens: -5, reset: -1)
            try data.write(to: root.appendingPathComponent("rollout-" + id + ".jsonl"))
        }
        for (i, folder) in folders.enumerated() {
            let reading = try XCTUnwrap(
                CodexProfileUsage.latest(in: folder, sessionLabels: [label], transcriptFiles: .live))
            XCTAssertEqual(reading.limits.sevenDay, .init(usedPercentage: Double(30 + i)))
            XCTAssertNil(reading.chatTokens)
            XCTAssertNil(CodexProfileUsage.latest(in: folder, sessionLabels: [label], transcriptFiles: nil))
            XCTAssertNil(CodexProfileUsage.latest(in: folder, sessionLabels: ["unobserved"], transcriptFiles: .live))
        }
    }

    /// Each chat is looked for once: a closed chat costs nothing, and a chat whose transcript
    /// appears after its search stays unfound until the index is replaced (the page's Refresh).
    func testTheIndexLooksForEachChatOnce() throws {
        let scratch =
            ProcessInfo.processInfo.environment["AGENT_WATCH_TEST_SCRATCH"]
            .map { URL(fileURLWithPath: $0, isDirectory: true) } ?? FileManager.default.temporaryDirectory
        let folder = scratch.appendingPathComponent(UUID().uuidString)
        let root = TranscriptLocator.root(for: .codex, inFolder: folder)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let label = HookCaptureRedactor.label(forRawIdentifier: id)
        var index = CodexTranscriptIndex()

        index.locate([label], in: folder)
        XCTAssertEqual(index.searched, [label])
        XCTAssertNil(index.files[label])

        let file = root.appendingPathComponent("rollout-" + id + ".jsonl")
        try line(percent: 30, at: "2026-11-01T12:00:01Z", minutes: 10_080, tokens: 5, reset: -1).write(to: file)
        index.locate([label], in: folder)
        XCTAssertNil(index.files[label], "a label already searched is not looked for again")

        var fresh = CodexTranscriptIndex()
        fresh.locate([label], in: folder)
        XCTAssertEqual(fresh.files[label]?.lastPathComponent, file.lastPathComponent)
        let reading = try XCTUnwrap(CodexProfileUsage.latest(in: fresh, sessionLabels: [label], transcriptFiles: .live))
        XCTAssertEqual(reading.limits.sevenDay?.usedPercentage, 30)
    }
}
