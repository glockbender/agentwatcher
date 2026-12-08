import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

/// Plan limits can arrive from Claude Code's snapshot or a fresh query.
final class UsageLimitsMergeTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_800_000_000)
    private var resets: Date { start.addingTimeInterval(3 * 60 * 60) }

    func testTheFirstReportIsTaken() {
        var engine = SessionStateEngine()
        XCTAssertTrue(engine.mergeUsageLimits(limits(fiveHour: 20, at: start)))
        XCTAssertEqual(engine.usageLimitsBySource[.claude]?.fiveHour?.usedPercentage, 20)
    }

    func testAnOlderReportDoesNotReplaceANewerOne() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(limits(fiveHour: 30, at: start))

        XCTAssertFalse(engine.mergeUsageLimits(limits(fiveHour: 20, at: start.addingTimeInterval(-60))))
        XCTAssertEqual(engine.usageLimitsBySource[.claude]?.fiveHour?.usedPercentage, 30)
    }

    func testANewerReportWithoutAResetTimeKeepsTheKnownOne() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(limits(fiveHour: 20, resetsAt: resets, at: start))

        engine.mergeUsageLimits(limits(fiveHour: 25, at: start.addingTimeInterval(60)))

        XCTAssertEqual(
            engine.usageLimitsBySource[.claude]?.fiveHour,
            UsageWindow(usedPercentage: 25, resetsAt: resets))
        XCTAssertEqual(engine.usageLimitsBySource[.claude]?.observedAt, start.addingTimeInterval(60))
    }

    /// A window that has started again since says nothing about the new one's end.
    func testAResetTimeAlreadyPassedIsNotCarried() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(limits(fiveHour: 90, resetsAt: resets, at: start))

        engine.mergeUsageLimits(limits(fiveHour: 2, at: resets.addingTimeInterval(60)))

        XCTAssertEqual(engine.usageLimitsBySource[.claude]?.fiveHour, UsageWindow(usedPercentage: 2))
    }

    func testAWindowANewerReportLeavesOutStaysUntilItResets() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(
            AgentUsageLimits(
                source: .claude,
                fiveHour: UsageWindow(usedPercentage: 20, resetsAt: resets),
                sevenDay: UsageWindow(usedPercentage: 40, resetsAt: start.addingTimeInterval(4 * 24 * 60 * 60)),
                observedAt: start))

        engine.mergeUsageLimits(limits(fiveHour: 25, at: start.addingTimeInterval(60)))

        XCTAssertEqual(engine.usageLimitsBySource[.claude]?.sevenDay?.usedPercentage, 40)
    }

    func testAWindowWithoutAResetTimeIsNotKeptWhenLeftOut() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(
            AgentUsageLimits(
                source: .claude, fiveHour: UsageWindow(usedPercentage: 20), sevenDay: UsageWindow(usedPercentage: 40),
                observedAt: start))

        engine.mergeUsageLimits(limits(fiveHour: 25, at: start.addingTimeInterval(60)))

        XCTAssertNil(engine.usageLimitsBySource[.claude]?.sevenDay)
    }

    func testTheSameReportAgainChangesNothing() {
        var engine = SessionStateEngine()
        engine.mergeUsageLimits(limits(fiveHour: 20, resetsAt: resets, at: start))
        XCTAssertFalse(engine.mergeUsageLimits(limits(fiveHour: 20, resetsAt: resets, at: start)))
    }

    /// A reset time is a whole second from the first one after the epoch to the last one of
    /// year 9999; a fraction, zero, a negative, a later year, NaN or infinity is no date.
    func testAResetTimeIsAWholeSecondADateCanName() {
        XCTAssertNil(UsageWindow.resetDate(unixSeconds: nil))
        XCTAssertEqual(UsageWindow.resetDate(unixSeconds: 1), Date(timeIntervalSince1970: 1))
        XCTAssertEqual(
            UsageWindow.resetDate(unixSeconds: 253_402_300_799), Date(timeIntervalSince1970: 253_402_300_799))
        for refused in [0, -1, 1.5, 1_700_000_000.25, 253_402_300_800, .nan, .infinity] as [Double] {
            XCTAssertNil(UsageWindow.resetDate(unixSeconds: refused), "\(refused)")
        }
    }

    private func limits(fiveHour: Double, resetsAt: Date? = nil, at moment: Date) -> AgentUsageLimits {
        AgentUsageLimits(
            source: .claude,
            fiveHour: UsageWindow(usedPercentage: fiveHour, resetsAt: resetsAt),
            observedAt: moment)
    }
}
