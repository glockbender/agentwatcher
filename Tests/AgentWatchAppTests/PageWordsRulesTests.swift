import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// The words of the Resources and Usage pages and of the question before an agent is ended, as the
/// bridge brings them from the core. What is expected is written out here.
@MainActor
final class PageWordsRulesTests: XCTestCase {
    private let megabyte: UInt64 = 1 << 20

    func testTheResourcesPagesWords() {
        let words = PageWordsRules.resources
        XCTAssertEqual(words.watchSwitch, "Watch what agents use")
        XCTAssertEqual(
            words.watchNote,
            "Every 5 seconds while a session is open, Agent Watch reads the memory and processor time of "
                + "each agent and of everything it started: MCP servers, commands, and what they left running.")
        XCTAssertEqual(words.showHeader, "Show")
        XCTAssertEqual(words.menuSwitch, "Beside the menu's summary")
        XCTAssertEqual(words.cardSwitch, "In a widget row's card")
        XCTAssertEqual(words.showNoteOn, "A row shows its own figures as a part: add Memory & CPU in Rows.")
        XCTAssertEqual(words.showNoteOff, "Turn on watching above to show the figures.")
        XCTAssertEqual(words.machineHeader, "This Mac now")
        XCTAssertEqual(
            words.machineNote,
            "Memory is what Activity Monitor shows for each process, and the parts can add up to more than "
                + "is in use when memory is compressed or swapped. CPU counts one busy core as 100%, as "
                + "Activity Monitor does.")
        XCTAssertEqual(
            words.titles,
            [
                "Memory in use", "CPU", "Agents", "Claude and ChatGPT apps", "Agent Watch", "Left by closed sessions",
                "Everything else",
            ])
    }

    func testAReadingIsPutInWordsWithThePersonsOwnDates() {
        let at = Date(timeIntervalSince1970: 1_795_210_525)
        let limits = AgentUsageLimits(
            source: .codex, fiveHour: UsageWindow(usedPercentage: 37.7, resetsAt: at),
            sevenDay: UsageWindow(usedPercentage: 4), observedAt: at)
        XCTAssertEqual(
            PageWordsCore.usageReading(of: limits, date: { _ in "a date" })?.windows,
            [
                ["5 hours", "62.3% remaining at reading", "Renewal a date"],
                ["7 days", "96% remaining at reading", "Renewal unknown"],
            ])
        XCTAssertEqual(
            PageWordsCore.tokens(inChat: nil, count: 1_234_567),
            "Tokens in the observed chat at this reading: 1,234,567")
    }

    func testTheUsagePagesWords() {
        let words = PageWordsRules.usage
        XCTAssertEqual(words.title, "Usage by profile")
        XCTAssertEqual(words.refresh, "Refresh")
        XCTAssertEqual(
            words.profileNote,
            "Each profile is a local agent folder. Its last reading may belong to a previous sign-in.")
        XCTAssertEqual(
            words.codexNotes,
            [
                "transcriptsOff": "Transcript reading is off in General settings.",
                "reading": "Reading this profile’s transcripts…",
                "none": "No dated quota found in observed chats in this profile.",
            ])
    }

