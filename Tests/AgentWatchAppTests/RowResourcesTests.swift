import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// A session's memory and CPU in its widget row and its hover card.
///
/// The figures change every five seconds and the row must not: a rebuilt row is a new view, so
/// it loses the pointer resting on it and the card about to open. A reading restates the
/// numbers in the row already on screen, and only switching watching rebuilds a row.
@MainActor
final class RowResourcesTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)
    private let megabyte: UInt64 = 1 << 20

    func testAReadingRewritesTheNumbersInTheRowAlreadyOnScreen() throws {
        var resources = WidgetResources(isWatching: true, showsInCard: true)
        let controller = try makeController(resourceStyle: .both)
        defer { controller.shutdown() }
        controller.resources = { resources }
        let session = measuredSession(processID: 100)
        controller.render(WidgetState(sessions: [session]))
        let row = try XCTUnwrap(controller.currentRow(for: session.id))
        XCTAssertEqual(row.shownResources, ["–", "–"], "no reading has named the session yet")

        let first = testReport(footprint: 612 * megabyte, cpuTime: 10, sessions: [session], at: now)
        resources.report = first
        controller.resourcesChanged()
        XCTAssertTrue(controller.currentRow(for: session.id) === row, "a reading rebuilt the row")
        XCTAssertEqual(row.shownResources, ["612 MB", "–"], "the first reading has no load to count from")

        resources.report = testReport(
            footprint: 1536 * megabyte, cpuTime: 12, sessions: [session], previous: first, at: now.addingTimeInterval(5)
        )
        controller.resourcesChanged()
        XCTAssertTrue(controller.currentRow(for: session.id) === row, "a reading rebuilt the row")
        XCTAssertEqual(row.shownResources, ["1.5 GB", "40%"], "two seconds of CPU over five is 40%")
        XCTAssertFalse(row.refreshResources(resources.figures(for: [session])[0]), "the same figures wrote again")
    }

    /// The label keeps one width whatever it reads, so a number that grows does not push the
    /// row past the name budget it was measured with.
    func testTheNumbersKeepTheirWidthAsTheyChange() throws {
        let row = HUDSessionRowView(
            snapshot: measuredSession(processID: 100), now: now, background: .graphite, lampScheme: LampScheme(),
            layout: Self.layout(.both), showsResources: true,
            resourceFigure: ResourceFigure(footprint: 9 * megabyte, cpuLoad: 0.01),
            onFocus: {}, dismissal: .notOffered(until: .distantFuture), onRemove: {})
        let narrow = row.fittingSize.width

        row.refreshResources(ResourceFigure(footprint: 1023 * megabyte, cpuLoad: 9.99))
        row.layoutSubtreeIfNeeded()

        XCTAssertEqual(row.fittingSize.width, narrow, accuracy: 0.5)
    }

    /// Room for every core of a large Mac is a digit in every row that few readings use. The
    /// column keeps room for three digits, and a load past them is written whole.
    func testTheLoadColumnKeepsRoomForThreeDigitsAndALargerLoadIsNotCut() throws {
        let row = HUDSessionRowView(
            snapshot: measuredSession(processID: 100), now: now, background: .graphite, lampScheme: LampScheme(),
            layout: Self.layout(.processor), showsResources: true,
            resourceFigure: ResourceFigure(footprint: 9 * megabyte, cpuLoad: 0.01),
            onFocus: {}, dismissal: .notOffered(until: .distantFuture), onRemove: {})
        let reserved = row.fittingSize.width

        row.refreshResources(ResourceFigure(footprint: 9 * megabyte, cpuLoad: 13))
        row.layoutSubtreeIfNeeded()

        XCTAssertEqual(row.shownResources, ["1300%"])
        XCTAssertGreaterThan(row.fittingSize.width, reserved + 0.5, "a load past 999% is cut to the reserved width")
    }

    func testSwitchingWatchingAddsAndRemovesThePartWithOneRebuild() throws {
        var resources = WidgetResources()
        let controller = try makeController(resourceStyle: .memory)
        defer { controller.shutdown() }
        controller.resources = { resources }
        let session = measuredSession(processID: 100)
        controller.render(WidgetState(sessions: [session]))
        let off = try XCTUnwrap(controller.currentRow(for: session.id))
        XCTAssertEqual(off.shownResources, [], "watching is off")

        resources.isWatching = true
        controller.resourcesChanged()
        let on = try XCTUnwrap(controller.currentRow(for: session.id))
        XCTAssertFalse(on === off, "the part appears only in a row built with it")
        XCTAssertEqual(on.shownResources, ["–"])

        controller.resourcesChanged()
        XCTAssertTrue(controller.currentRow(for: session.id) === on, "nothing was switched, and the row was rebuilt")

        resources.isWatching = false
        controller.resourcesChanged()
        XCTAssertEqual(try XCTUnwrap(controller.currentRow(for: session.id)).shownResources, [])
    }

    /// A session with no process known — closed, or never matched to one — has nothing a reading
    /// could give, and a dash waiting forever would say otherwise. Nor does a template without
    /// the part draw it.
    func testOnlyARowWithAProcessAndThePartDrawsIt() {
        let template = Self.layout(.memory)
        let noProcess = testSession(lastObservedAt: now)
        var closed = measuredSession(processID: 100)
        closed.phase = .sessionClosed

        XCTAssertFalse(
            HUDRowModel(snapshot: noProcess, now: now, layout: template, watchesResources: true).showsResources)
        XCTAssertFalse(HUDRowModel(snapshot: closed, now: now, layout: template, watchesResources: true).showsResources)
        XCTAssertFalse(
            HUDRowModel(snapshot: measuredSession(processID: 100), now: now, layout: .standard, watchesResources: true)
                .showsResources)
        XCTAssertTrue(
            HUDRowModel(snapshot: measuredSession(processID: 100), now: now, layout: template, watchesResources: true)
                .showsResources)
    }

    /// A Codex thread in ChatGPT.app has no process number — the agent is the app's shared
    /// process — and still gets its commands' figures, which are nothing while none runs.
    func testAThreadInTheAppIsMeasuredWithoutAProcessOfItsOwn() {
        var thread = testSession(source: .codex, phase: .executing, clientKind: .desktop, lastObservedAt: now)
        thread.agentProcessID = nil
        let template = Self.layout(.memory)
        let reading = testReport(footprint: megabyte, cpuTime: 0, sessions: [measuredSession(processID: 100)], at: now)
        let resources = WidgetResources(isWatching: true, showsInCard: true, report: reading)

        XCTAssertTrue(HUDRowModel(snapshot: thread, now: now, layout: template, watchesResources: true).showsResources)
        XCTAssertEqual(resources.figures(for: [thread])[0], ResourceFigure(footprint: 0, cpuLoad: nil))
        guard case let .measured(session, _, _) = resources.card(for: thread) else {
            return XCTFail("a reading that does not hold the thread says it runs nothing")
        }
        XCTAssertEqual(
            cardResourceLines(.measured(session, source: .codex)).first, "Commands only: memory 0 MB")
    }

    func testTheCardNamesTheTotalAndTheHeaviestParts() {
        let claude = SessionResources(
            sessionID: "claude:a",
            parts: [
                .init(part: .agent, usage: ResourceUsage(footprint: 237 * megabyte)),
                .init(part: .helper("plata-mcp"), usage: ResourceUsage(footprint: 238 * megabyte)),
                .init(part: .commands, usage: ResourceUsage(footprint: 6 * megabyte)),
                .init(part: .orphans, usage: ResourceUsage(footprint: 1 * megabyte)),
            ],
            total: ResourceUsage(footprint: 482 * megabyte, resident: 300 * megabyte),
            cpuLoad: 0.25)

        XCTAssertEqual(
            cardResourceLines(.measured(claude, source: .claude)),
            [
                "Memory 482 MB (300 MB in RAM) · CPU 25%",
                "plata-mcp 238 MB · agent 237 MB · commands 6 MB",
                "Subagents run inside the agent and count with it",
            ])
        XCTAssertEqual(
            cardResourceLines(.measured(claude, source: .codex)).count, 2,
            "Codex's subagents are threads of their own, with rows of their own")

        let alone = SessionResources(
            sessionID: "codex:b", parts: [.init(part: .agent, usage: ResourceUsage(footprint: 200 * megabyte))],
            total: ResourceUsage(footprint: 200 * megabyte, resident: 150 * megabyte))
        XCTAssertEqual(
            cardResourceLines(.measured(alone, source: .codex)), ["Memory 200 MB (150 MB in RAM)"],
            "one part is the total again, and no reading yet has a load")
    }

    /// The decision 5 of the proposal: a thread's commands alone, said as such, rather than a
    /// figure that reads like a light session beside Claude's.
    func testACodexThreadInTheAppSaysItHoldsOnlyItsCommands() {
        let thread = SessionResources(
            sessionID: "codex:t", parts: [.init(part: .commands, usage: ResourceUsage(footprint: 43 * megabyte))],
            total: ResourceUsage(footprint: 43 * megabyte), cpuLoad: 0.03)

        XCTAssertEqual(
            cardResourceLines(.measured(thread, source: .codex)),
            ["Commands only: memory 43 MB · CPU 3%", "The agent itself runs inside the app"])
        XCTAssertEqual(cardResourceLines(.notRead), ["Memory and CPU: not read yet"])
    }

    /// A thread's card ends with what the whole app uses; a session with a process of its own
    /// never speaks of the app.
    func testAThreadsCardEndsWithTheWholeApplicationsFigure() {
        var thread = testSession(source: .codex, phase: .executing, clientKind: .desktop, lastObservedAt: now)
        thread.agentProcessID = nil
        let claude = measuredSession(processID: 100)
        let report = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: now,
                processes: [
                    SampledProcess(processID: 100, parentProcessID: 1, name: "claude", footprint: 300 * megabyte),
                    SampledProcess(processID: 400, parentProcessID: 1, name: "ChatGPT", footprint: 200 * megabyte),
                    SampledProcess(processID: 500, parentProcessID: 400, name: "codex", footprint: 926 * megabyte),
                ],
                hosts: [SharedAgentHost(processID: 500, source: .codex)],
                applications: [DesktopApplication(processID: 400, name: "ChatGPT.app")]),
            sessions: [thread, claude], previous: nil)
        let resources = WidgetResources(isWatching: true, showsInCard: true, report: report)

        XCTAssertEqual(
            resources.card(for: thread).map(cardResourceLines)?.last,
            "The app with all its chats: memory 1.1 GB")
        guard case .measured(_, source: .claude, application: nil)? = resources.card(for: claude) else {
            return XCTFail("a session with a process of its own is measured without the app")
        }
    }

    /// A terminal's thread runs in a server that is no part of ChatGPT.app: its card names the
    /// server, and the application's figure leaves both out.
    func testAThreadInTheSharedServerSpeaksOfTheServerAndNotOfTheApplication() {
        var thread = testSession(source: .codex, phase: .executing, clientKind: .cli, lastObservedAt: now)
        thread.sharedHostProcessID = 600
        let label = thread.facts.transcriptLabel
        let report = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: now,
                processes: [
                    SampledProcess(processID: 400, parentProcessID: 1, name: "ChatGPT", footprint: 200 * megabyte),
                    SampledProcess(processID: 600, parentProcessID: 1, name: "codex", footprint: 300 * megabyte),
                    SampledProcess(
                        processID: 601, parentProcessID: 600, name: "go", footprint: 70 * megabyte,
                        markers: [SessionMarker(source: .codex, label: label)]),
                ],
                hosts: [SharedAgentHost(processID: 600, source: .codex, inApplication: false)],
                applications: [DesktopApplication(processID: 400, name: "ChatGPT.app")]),
            sessions: [thread], previous: nil)
        let resources = WidgetResources(isWatching: true, showsInCard: true, report: report)

        XCTAssertEqual(
            resources.card(for: thread).map(cardResourceLines),
            ["Commands only: memory 70 MB", "The agent itself runs in Codex's shared server"])
        XCTAssertEqual(report.codexApplication?.footprint, 200 * megabyte)

        var idle = thread
        idle.sharedHostProcessID = 700
        XCTAssertEqual(
            WidgetResources(
                isWatching: true, showsInCard: true,
                report: testReport(footprint: megabyte, cpuTime: 1, sessions: [], at: now)
            ).figures(for: [idle])[0], ResourceFigure(footprint: 0, cpuLoad: nil))
    }

    func testTheCardSaysNothingUnlessWatchingAndItsSwitchAreOn() {
        let session = measuredSession(processID: 100)
        let reading = testReport(footprint: 612 * megabyte, cpuTime: 1, sessions: [session], at: now)

        XCTAssertNil(WidgetResources(isWatching: false, showsInCard: true, report: reading).card(for: session))
        XCTAssertNil(WidgetResources(isWatching: true, showsInCard: false, report: reading).card(for: session))
        XCTAssertNil(
            WidgetResources(isWatching: true, showsInCard: true, report: reading)
                .card(for: testSession(lastObservedAt: now)),
            "no process, nothing to read")
        XCTAssertEqual(WidgetResources(isWatching: true, showsInCard: true).card(for: session), .notRead)
        guard case .measured = WidgetResources(isWatching: true, showsInCard: true, report: reading).card(for: session)
        else {
            return XCTFail("a reading that holds the session is its card's")
        }
        let text = hoverCardText(
            for: session, now: now, layout: .standard,
            resources: WidgetResources(isWatching: true, showsInCard: true, report: reading).card(for: session))
        XCTAssertTrue(text.contains("Memory 612 MB"), text)
    }

    /// The card is read now, so it asks for a reading now rather than showing one up to five
    /// seconds old.
    func testOpeningACardAsksForAFreshReading() throws {
        var asked = 0
        let controller = try makeController(resourceStyle: .memory)
        defer { controller.shutdown() }
        controller.resources = { WidgetResources(isWatching: true, showsInCard: true) }
        controller.wantsFreshResources = { asked += 1 }
        let session = measuredSession(processID: 100)
        controller.render(WidgetState(sessions: [session]))
        let row = try XCTUnwrap(controller.currentRow(for: session.id))

        controller.hoverChanged(row, isInside: true)
        controller.showHoverCard(for: session.id)

        XCTAssertEqual(asked, 1)
        XCTAssertTrue(try XCTUnwrap(controller.visibleHoverCardText).contains("Memory and CPU: not read yet"))
    }

    func testThePartStaysSwitchableAndSaysWhyItDrawsNothingWhileWatchingIsOff() {
        let template = Self.layout(.memory)
        XCTAssertEqual(
            RowPartList.note(for: .resources, in: template, watchesResources: false),
            "off: turn on watching in Resources")
        XCTAssertEqual(
            RowPartList.note(for: .resources, in: template, watchesResources: true), "while its process runs")
        XCTAssertEqual(
            RowPartText.layout(template, choosing: 2, for: .resources).resourceStyle, .both)
        XCTAssertEqual(RowPartText.variantIndex(of: .resources, in: template.changing(resourceStyle: .processor)), 1)
    }

    // MARK: - Fixtures

    private static func layout(_ style: RowLayout.ResourceStyle) -> RowLayout {
        RowLayout.standard.changing(parts: RowLayout.standard.parts + [.resources], resourceStyle: style)
    }

    private func measuredSession(processID: Int32) -> SessionSnapshot {
        testSession(title: "меряем", phase: .executing, agentProcessID: processID, lastObservedAt: now)
    }

    private func makeController(resourceStyle: RowLayout.ResourceStyle) throws -> HUDPanelController {
        let preferences = try isolatedPreferences()
        let frameStore = HUDFrameStore(preferences: preferences)
        preferences.seed(frameStore.defaultValues)
        let rowLayouts = RowLayoutStore(preferences: preferences)
        rowLayouts.setLayout(Self.layout(resourceStyle))
        let controller = HUDPanelController(
            reach: { _ in .nowhere },
            focus: { _ in .nothingRaised },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            frameStore: frameStore,
            settings: WidgetSettingsStore(preferences: preferences),
            rowLayouts: rowLayouts
        )
        controller.showWindow(nil)
        return controller
    }
}
