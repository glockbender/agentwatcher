import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// Claude's limits in `.claude.json` and when to start Claude Code for them are the core's
/// (`claude_usage`); the Swift rules stay for a core that does not answer. Every comparison asks
/// `ClaudeUsageCore` itself, not the feed's wrapper, which would take the fallback silently.
final class ClaudeUsageRulesTests: XCTestCase {
    private let fetchedAt = Date(timeIntervalSince1970: 1_795_210_525.765)
    private let account = "11111111-2222-3333-4444-555555555555"

    func testTheCoreReadsTheConfigFileAsTheAppDid() throws {
        let snapshots: [(String, String)] = [
            ("both windows", Self.snapshot(account: account)),
            (
                "a reset with no fraction",
                Self.snapshot(
                    account: account, fiveHour: #"{"utilization":18,"resets_at":"2026-11-20T22:29:59+00:00"}"#)
            ),
            (
                "a reset in Z",
                Self.snapshot(account: account, fiveHour: #"{"utilization":18,"resets_at":"2026-11-20T22:29:59.5Z"}"#)
            ),
            (
                "a reset in another zone",
                Self.snapshot(
                    account: account, fiveHour: #"{"utilization":18,"resets_at":"2026-11-21T01:29:59.123+03:00"}"#)
            ),
            (
                "a reset that is no date",
                Self.snapshot(account: account, fiveHour: #"{"utilization":18,"resets_at":"soon"}"#)
            ),
            (
                "a reset that is a number",
                Self.snapshot(account: account, fiveHour: #"{"utilization":18,"resets_at":1795213799}"#)
            ),
            ("no reset", Self.snapshot(account: account, fiveHour: #"{"utilization":18}"#)),
            ("spent past the limit", Self.snapshot(account: account, fiveHour: #"{"utilization":130.5}"#)),
            ("nothing spent", Self.snapshot(account: account, fiveHour: #"{"utilization":0}"#)),
            ("a negative figure", Self.snapshot(account: account, fiveHour: #"{"utilization":-1}"#)),
            ("a figure as text", Self.snapshot(account: account, fiveHour: #"{"utilization":"18"}"#)),
            ("a figure as true", Self.snapshot(account: account, fiveHour: #"{"utilization":true}"#)),
            ("a fractional figure", Self.snapshot(account: account, fiveHour: #"{"utilization":18.25}"#)),
            ("the five hours null", Self.snapshot(account: account, fiveHour: "null")),
            ("no window", Self.snapshot(account: account, fiveHour: "null", sevenDay: "null")),
            ("another account", Self.snapshot(account: "someone else")),
            ("no account on either side", Self.snapshot(account: nil, signedIn: nil)),
            ("an account only in the snapshot", Self.snapshot(account: account, signedIn: nil)),
            ("an account only signed in", Self.snapshot(account: nil)),
            ("an account as a number", Self.snapshot(account: account, signedIn: "42", quoteSignedIn: false)),
            ("a fetch time as text", Self.snapshot(account: account, fetchedAt: #""1795210525765""#)),
            (
                "a fetch time with a fraction of a millisecond",
                Self.snapshot(account: account, fetchedAt: "1795210525765.5")
            ),
            ("a negative fetch time", Self.snapshot(account: account, fetchedAt: "-1795210525765")),
            ("a figure not exact in binary", Self.snapshot(account: account, fiveHour: #"{"utilization":37.7}"#)),
            (
                "both accounts as numbers",
                Self.snapshot(account: "42", signedIn: "42", quoteSignedIn: false, quoteAccount: false)
            ),
            ("a byte order mark", "\u{FEFF}" + Self.snapshot(account: account)),
            (
                "the snapshot written twice, the stale one first",
                Self.snapshot(account: account).replacingOccurrences(
                    of: #"{"numStartups": 412"#,
                    with:
                        #"{"cachedUsageUtilization": {"fetchedAtMs": 1, "accountUuid": "\#(account)", "utilization": {}}, "numStartups": 412"#
                )
            ),
            ("no fetch time", Self.snapshot(account: account, fetchedAt: nil)),
            ("utilization as a list", Self.snapshot(account: account, utilization: "[]")),
            ("no snapshot", #"{"numStartups": 412}"#),
            ("a snapshot that is a list", #"{"cachedUsageUtilization": []}"#),
            ("a list", "[]"),
            ("a file cut mid-write", String(Self.snapshot(account: account).dropLast(40))),
            ("nothing", ""),
        ]
        let moments: [(String, TimeInterval)] = [
            ("two minutes later", 120), ("five seconds early", -5),
            ("a millisecond short of a minute early", -59.999), ("a millisecond past a minute early", -60.001),
            ("past a minute early", -61),
            // Not the minute or the hour itself: a `now` built from 1970's count lands a tenth of
            // a microsecond off the edge, and which side depends on the number.
            ("a millisecond short of an hour", 3_599.999), ("a millisecond past an hour", 3_600.001),
        ]
        for (said, text) in snapshots {
            for (when, offset) in moments {
                let now = fetchedAt.addingTimeInterval(offset)
                let data = Data(text.utf8)
                let swift = ClaudeUsageSnapshot.limits(inConfigFile: data, now: now).map(Self.toTheMicrosecond)
                // Not JSON to the core: the feed reads it with Foundation, as before.
                XCTAssertEqual(
                    ClaudeUsageFeed.limits(inConfigFile: data, now: now).map(Self.toTheMicrosecond), swift,
                    "\(said), \(when)")
                guard !Self.notJson.contains(said) else {
                    XCTAssertTrue(ClaudeUsageCore.limits(inConfigFile: data, now: now) == nil, "\(said), \(when)")
                    continue
                }
                let core = try XCTUnwrap(ClaudeUsageCore.limits(inConfigFile: data, now: now), "\(said), \(when)")
                XCTAssertEqual(core.map(Self.toTheMicrosecond), swift, "\(said), \(when)")
            }
        }
        XCTAssertNotNil(
            ClaudeUsageCore.limits(inConfigFile: Data(Self.snapshot(account: account).utf8), now: fetchedAt) ?? nil,
            "the ordinary file is read, so the comparisons above are not all of nothing")
    }

    private static let notJson: Set = ["a file cut mid-write", "nothing"]

    /// Foundation reads a value nested 512 levels deep and the core 127. A `.claude.json` holds
    /// much besides the snapshot, so a deep line anywhere would otherwise cost the snapshot until
    /// the file changed; the core says it does not read the bytes, and the feed reads them.
    func testAFileNestedDeeperThanTheCoreReadsIsReadByFoundation() throws {
        let deep = String(repeating: "[", count: 200) + String(repeating: "]", count: 200)
        let text = Self.snapshot(account: account).replacingOccurrences(
            of: #"{"numStartups": 412"#, with: #"{"projects": \#(deep), "numStartups": 412"#)
        let data = Data(text.utf8)
        let now = fetchedAt.addingTimeInterval(120)
        XCTAssertTrue(ClaudeUsageCore.limits(inConfigFile: data, now: now) == nil, "no answer")
        let swift = try XCTUnwrap(ClaudeUsageSnapshot.limits(inConfigFile: data, now: now))
        XCTAssertEqual(ClaudeUsageFeed.limits(inConfigFile: data, now: now), swift)
    }

    func testTheCoreDecidesARunAsTheAppDid() throws {
        let now = fetchedAt
        let moments: [TimeInterval?] = [nil, -1_799, -1_800, -1_801, 10]
        for last in moments {
            for known in moments {
                for working in [true, false] {
                    for stopped in [true, false] {
                        var policy = ClaudeUsageProbePolicy()
                        if let last { policy.recordAttempt(at: now.addingTimeInterval(last)) }
                        if stopped { policy.stop() }
                        let observed = known.map { now.addingTimeInterval($0) }
                        let core = try XCTUnwrap(
                            ClaudeUsageCore.shouldProbe(
                                policy, now: now, knownLimitsObservedAt: observed, claudeIsWorking: working))
                        XCTAssertEqual(
                            core,
                            policy.shouldProbe(now: now, knownLimitsObservedAt: observed, claudeIsWorking: working),
                            "last \(String(describing: last)) known \(String(describing: known)) working \(working) stopped \(stopped)"
                        )
                    }
                }
            }
        }
    }

    /// Claude Code dates a fetch to the millisecond. Swift divides the milliseconds in 1970's
    /// count and then moves the fraction to 2001's, the core counts the moment exactly and moves
    /// it once: the two land a tenth of a microsecond apart (measured on macOS 27.2), the same
    /// moment for anything that reads it.
    private static func toTheMicrosecond(_ limits: AgentUsageLimits) -> AgentUsageLimits {
        func rounded(_ date: Date) -> Date {
            Date(
                timeIntervalSinceReferenceDate: (date.timeIntervalSinceReferenceDate * 1_000_000).rounded() / 1_000_000)
        }
        func window(_ window: UsageWindow?) -> UsageWindow? {
            window.map { UsageWindow(usedPercentage: $0.usedPercentage, resetsAt: $0.resetsAt.map(rounded)) }
        }
        return AgentUsageLimits(
            source: limits.source, fiveHour: window(limits.fiveHour), sevenDay: window(limits.sevenDay),
            observedAt: rounded(limits.observedAt))
    }

    private static func snapshot(
        account: String?, signedIn: String? = "11111111-2222-3333-4444-555555555555", quoteSignedIn: Bool = true,
        quoteAccount: Bool = true,
        fetchedAt: String? = "1795210525765",
        fiveHour: String = #"{"utilization":18,"resets_at":"2026-11-20T22:29:59.750056+00:00","limit_dollars":null}"#,
        sevenDay: String = #"{"utilization": 3, "resets_at": "2026-11-27T19:00:00+00:00"}"#,
        utilization: String? = nil
    ) -> String {
        let signedInValue = signedIn.map { quoteSignedIn ? "\"\($0)\"" : $0 }
        var snapshot: [String] = []
        if let fetchedAt { snapshot.append(#""fetchedAtMs": \#(fetchedAt)"#) }
        if let account { snapshot.append(#""accountUuid": \#(quoteAccount ? "\"\(account)\"" : account)"#) }
        snapshot.append(
            #""utilization": \#(utilization ?? #"{"five_hour": \#(fiveHour), "seven_day": \#(sevenDay), "seven_day_opus": null}"#)"#
        )
        var root = [#""numStartups": 412"#]
        if let signedInValue { root.append(#""oauthAccount": {"accountUuid": \#(signedInValue)}"#) }
        root.append(#""cachedUsageUtilization": {\#(snapshot.joined(separator: ", "))}"#)
        return "{\(root.joined(separator: ", "))}"
    }
}