    /// The first reading and the one five seconds later, with the machine's memory read and without.
    func testTheResourcesLinesOfEachReport() throws {
        let start = Date(timeIntervalSince1970: 1_000_000)
        func table(at seconds: TimeInterval, machine: Bool) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds),
                processes: [
                    SampledProcess(
                        processID: 100, parentProcessID: 1, name: "claude", footprint: 300 * megabyte,
                        cpuTime: 10 + seconds / 2)
                ],
                agentWatch: ResourceUsage(footprint: 83 * megabyte, cpuTime: 1 + seconds / 100, processCount: 1),
                machine: machine
                    ? MachineMemory(physical: 48 << 30, used: 10 << 30, swapUsed: 0, swapTotal: 0, pressure: .normal)
                    : nil,
                processor: machine
                    ? ProcessorTicks(busy: 1000 + UInt64(seconds) * 200, total: 4000 + UInt64(seconds) * 800, cores: 4)
                    : nil)
        }
        let row = SessionSnapshot(
            id: SessionSnapshot.id(source: .claude, sessionLabel: "a"), source: .claude, arrivalIndex: 0,
            phase: .idle, lastObservedAt: start, agentProcessID: 100)
        for (machine, values) in [
            (
                true,
                [
                    ["10.0 GB of 48.0 GB", "Reading…", "300 MB", "Not running", "83 MB", "0 MB", "9.6 GB"],
                    [
                        "10.0 GB of 48.0 GB", "100% of 400%", "300 MB · 50% CPU", "Not running", "83 MB · 1% CPU",
                        "0 MB", "9.6 GB · 49% CPU",
                    ],
                ]
            ),
            (
                false,
                [
                    ["Not read", "Not read", "300 MB", "Not read", "83 MB", "0 MB", "Not read"],
                    ["Not read", "Not read", "300 MB · 50% CPU", "Not read", "83 MB · 1% CPU", "0 MB", "Not read"],
                ]
            ),
        ] {
            let first = ResourceAttribution.report(
                table: table(at: 0, machine: machine), sessions: [row], previous: nil)
            let second = ResourceAttribution.report(
                table: table(at: 5, machine: machine), sessions: [row], previous: first)
            for (report, expected) in zip([first, second], values) {
                for isReading in [true, false] {
                    let lines = try XCTUnwrap(
                        PageWordsCore.resourcesLines(report: report, isOn: true, isReading: isReading))
                    XCTAssertEqual(lines.map(\.title), ResourcesPane.titles)
                    XCTAssertEqual(lines.map(\.value), expected, "machine: \(machine) reading: \(isReading)")
                }
                XCTAssertEqual(
                    PageWordsCore.resourcesLines(report: report, isOn: false, isReading: true)?.map(\.value),
                    Array(repeating: "Off", count: 7))
            }
        }
    }

    /// A report the core did not count has nothing to send it: the lines stay where they are,
    /// without figures.
    func testAReportTheCoreDidNotCountLeavesTheLinesEmpty() {
        let report = ResourceReport(sampledAt: Date(timeIntervalSince1970: 1_000_000))
        XCTAssertNil(PageWordsCore.resourcesLines(report: report, isOn: true, isReading: true), "no basis to send")
        XCTAssertEqual(ResourcesPane.lines(report: report, isOn: true).map(\.title), ResourcesPane.titles)
        XCTAssertEqual(Set(ResourcesPane.lines(report: report, isOn: true).map(\.value)), [""])
        XCTAssertEqual(Set(ResourcesPane.lines(report: report, isOn: false).map(\.value)), ["Off"])
    }

    func testWhatAFolderShows() {
        for has in [true, false] {
            for loading in [true, false] {
                XCTAssertEqual(
                    PageWordsCore.codexStatus(readsTranscripts: false, hasUsage: has, loading: loading),
                    "transcriptsOff")
            }
        }
        XCTAssertEqual(PageWordsCore.codexStatus(readsTranscripts: true, hasUsage: true, loading: true), "found")
        XCTAssertEqual(PageWordsCore.codexStatus(readsTranscripts: true, hasUsage: true, loading: false), "found")
        XCTAssertEqual(PageWordsCore.codexStatus(readsTranscripts: true, hasUsage: false, loading: true), "reading")
        XCTAssertEqual(PageWordsCore.codexStatus(readsTranscripts: true, hasUsage: false, loading: false), "none")

        let elsewhere = "Claude quota is available for the default profile."
        XCTAssertEqual(PageWordsCore.claudeNote(isDefaultFolder: false, hasReading: true), elsewhere)
        XCTAssertEqual(PageWordsCore.claudeNote(isDefaultFolder: false, hasReading: false), elsewhere)
        XCTAssertEqual(
            PageWordsCore.claudeNote(isDefaultFolder: true, hasReading: false),
            "No quota recorded for the default profile.")
        XCTAssertNil(PageWordsCore.claudeNote(isDefaultFolder: true, hasReading: true))
    }

    func testTheQuestionBeforeEndingAnAgent() {
        let names: [(String?, closed: String, run: String)] = [
            (nil, "This session", "This run"), ("", "“”", "“”"),
            ("Nightly check", "“Nightly check”", "“Nightly check”"),
            ("Документация проекта", "“Документация проекта”", "“Документация проекта”"),
            (
                "a \"quoted\" \\ name\nover 2 lines 🙂", "“a \"quoted\" \\ name\nover 2 lines 🙂”",
                "“a \"quoted\" \\ name\nover 2 lines 🙂”"
            ),
        ]
        for (name, closed, run) in names {
            let terminal = EndAgentReason.closedTerminal.words(naming: name)
            XCTAssertEqual(terminal.heading, "Broken session")
            XCTAssertEqual(
                terminal.explanation,
                "\(closed): its terminal is gone, but the agent still runs. End it? The conversation is kept.")
            XCTAssertEqual(terminal.shortQuestion, "Broken session. End it?")
            XCTAssertEqual([terminal.cancel, terminal.end], ["Cancel", "End"])

            let headless = EndAgentReason.headlessRun.words(naming: name)
            XCTAssertEqual(headless.heading, "Headless run")
            XCTAssertEqual(
                headless.explanation,
                "\(run): a program started it, and it has no window. End it? Its transcript is kept.")
            XCTAssertEqual(headless.shortQuestion, "Headless run. End it?")
        }
    }
}
