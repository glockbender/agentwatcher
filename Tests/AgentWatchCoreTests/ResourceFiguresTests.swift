import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

/// The figure the menu shows beside its summary, and how every figure is written.
final class ResourceFiguresTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_000_000)
    private let megabyte: UInt64 = 1 << 20

    /// Rows and hosts with everything they run count; an orphan that names a closed row does
    /// not — it belongs to no agent the person can see.
    func testAgentsFigureHoldsRowsAndHostsAndLeavesOutWhatNoRowAnswersTo() {
        let closed = SessionMarker(source: .claude, label: "gone")
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 300),
                process(101, parent: 100, "plata-mcp", megabytes: 200),
                process(500, parent: 1, "codex", megabytes: 1000),
                process(501, parent: 500, "plata-mcp", megabytes: 400, workingDirectory: "/p"),
                process(900, parent: 1, "node", megabytes: 700, markers: [closed]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.agents.footprint, 1900 * megabyte)
        XCTAssertEqual(report.totals.unattributed.footprint, 700 * megabyte)
        XCTAssertNil(report.agents.cpuLoad, "the first report has nothing to count load from")
    }

    func testAgentsLoadIsEveryRowsAndHostsLoadTogether() throws {
        let sessions = [row("a", processID: 100)]
        let hosts = [SharedAgentHost(processID: 500, source: .codex)]
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [process(100, parent: 1, "claude", cpu: 10), process(500, parent: 1, "codex", cpu: 50)],
                hosts: hosts),
            sessions: sessions, previous: nil)

        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [process(100, parent: 1, "claude", cpu: 12), process(500, parent: 1, "codex", cpu: 55)],
                hosts: hosts),
            sessions: sessions, previous: first)

        XCTAssertEqual(try XCTUnwrap(second.agents.cpuLoad), 1.4, accuracy: 0.0001)
    }

    func testAgentWatchCountsItsOwnLoadApartFromTheAgents() throws {
        func table(at seconds: TimeInterval, ownTime: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds), processes: [],
                agentWatch: ResourceUsage(footprint: 83 * megabyte, cpuTime: ownTime, processCount: 1))
        }
        let first = ResourceAttribution.report(table: table(at: 0, ownTime: 100), sessions: [], previous: nil)

        let second = ResourceAttribution.report(table: table(at: 5, ownTime: 100.1), sessions: [], previous: first)

        XCTAssertNil(first.agentWatchLoad)
        XCTAssertEqual(try XCTUnwrap(second.agentWatchLoad), 0.02, accuracy: 0.0001)
        XCTAssertEqual(second.agents.footprint, 0, "Agent Watch is not one of the agents")
    }

    /// Claude.app runs its agents' sessions and its own chat under one tree. A session there is
    /// its row's; everything else under the application — windows, the chat's MCP servers — is
    /// the application's, from each of its processes under `launchd`.
    func testApplicationKeepsWhatNoRowClaimsAndRowsUnderItStayTheirs() throws {
        let claude = DesktopApplication(processID: 50, name: "Claude.app")
        let crashHandler = DesktopApplication(processID: 60, name: "Claude.app")
        func table(at seconds: TimeInterval, appTime: TimeInterval, busy: UInt64, total: UInt64) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds),
                processes: [
                    process(50, parent: 1, "Claude", megabytes: 600, cpu: appTime),
                    process(51, parent: 50, "disclaimer", megabytes: 1),
                    process(52, parent: 51, "plata-mcp", megabytes: 200),
                    process(53, parent: 50, "disclaimer", megabytes: 1),
                    process(100, parent: 53, "claude", megabytes: 300),
                    process(101, parent: 100, "plata-mcp", megabytes: 200),
                    process(60, parent: 1, "chrome_crashpad_handler", megabytes: 3),
                ],
                applications: [claude, crashHandler],
                agentWatch: ResourceUsage(footprint: 80 * megabyte, cpuTime: 1, processCount: 1),
                machine: MachineMemory(
                    physical: 48 << 30, used: 10 << 30, swapUsed: 0, swapTotal: 0, pressure: .normal),
                processor: ProcessorTicks(busy: busy, total: total, cores: 10))
        }
        let sessions = [row("a", processID: 100)]
        let first = ResourceAttribution.report(
            table: table(at: 0, appTime: 10, busy: 1000, total: 4000), sessions: sessions, previous: nil)

        let second = ResourceAttribution.report(
            table: table(at: 5, appTime: 11, busy: 1300, total: 5000), sessions: sessions, previous: first)

        XCTAssertEqual(second.sessions["claude:a"]?.total.footprint, 500 * megabyte)
        XCTAssertEqual(second.applications.map(\.name), ["Claude.app"])
        XCTAssertEqual(second.applications.first?.total.footprint, 805 * megabyte)
        XCTAssertEqual(second.applications.first?.total.processCount, 5)
        XCTAssertEqual(try XCTUnwrap(second.applications.first?.cpuLoad), 0.2, accuracy: 0.0001)

        let machine = try XCTUnwrap(second.machineFigure)
        XCTAssertEqual(try XCTUnwrap(machine.load), 3, accuracy: 0.0001, "300 of 1000 ticks busy on 10 cores")
        XCTAssertEqual(machine.applications.footprint, 805 * megabyte)
        XCTAssertEqual(
            machine.agents.footprint + machine.applications.footprint + (machine.agentWatch?.footprint ?? 0)
                + machine.leftBehind.footprint + machine.everythingElse.footprint,
            machine.used, "the parts add up to what is in use")
    }

    /// Compressed and swapped memory count whole in a footprint, so the parts can outgrow what
    /// is in use; the rest is then nothing, never a wrapped-around number.
    func testEverythingElseIsNothingWhenThePartsOutgrowWhatIsInUse() throws {
        let table = ProcessTable(
            sampledAt: start,
            processes: [process(100, parent: 1, "claude", megabytes: 3000)],
            machine: MachineMemory(physical: 8 << 30, used: 2 << 30, swapUsed: 0, swapTotal: 0, pressure: .warning))

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(try XCTUnwrap(report.machineFigure).everythingElse.footprint, 0)
        XCTAssertNil(report.machineFigure?.load)
    }

    /// A session's figure is its total, and a session with the agent's own process says so. The
    /// name is the core's case of the same name; which parts are the heaviest is checked there only.
    func testHeaviestPartsSkipWhatHoldsNoMemoryAndKeepOneOrderForTies() {
        let session = SessionResources(
            sessionID: "claude:a",
            parts: [
                .agent: ResourceUsage(footprint: 237 * megabyte),
                .helper("plata-mcp"): ResourceUsage(footprint: 238 * megabyte),
                .helper("github"): ResourceUsage(footprint: 6 * megabyte),
                .commands: ResourceUsage(footprint: 6 * megabyte),
                .finishedCommands: ResourceUsage(cpuTime: 40),
            ],
            total: ResourceUsage(footprint: 487 * megabyte),
            cpuLoad: 0.3)

        XCTAssertEqual(session.figure, ResourceFigure(footprint: 487 * megabyte, cpuLoad: 0.3))
        XCTAssertTrue(session.hasAgentProcess)
    }

    /// A Codex thread in ChatGPT.app has only its commands: the agent is the app's process.
    func testAThreadWithoutItsOwnAgentProcessSaysSo() {
        let thread = SessionResources(
            sessionID: "codex:t", parts: [.commands: ResourceUsage(footprint: 43 * megabyte)],
            total: ResourceUsage(footprint: 43 * megabyte))
        XCTAssertFalse(thread.hasAgentProcess)
    }

    func testFiguresAreWrittenAsActivityMonitorWritesThem() {
        XCTAssertEqual(ResourceFormat.percent(1.4), "140%")
        XCTAssertEqual(ResourceFormat.memory(830 * megabyte), "830 MB")
        XCTAssertEqual(ResourceFormat.memory(3482 * megabyte), "3.4 GB")
        XCTAssertEqual(ResourceFormat.load(1.4), "140% CPU")
        XCTAssertEqual(ResourceFormat.load(-0.1), "0% CPU")
        XCTAssertEqual(
            ResourceFormat.short(ResourceFigure(footprint: 3482 * megabyte, cpuLoad: 1.4)), "3.4 GB · 140% CPU")
        XCTAssertEqual(ResourceFormat.short(ResourceFigure(footprint: 830 * megabyte, cpuLoad: nil)), "830 MB")
        XCTAssertEqual(
            ResourceFormat.spoken(ResourceFigure(footprint: 830 * megabyte, cpuLoad: 0.25)),
            "Agents use 830 MB of memory and 25% CPU")
        XCTAssertEqual(ResourceFormat.share(3.1, of: 14), "310% of 1400%")
        let machine = MachineFigure(
            physical: 48 << 30, used: 38298 * megabyte, swapUsed: 5 << 30, pressure: .warning, cores: 14, load: 3.1,
            agents: ResourceFigure(footprint: 0, cpuLoad: nil),
            applications: ResourceFigure(footprint: 0, cpuLoad: nil),
            agentWatch: nil, leftBehind: ResourceFigure(footprint: 0, cpuLoad: nil),
            everythingElse: ResourceFigure(footprint: 0, cpuLoad: nil))
        XCTAssertEqual(ResourceFormat.memoryInUse(machine), "37.4 GB of 48.0 GB · 5.0 GB swap · pressure high")
    }

    /// What a session runs is the agent's weight as much as the agent's own process: its
    /// commands and what it left running count beside the figure in the menu.
    func testTheAgentsFigureCountsCommandsAndWhatALiveRowLeftRunning() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 300),
                process(101, parent: 100, "zsh", megabytes: 20),
                process(200, parent: 1, "node", megabytes: 50, markers: [SessionMarker(source: .claude, label: "a")]),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.agents.footprint, 370 * megabyte)
    }

    func testAMachineWhoseMemoryInUseCouldNotBeReadHasNoFigure() {
        func table(_ machine: MachineMemory?) -> ProcessTable {
            ProcessTable(sampledAt: start, processes: [], machine: machine)
        }
        let unread = MachineMemory(physical: 48 << 30, used: nil, swapUsed: 0, swapTotal: 0, pressure: nil)

        XCTAssertNil(ResourceAttribution.report(table: table(nil), sessions: [], previous: nil).machineFigure)
        XCTAssertNil(ResourceAttribution.report(table: table(unread), sessions: [], previous: nil).machineFigure)
    }

    /// The Resources page shows who the machine's load and memory go to. What nobody is counted
    /// for is the rest, so every part named takes its share off it.
    func testTheMachinesLoadAndMemoryAreSplitBetweenEveryPartAndTheRest() throws {
        // 300 of 1000 ticks busy on 10 cores: three cores.
        let machine = try machineBetween(
            Reading(agent: 10, application: 20, agentWatch: 1, busyTicks: 1000),
            Reading(agent: 12, application: 21, agentWatch: 1.5, busyTicks: 1300))

        XCTAssertEqual(try XCTUnwrap(machine.load), 3, accuracy: 0.0001)
        XCTAssertEqual(try XCTUnwrap(machine.agents.cpuLoad), 0.4, accuracy: 0.0001)
        XCTAssertEqual(try XCTUnwrap(machine.applications.cpuLoad), 0.2, accuracy: 0.0001)
        XCTAssertEqual(try XCTUnwrap(machine.agentWatch?.cpuLoad), 0.1, accuracy: 0.0001)
        XCTAssertEqual(try XCTUnwrap(machine.everythingElse.cpuLoad), 2.3, accuracy: 0.0001)
        XCTAssertEqual(machine.leftBehind, ResourceFigure(footprint: 700 * megabyte, cpuLoad: nil))
        XCTAssertEqual(machine.everythingElse.footprint, (10 << 30) - (300 + 600 + 80 + 700) * megabyte)
        XCTAssertEqual(machine.cores, 10)
        XCTAssertEqual(machine.swapUsed, 2 << 30)
        XCTAssertEqual(machine.pressure, .critical)
    }

    /// The processes' time and the machine's ticks are read at different instants, so the parts
    /// can outgrow the whole; the rest is then idle, never a load below nothing.
    func testTheRestOfTheLoadIsNothingWhenThePartsOutgrowTheMachines() throws {
        // 20 of 1000 ticks busy on 10 cores: a fifth of a core, and the agent alone used more.
        let machine = try machineBetween(
            Reading(agent: 10, application: 20, agentWatch: 1, busyTicks: 1000),
            Reading(agent: 12, application: 20, agentWatch: 1, busyTicks: 1020))

        XCTAssertEqual(try XCTUnwrap(machine.load), 0.2, accuracy: 0.0001)
        XCTAssertEqual(machine.everythingElse.cpuLoad, 0)
    }

    func testAFigureLeavesOutWhatThereIsNothingToSayAbout() {
        XCTAssertEqual(ResourceFormat.memory(1023 * megabyte), "1023 MB")
        XCTAssertEqual(ResourceFormat.memory(1024 * megabyte), "1.0 GB")
        XCTAssertEqual(ResourceFormat.share(3.1, of: nil), "310%")
        XCTAssertEqual(
            ResourceFormat.spoken(ResourceFigure(footprint: 830 * megabyte, cpuLoad: nil)),
            "Agents use 830 MB of memory")
        XCTAssertEqual(ResourceFormat.memoryInUse(machine(swapUsed: 0, pressure: .normal)), "37.4 GB of 48.0 GB")
        XCTAssertEqual(ResourceFormat.memoryInUse(machine(swapUsed: 0, pressure: nil)), "37.4 GB of 48.0 GB")
        XCTAssertEqual(
            ResourceFormat.memoryInUse(machine(swapUsed: 0, pressure: .critical)),
            "37.4 GB of 48.0 GB · pressure critical")
    }

    func testEveryPartOfASessionHasANameACardCanShow() {
        let names = [ResourcePart.agent, .helper("plata-mcp"), .commands, .finishedCommands, .orphans]
            .map { ResourceFormat.name(of: $0) }

        XCTAssertEqual(names, ["agent", "plata-mcp", "commands", "finished commands", "left running"])
    }

    /// A machine with 37.4 of its 48 GB in use.
    private func machine(swapUsed: UInt64, pressure: MemoryPressure?) -> MachineFigure {
        let nothing = ResourceFigure(footprint: 0, cpuLoad: nil)
        return MachineFigure(
            physical: 48 << 30, used: 38298 * megabyte, swapUsed: swapUsed, pressure: pressure, cores: 14, load: 3.1,
            agents: nothing, applications: nothing, agentWatch: nil, leftBehind: nothing, everythingElse: nothing)
    }

    /// The processor time each had used at one reading, and the machine's busy ticks.
    private struct Reading {
        let agent: TimeInterval
        let application: TimeInterval
        let agentWatch: TimeInterval
        let busyTicks: UInt64
    }

    /// The machine's figure from two readings five seconds and 1000 ticks apart. The machine has
    /// ten cores, 10 of its 48 GB in use, 2 GB of swap and critical pressure; on it are an agent
    /// of 300 MB, a desktop application of 600 MB, Agent Watch with 80 MB, and 700 MB a closed
    /// session left.
    private func machineBetween(_ before: Reading, _ now: Reading) throws -> MachineFigure {
        func table(at seconds: TimeInterval, _ reading: Reading, total: UInt64) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds),
                processes: [
                    process(100, parent: 1, "claude", megabytes: 300, cpu: reading.agent),
                    process(50, parent: 1, "Claude", megabytes: 600, cpu: reading.application),
                    process(
                        900, parent: 1, "node", megabytes: 700, markers: [SessionMarker(source: .claude, label: "gone")]
                    ),
                ],
                applications: [DesktopApplication(processID: 50, name: "Claude.app")],
                agentWatch: ResourceUsage(footprint: 80 * megabyte, cpuTime: reading.agentWatch, processCount: 1),
                machine: MachineMemory(
                    physical: 48 << 30, used: 10 << 30, swapUsed: 2 << 30, swapTotal: 4 << 30, pressure: .critical),
                processor: ProcessorTicks(busy: reading.busyTicks, total: total, cores: 10))
        }
        let sessions = [row("a", processID: 100)]
        let first = ResourceAttribution.report(
            table: table(at: 0, before, total: 4000), sessions: sessions, previous: nil)
        let second = ResourceAttribution.report(
            table: table(at: 5, now, total: 5000), sessions: sessions, previous: first)
        return try XCTUnwrap(second.machineFigure, "the memory in use is known")
    }

    /// The case of the core's `codex_application`: the window, the server with its MCP server and
    /// the thread's command are one application to a person; Claude's application, a Codex in a
    /// terminal and its commands are not that one.
    func testCodexApplicationIsItsWindowsItsServerAndItsChatsCommands() throws {
        let sessions = [
            row("t1", source: .codex, processID: nil), row("cli", source: .codex, processID: 700),
            row("a", processID: 100),
        ]
        func table(at seconds: TimeInterval, busy: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds),
                processes: [
                    process(50, parent: 1, "Claude", megabytes: 900),
                    process(100, parent: 50, "claude", megabytes: 300),
                    process(400, parent: 1, "ChatGPT", megabytes: 200, cpu: busy),
                    process(500, parent: 400, "codex", megabytes: 1000, cpu: busy),
                    process(501, parent: 500, "plata-mcp", megabytes: 400),
                    process(502, parent: 500, "zsh", megabytes: 2),
                    process(
                        503, parent: 502, "go", megabytes: 40, cpu: busy,
                        markers: [SessionMarker(source: .codex, label: "t1")]),
                    process(700, parent: 1, "codex", megabytes: 150),
                    process(701, parent: 700, "zsh", megabytes: 7),
                ],
                hosts: [SharedAgentHost(processID: 500, source: .codex)],
                applications: [
                    DesktopApplication(processID: 50, name: "Claude.app"),
                    DesktopApplication(processID: 400, name: "ChatGPT.app"),
                ])
        }
        let first = ResourceAttribution.report(table: table(at: 0, busy: 0), sessions: sessions, previous: nil)
        XCTAssertEqual(first.codexApplication, ResourceFigure(footprint: 1642 * megabyte, cpuLoad: nil))

        let second = ResourceAttribution.report(table: table(at: 5, busy: 1), sessions: sessions, previous: first)
        let whole = try XCTUnwrap(second.codexApplication)
        XCTAssertEqual(whole.footprint, 1642 * megabyte)
        XCTAssertEqual(try XCTUnwrap(whole.cpuLoad), 0.6, accuracy: 0.0001)
    }

    func testCodexApplicationIsUnknownWhileItDoesNotRun() {
        let table = ProcessTable(
            sampledAt: start, processes: [process(700, parent: 1, "codex", megabytes: 150)])
        let sessions = [row("cli", source: .codex, processID: 700)]

        XCTAssertNil(ResourceAttribution.report(table: table, sessions: sessions, previous: nil).codexApplication)
    }

    private func row(_ label: String, source: AgentSource = .claude, processID: Int32?) -> SessionSnapshot {
        SessionSnapshot(
            id: SessionSnapshot.id(source: source, sessionLabel: label),
            source: source,
            arrivalIndex: 0,
            phase: .idle,
            lastObservedAt: start,
            agentProcessID: processID
        )
    }

    private func process(
        _ processID: Int32,
        parent: Int32,
        _ name: String,
        megabytes: UInt64 = 0,
        cpu: TimeInterval = 0,
        markers: [SessionMarker] = [],
        workingDirectory: String? = nil
    ) -> SampledProcess {
        SampledProcess(
            processID: processID, parentProcessID: parent, name: name, footprint: megabytes * megabyte,
            cpuTime: cpu, markers: markers, workingDirectory: workingDirectory)
    }
}
