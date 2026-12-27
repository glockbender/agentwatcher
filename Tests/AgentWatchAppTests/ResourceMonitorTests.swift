import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import Foundation
import XCTest

@testable import AgentWatchApp

/// When the resource monitor keeps a timer, and what it writes about a report.
@MainActor
final class ResourceMonitorTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 3_000_000)

    func testItIsOffUntilAPersonTurnsItOn() throws {
        let settings = ResourceSettings(preferences: try isolatedPreferences())

        XCTAssertFalse(settings.isEnabled)
        XCTAssertEqual(settings.defaultValues["resources.enabled"], .bool(false))
        XCTAssertTrue(settings.showsInMenu, "once it is on, the menu shows the figure until told not to")

        settings.setEnabled(true)
        settings.setShowsInMenu(false)

        XCTAssertTrue(settings.isEnabled)
        XCTAssertFalse(settings.showsInMenu)
    }

    /// No timer while it is off or every row is closed — and a Codex thread in ChatGPT.app is an
    /// open row although no process of its own is known.
    func testItSamplesOnlyWhileOnAndARowIsOpen() {
        let closed = row("a", phase: .sessionClosed)
        let desktopThread = row("t", source: .codex)

        XCTAssertFalse(ResourceMonitorSchedule.shouldSample(isEnabled: false, sessions: [desktopThread]))
        XCTAssertFalse(ResourceMonitorSchedule.shouldSample(isEnabled: true, sessions: []))
        XCTAssertFalse(ResourceMonitorSchedule.shouldSample(isEnabled: true, sessions: [closed]))
        XCTAssertTrue(ResourceMonitorSchedule.shouldSample(isEnabled: true, sessions: [closed, desktopThread]))
    }

    /// One real pass over this machine: the test's own process stands in for an agent's, and the
    /// report and one log line come back to the main thread. The first pass starts with the
    /// rows, not with the timer.
    func testFirstPassReportsTheOpenRowAndLogsOnce() async {
        let monitor = ResourceMonitor(isEnabled: true)
        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        var lines: [String] = []
        monitor.onLog = { lines.append($0) }
        monitor.onReport = { _ in reported.fulfill() }

        monitor.sessionsChanged([row("a", processID: getpid())])
        await fulfillment(of: [reported], timeout: 10)
        monitor.stop()

        let agent = monitor.report?.sessions["claude:a"]?.parts.first { $0.part == .agent }
        XCTAssertGreaterThan(agent?.usage.footprint ?? 0, 0)
        XCTAssertEqual(lines.count, 1)
    }

    /// Off means no timer at all, and turning it off drops the figures it had.
    func testMonitorKeepsATimerOnlyWhileItIsOn() async {
        let monitor = ResourceMonitor(isEnabled: false)
        monitor.sessionsChanged([row("a", processID: getpid())])
        XCTAssertFalse(monitor.isSampling)

        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        monitor.onReport = { _ in reported.fulfill() }
        monitor.setEnabled(true)
        XCTAssertTrue(monitor.isSampling)
        await fulfillment(of: [reported], timeout: 10)

        monitor.setEnabled(false)
        XCTAssertFalse(monitor.isSampling)
        XCTAssertNil(monitor.report)
    }

    /// With the last row closed no reading follows, so the last one must not stay on screen as
    /// the current one: the menu's figure and the Resources page would show it for hours.
    func testTheLastRowClosingDropsTheReport() async {
        let monitor = ResourceMonitor(isEnabled: true)
        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        var cleared = 0
        monitor.onReport = { _ in reported.fulfill() }
        monitor.onCleared = { cleared += 1 }
        monitor.sessionsChanged([row("a", processID: getpid())])
        await fulfillment(of: [reported], timeout: 10)

        monitor.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])

        XCTAssertFalse(monitor.isSampling)
        XCTAssertNil(monitor.report)
        XCTAssertEqual(cleared, 1)
    }

    /// A menu opening right after a tick would count a load over a few milliseconds, which is
    /// noise. A report that young is fresh enough, and no pass starts.
    func testAPassAskedForRightAfterAReportIsSkipped() async {
        let monitor = ResourceMonitor(isEnabled: true, now: { [now] in now })
        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        monitor.onReport = { _ in reported.fulfill() }
        monitor.sessionsChanged([row("a", processID: getpid())])
        await fulfillment(of: [reported], timeout: 10)

        monitor.sampleSoon()
        let started = monitor.isPassUnderWay
        monitor.stop()

        XCTAssertFalse(started)
    }

    /// A clock set back makes the last report's age negative. That report is not fresh: waiting
    /// until the clock passes it again would freeze the figures for as long as it was set back.
    func testAClockSetBackDoesNotFreezeTheFigures() async {
        var clock = now
        let monitor = ResourceMonitor(isEnabled: true, now: { clock })
        let first = expectation(description: "the first report")
        let afterTheClockWentBack = expectation(description: "a report after the clock went back")
        afterTheClockWentBack.assertForOverFulfill = false
        var sampledAt: [Date] = []
        monitor.onReport = { report in
            sampledAt.append(report.sampledAt)
            (sampledAt.count == 1 ? first : afterTheClockWentBack).fulfill()
        }
        monitor.sessionsChanged([row("a", processID: getpid())])
        await fulfillment(of: [first], timeout: 10)

        clock = now.addingTimeInterval(-3600)
        monitor.sampleSoon()
        await fulfillment(of: [afterTheClockWentBack], timeout: 10)
        monitor.stop()

        XCTAssertEqual(sampledAt.last, now.addingTimeInterval(-3600))
    }

    /// The last row closes while a pass is under way, and another opens before it is back. That
    /// pass read the closed row and is not taken in; the new row gets a pass of its own at once,
    /// not at the next tick, which is too far off here to be what brings the report.
    func testAPassThatOutlivedItsRowsGivesWayToOneForTheRowsOpenNow() async {
        let monitor = ResourceMonitor(isEnabled: true, interval: 600)
        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        var reports: [ResourceReport] = []
        monitor.onReport = { report in
            reports.append(report)
            reported.fulfill()
        }

        monitor.sessionsChanged([row("a", processID: getpid())])
        XCTAssertTrue(monitor.isPassUnderWay)
        let closed = row("a", processID: getpid(), phase: .sessionClosed)
        monitor.sessionsChanged([closed])
        monitor.sessionsChanged([closed, row("b", processID: getpid())])
        await fulfillment(of: [reported], timeout: 60)
        monitor.stop()

        XCTAssertEqual(reports.first.map { Array($0.sessions.keys) }, ["claude:b"])
    }

    /// A row that closes before its first reading leaves no report to drop, but the Resources
    /// page still says a reading is coming. It has to hear that none is.
    func testARowClosingBeforeItsFirstReadingStillClears() {
        let monitor = ResourceMonitor(isEnabled: true)
        var cleared = 0
        monitor.onCleared = { cleared += 1 }

        monitor.sessionsChanged([row("a", processID: getpid())])
        monitor.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])

        XCTAssertFalse(monitor.isSampling)
        XCTAssertEqual(cleared, 1)
    }

    /// An open menu runs the main thread in its own mode. The figure in it must keep moving,
    /// so the timer and the hop back from a pass have to work there too.
    func testReportsKeepComingWhileAMenuTracksTheMouse() {
        // NSApplication is what puts the menu's mode among the common ones; without it nothing
        // runs in that mode at all, a timer of the default mode included. Measured on macOS 27.2:
        // in that mode a timer made by `scheduledTimer` fired 0 times in 0.6 s, a common one 6.
        _ = NSApplication.shared
        let monitor = ResourceMonitor(isEnabled: true, interval: 0.2)
        var reports = 0
        monitor.onReport = { _ in reports += 1 }

        monitor.sessionsChanged([row("a", processID: getpid())])
        let deadline = Date().addingTimeInterval(10)
        while reports < 3, Date() < deadline {
            RunLoop.main.run(mode: .eventTracking, before: Date().addingTimeInterval(0.05))
        }
        monitor.stop()

        XCTAssertGreaterThanOrEqual(reports, 3)
    }

    /// The debug log is a file anyone can read and paste into an issue. A helper's folder is a
    /// grouping key and must not reach it.
    func testLogLineCarriesFiguresAndNoFolder() {
        let table = ProcessTable(
            sampledAt: now,
            processes: [
                SampledProcess(processID: 100, parentProcessID: 1, name: "claude", footprint: 200 << 20),
                SampledProcess(processID: 500, parentProcessID: 1, name: "codex", footprint: 3 << 30),
                SampledProcess(
                    processID: 501, parentProcessID: 500, name: "plata-mcp", footprint: 300 << 20,
                    workingDirectory: "/Users/someone/secret-project"),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)],
            agentWatch: ResourceUsage(footprint: 83 << 20, processCount: 1),
            machine: MachineMemory(physical: 48 << 30, swapUsed: 5 << 30, swapTotal: 6 << 30, pressure: .normal)
        )
        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        let line = ResourceMonitor.summary(of: report, milliseconds: 4.26)

        XCTAssertEqual(
            line,
            "Resources · 1 sessions 200 MB · shared hosts 3.3 GB · helpers 300 MB · commands 0 MB"
                + " · unattributed 0 MB · Agent Watch 83 MB · swap 5.0 GB of 6.0 GB · pass 4.3 ms")
        XCTAssertFalse(line.contains("secret-project"))
    }

    // The core's cases that had no Swift pair (`native/core/tests/resource_monitor.rs`, after
    // «Only on this side»). A tick is the timer calling what `sampleSoon` calls once it runs.

    /// The log takes a report a minute after the last one it took, counted by when each was
    /// sampled; a clock set back writes nothing until it has caught up, and turning the monitor off
    /// starts the count again.
    func testTheLogTakesAReportAMinuteAfterTheLast() async {
        var clock = now
        let monitor = ResourceMonitor(isEnabled: true, now: { clock })
        var lines = 0
        monitor.onLog = { _ in lines += 1 }
        await report(from: monitor) { monitor.sessionsChanged([row("a", processID: getpid())]) }

        var logged: [Int] = []
        for moment in [
            now.addingTimeInterval(60 - 0.001), now.addingTimeInterval(-5),
            now.addingTimeInterval(60),
        ] {
            clock = moment
            let before = lines
            await report(from: monitor) { monitor.sampleSoon() }
            logged.append(lines - before)
        }
        XCTAssertEqual(logged, [0, 0, 1])

        clock = now.addingTimeInterval(71)
        monitor.setEnabled(false)
        let before = lines
        await report(from: monitor) { monitor.setEnabled(true) }
        monitor.stop()
        XCTAssertEqual(lines - before, 1)
    }

    /// A report younger than a fifth of the interval is fresh; one exactly that old is not.
    func testAReportIsFreshForAFifthOfTheInterval() async {
        var clock = now
        let monitor = ResourceMonitor(isEnabled: true, now: { clock })
        await report(from: monitor) { monitor.sessionsChanged([row("a", processID: getpid())]) }
        XCTAssertEqual(ResourceMonitor.defaultInterval, 5)

        clock = now.addingTimeInterval(0.999)
        monitor.sampleSoon()
        XCTAssertFalse(monitor.isPassUnderWay)

        clock = now.addingTimeInterval(1)
        await report(from: monitor) {
            monitor.sampleSoon()
            XCTAssertTrue(monitor.isPassUnderWay)
        }
        monitor.stop()
    }

    /// One pass at a time: asking while one is out starts no second one, and nothing is asked
    /// once the timer is stopped.
    func testOnePassRunsAtATime() async throws {
        var clock = now
        let monitor = ResourceMonitor(isEnabled: true, now: { clock })
        var reports = 0
        await report(from: monitor) {
            monitor.sessionsChanged([row("a", processID: getpid())])
            clock = now.addingTimeInterval(10)
            monitor.sampleSoon()
        }
        monitor.onReport = { _ in reports += 1 }
        try await Task.sleep(nanoseconds: 500_000_000)
        XCTAssertEqual(reports, 0, "the pass asked for while one was out never started")

        monitor.stop()
        XCTAssertFalse(monitor.isSampling)
        clock = now.addingTimeInterval(20)
        monitor.sampleSoon()
        XCTAssertFalse(monitor.isPassUnderWay)
    }

    /// A pass that comes back after the monitor was stopped, or turned off, is not taken in, and
    /// asks for no other pass.
    func testAPassBackAfterAStopIsDropped() async throws {
        for turnOff in [false, true] {
            let monitor = ResourceMonitor(isEnabled: true)
            var reports = 0
            monitor.onReport = { _ in reports += 1 }
            monitor.sessionsChanged([row("a", processID: getpid())])
            XCTAssertTrue(monitor.isPassUnderWay)

            if turnOff {
                monitor.setEnabled(false)
            } else {
                monitor.stop()
            }
            try await waitUntilThePassIsBack(monitor)

            XCTAssertEqual(reports, 0)
            XCTAssertNil(monitor.report)
            XCTAssertFalse(monitor.isPassUnderWay, "no other pass was asked for")
        }
    }

    /// Turned off, the monitor says nothing about clearing: switching off refreshes those places
    /// itself. Rows changing while the timer runs start nothing new.
    func testOnlyAMonitorThatIsOnTellsOfClearing() async {
        let monitor = ResourceMonitor(isEnabled: true)
        var cleared = 0
        monitor.onCleared = { cleared += 1 }
        await report(from: monitor) { monitor.sessionsChanged([row("a", processID: getpid())]) }
        monitor.setEnabled(false)
        XCTAssertFalse(monitor.isSampling)
        monitor.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])
        XCTAssertEqual(cleared, 0)

        let running = ResourceMonitor(isEnabled: true)
        await report(from: running) { running.sessionsChanged([row("a", processID: getpid())]) }
        running.sessionsChanged([row("a", processID: getpid()), row("b", processID: getpid() + 1)])
        XCTAssertFalse(running.isPassUnderWay)
        running.stop()

        let onClosedRows = ResourceMonitor(isEnabled: true)
        var clearedOnClosedRows = 0
        onClosedRows.onCleared = { clearedOnClosedRows += 1 }
        onClosedRows.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])
        XCTAssertEqual(clearedOnClosedRows, 0, "nothing was being read, so nothing is cleared")
    }

    /// A pass reads every open row's process tree, a viewer's included, and counts for the open
    /// rows alone, over the report before it.
    func testAPassReadsTheOpenRowsOverTheReportBefore() async {
        var clock = now
        let monitor = ResourceMonitor(isEnabled: true, now: { clock })
        var viewer = row("b")
        viewer.viewerProcessID = getppid()
        let rows = [row("a", processID: getpid()), viewer, row("c", processID: getpid(), phase: .sessionClosed)]
        await report(from: monitor) { monitor.sessionsChanged(rows) }

        clock = now.addingTimeInterval(10)
        let second = await report(from: monitor) { monitor.sampleSoon() }
        monitor.stop()

        XCTAssertEqual(second.map { Set($0.sessions.keys) }, ["claude:a", "claude:b"])
        XCTAssertGreaterThan(second?.sessions["claude:b"]?.total.processCount ?? 0, 0)
        XCTAssertNotNil(second?.sessions["claude:a"]?.cpuLoad, "the load is counted from the report before")
    }

    /// The log line adds the cores the rows and the hosts used, to two places, and leaves out what
    /// it does not know: no load, no swap, no figure for Agent Watch itself.
    func testTheLogLineSaysCoresAndLeavesOutWhatItLacks() {
        let first = ResourceAttribution.report(
            table: ProcessTable(sampledAt: now, processes: [process(100, "claude", megabytes: 200, cpu: 1)]),
            sessions: [row("a", processID: 100)], previous: nil)
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: now.addingTimeInterval(2), processes: [process(100, "claude", megabytes: 200, cpu: 4)]),
            sessions: [row("a", processID: 100)], previous: first)

        XCTAssertEqual(
            ResourceMonitor.summary(of: first, milliseconds: 0.04),
            "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB"
                + " · unattributed 0 MB · pass 0.0 ms")
        XCTAssertEqual(
            ResourceMonitor.summary(of: second, milliseconds: 12),
            "Resources · 1 sessions 200 MB · shared hosts 0 MB · helpers 0 MB · commands 0 MB"
                + " · unattributed 0 MB · 1.50 cores · pass 12.0 ms")
        let noSwap = ProcessTable(
            sampledAt: now, processes: [],
            machine: MachineMemory(physical: 48 << 30, swapUsed: 0, swapTotal: 0, pressure: nil))
        XCTAssertFalse(
            ResourceMonitor.summary(
                of: ResourceAttribution.report(table: noSwap, sessions: [], previous: nil), milliseconds: 1
            ).contains("swap"))
    }

    /// A report kept after the timer was stopped from outside is still a reading on screen: the
    /// last row closing then clears it too.
    func testAReportKeptPastAStopIsClearedWithTheLastRow() async {
        let monitor = ResourceMonitor(isEnabled: true)
        var cleared = 0
        monitor.onCleared = { cleared += 1 }
        await report(from: monitor) { monitor.sessionsChanged([row("a", processID: getpid())]) }
        monitor.stop()

        monitor.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])

        XCTAssertEqual(cleared, 1)
        XCTAssertNil(monitor.report)
    }

    /// A tick that comes late — after the monitor was turned off, or after the last row closed —
    /// asks for no pass.
    func testALateTickAsksForNothing() async {
        var clock = now
        let off = ResourceMonitor(isEnabled: true, now: { clock })
        await report(from: off) { off.sessionsChanged([row("a", processID: getpid())]) }
        off.setEnabled(false)
        clock = now.addingTimeInterval(10)
        off.sampleSoon()
        XCTAssertFalse(off.isPassUnderWay)

        let nothingOpen = ResourceMonitor(isEnabled: true, now: { clock })
        clock = now
        await report(from: nothingOpen) { nothingOpen.sessionsChanged([row("a", processID: getpid())]) }
        nothingOpen.sessionsChanged([row("a", processID: getpid(), phase: .sessionClosed)])
        clock = now.addingTimeInterval(10)
        nothingOpen.sampleSoon()
        XCTAssertFalse(nothingOpen.isPassUnderWay)
    }

    /// The cores in the log are the rows' and the shared hosts' together, and what no live row
    /// answers to is counted on its own.
    func testTheLogLineAddsTheHostsCoresAndCountsTheUnattributed() {
        func table(at moment: Date, cpu: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(100, "claude", megabytes: 200, cpu: cpu),
                    process(500, "codex", megabytes: 1000, cpu: cpu * 2),
                    process(900, "node", megabytes: 50, cpu: 0),
                ],
                hosts: [SharedAgentHost(processID: 500, source: .codex)])
        }
        let first = ResourceAttribution.report(
            table: table(at: now, cpu: 1), sessions: [row("a", processID: 100)], previous: nil)
        let second = ResourceAttribution.report(
            table: table(at: now.addingTimeInterval(2), cpu: 2), sessions: [row("a", processID: 100)],
            previous: first)

        let line = ResourceMonitor.summary(of: second, milliseconds: 1)

        XCTAssertTrue(line.contains(" · 1.50 cores · "), line)
        XCTAssertTrue(line.contains(" · unattributed 50 MB · "), line)
    }

    /// Runs `start` and waits for the report it brings. The monitor's own `onReport` still hears it.
    @discardableResult
    private func report(from monitor: ResourceMonitor, _ start: () -> Void) async -> ResourceReport? {
        let reported = expectation(description: "a report")
        reported.assertForOverFulfill = false
        let earlier = monitor.onReport
        var received: ResourceReport?
        monitor.onReport = { report in
            earlier?(report)
            received = received ?? report
            reported.fulfill()
        }
        start()
        await fulfillment(of: [reported], timeout: 10)
        monitor.onReport = earlier
        return received
    }

    /// A pass that is not taken in says nothing when it comes back, so this watches for it.
    private func waitUntilThePassIsBack(_ monitor: ResourceMonitor) async throws {
        let deadline = Date().addingTimeInterval(10)
        while monitor.isPassUnderWay, Date() < deadline {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    private func process(_ processID: Int32, _ name: String, megabytes: UInt64, cpu: TimeInterval) -> SampledProcess {
        SampledProcess(processID: processID, parentProcessID: 1, name: name, footprint: megabytes << 20, cpuTime: cpu)
    }

    private func row(
        _ label: String,
        source: AgentSource = .claude,
        processID: Int32? = nil,
        phase: SessionPhase = .idle
    ) -> SessionSnapshot {
        SessionSnapshot(
            id: SessionSnapshot.id(source: source, sessionLabel: label),
            source: source,
            arrivalIndex: 0,
            phase: phase,
            lastObservedAt: now,
            agentProcessID: processID
        )
    }
}
