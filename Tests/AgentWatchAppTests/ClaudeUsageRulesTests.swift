import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// Claude's limits, the reply that carries them and when to start Claude Code for them are the
/// core's (`claude_usage`, whose tests hold the rules); these hold what crosses the bridge.
final class ClaudeUsageRulesTests: XCTestCase {
    private let fetchedAt = Date(timeIntervalSince1970: 1_795_210_525.765)

    func testTheConfigFileGivesBothWindowsAsOfTheFetch() throws {
        let file = Data(
            #"""
            {"oauthAccount": {"accountUuid": "a"}, "cachedUsageUtilization": {
              "fetchedAtMs": 1795210525765, "accountUuid": "a", "utilization": {
                "five_hour": {"utilization": 18, "resets_at": "2026-11-20T22:29:59.750056+00:00"},
                "seven_day": {"utilization": 3.5, "resets_at": null}}}}
            """#.utf8)
        let limits = try XCTUnwrap(
            ClaudeUsageCore.limits(inConfigFile: file, now: fetchedAt.addingTimeInterval(120)))
        XCTAssertEqual(limits.source, .claude)
        XCTAssertEqual(
            limits.observedAt.timeIntervalSinceReferenceDate, fetchedAt.timeIntervalSinceReferenceDate,
            accuracy: 0.000_001)
        XCTAssertEqual(
            limits.fiveHour, UsageWindow(usedPercentage: 18, resetsAt: Date(timeIntervalSince1970: 1_795_213_799)))
        XCTAssertEqual(limits.sevenDay, UsageWindow(usedPercentage: 3.5))
        XCTAssertNil(ClaudeUsageCore.limits(inConfigFile: file, now: fetchedAt.addingTimeInterval(3_601)))
        XCTAssertNil(ClaudeUsageCore.limits(inConfigFile: file.dropLast(20), now: fetchedAt))
    }

    func testTheRequestIsOneLineAndEveryReplyIsTold() throws {
        let request = ClaudeUsageCore.request(id: "r-1")
        XCTAssertEqual(request.last, UInt8(ascii: "\n"))
        let message = try XCTUnwrap(JSONSerialization.jsonObject(with: request) as? [String: Any])
        XCTAssertEqual(message["request_id"] as? String, "r-1")

        func reply(_ body: String, subtype: String = "success", to id: String = "r-1") -> ClaudeUsageReply {
            let line =
                #"{"type":"control_response","response":{"subtype":"\#(subtype)","request_id":"r-1","response":\#(body)}}"#
            return ClaudeUsageCore.reply(in: Data(line.utf8), requestID: id, now: fetchedAt)
        }
        let answered = reply(#"{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":21}}}"#)
        guard case .limits(let limits) = answered else { return XCTFail("\(answered)") }
        XCTAssertEqual(limits.fiveHour, UsageWindow(usedPercentage: 21))
        XCTAssertEqual(reply(#"{"rate_limits_available":false}"#), .noPlanLimits)
        XCTAssertEqual(reply("{}", subtype: "error"), .refused)
        XCTAssertEqual(reply(#"{"rate_limits_available":true,"rate_limits":null}"#), .unavailableNow)
        XCTAssertEqual(reply(#"{"plan":{}}"#), .unknownShape)
        XCTAssertEqual(reply(#"{"rate_limits_available":false}"#, to: "r-2"), .unrecognised)
    }

    /// The edges of the half hour, for what is known and for the last run alike.
    func testTheCoreDecidesARun() {
        let now = fetchedAt
        let moments: [(offset: TimeInterval?, isRecent: Bool)] = [
            (nil, false), (-1_799, true), (-1_800, false), (-1_801, false), (10, true),
        ]
        for last in moments {
            for known in moments {
                for working in [true, false] {
                    for stopped in [true, false] {
                        var policy = ClaudeUsageProbePolicy()
                        if let offset = last.offset { policy.recordAttempt(at: now.addingTimeInterval(offset)) }
                        if stopped { policy.stop() }
                        XCTAssertEqual(
                            ClaudeUsageCore.shouldProbe(
                                policy, now: now, knownLimitsObservedAt: known.offset.map(now.addingTimeInterval),
                                claudeIsWorking: working),
                            working && !stopped && !last.isRecent && !known.isRecent,
                            "last \(last) known \(known) working \(working) stopped \(stopped)")
                    }
                }
            }
        }
    }
}
