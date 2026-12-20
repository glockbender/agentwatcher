import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The Resources and Usage pages and the question before an agent is ended take their words
/// from the core; a core that does not answer leaves the words this app wrote before. The two
/// must say the same. Every comparison asks `PageWordsCore` itself, not the app's wrapper, which
/// would take the fallback silently.
@MainActor
final class PageWordsRulesTests: XCTestCase {
    private let megabyte: UInt64 = 1 << 20

    func testThePagesWordsAreTheOnesTheAppWrote() throws {
        XCTAssertEqual(try XCTUnwrap(PageWordsCore.resourcesWords()), PageWordsRules.unansweredResources)
        XCTAssertEqual(try XCTUnwrap(PageWordsCore.usageWords()), PageWordsRules.unansweredUsage)
    }

    func testTheResourcesLinesAreCountedAsTheAppCountedThem() throws {
        let start = Date(timeIntervalSince1970: 1_000_000)
        func table(at seconds: TimeInterval, machine: Bool, applications: Bool) -> ProcessTable {
            ProcessTable(
                sampledAt: start.addingTimeInterval(seconds),
                processes: [
                    SampledProcess(
                        processID: 100, parentProcessID: 1, name: "claude", footprint: 300 * megabyte,
                        cpuTime: 10 + seconds / 2)
                ],
                applications: applications ? [DesktopApplication(processID: 200, name: "Claude")] : [],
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
        var reports: [ResourceReport?] = [nil]
        for machine in [true, false] {
            for applications in [true, false] {
                let first = ResourceAttribution.report(
                    table: table(at: 0, machine: machine, applications: applications), sessions: [row], previous: nil)
                reports += [
                    first,
                    ResourceAttribution.report(
                        table: table(at: 5, machine: machine, applications: applications), sessions: [row],
                        previous: first),
                ]
            }
        }
        for report in reports {
            for (isOn, isReading) in [(true, true), (true, false), (false, true)] {
                let core = try XCTUnwrap(PageWordsCore.resourcesLines(report: report, isOn: isOn, isReading: isReading))
                XCTAssertEqual(
                    core.map { ResourcesPane.Line(title: $0.title, value: $0.value) },
                    ResourcesPane.unansweredLines(report: report, isOn: isOn, isReading: isReading),
                    "report: \(report != nil) on: \(isOn) reading: \(isReading)")
            }
        }
    }

    func testAReportTheCoreDidNotCountKeepsTheAppsLines() {
        let report = ResourceReport(sampledAt: Date(timeIntervalSince1970: 1_000_000))
        XCTAssertNil(PageWordsCore.resourcesLines(report: report, isOn: true, isReading: true), "no basis to send")
        XCTAssertEqual(
            ResourcesPane.lines(report: report, isOn: true),
            ResourcesPane.unansweredLines(report: report, isOn: true))
        XCTAssertEqual(Set(ResourcesPane.lines(report: report, isOn: false).map(\.value)), ["Off"])
    }

    func testAFolderShowsWhatTheAppShowed() throws {
        for reads in [true, false] {
            for has in [true, false] {
                for loading in [true, false] {
                    XCTAssertEqual(
                        PageWordsCore.codexStatus(readsTranscripts: reads, hasUsage: has, loading: loading),
                        UsageProfilesView.unansweredCodexStatus(
                            readsTranscripts: reads, hasUsage: has, loading: loading))
                }
            }
        }
        for isDefault in [true, false] {
            for has in [true, false] {
                let core = try XCTUnwrap(PageWordsCore.claudeNote(isDefaultFolder: isDefault, hasReading: has))
                XCTAssertEqual(core, PageWordsRules.unansweredClaudeNote(isDefaultFolder: isDefault, hasReading: has))
            }
        }
    }

    func testTheQuestionBeforeEndingAnAgentIsTheOneTheAppAsked() throws {
        for reason in [EndAgentReason.closedTerminal, .headlessRun] {
            for name in [nil, "", "Nightly check", "Документация проекта", "a \"quoted\" \\ name\nover 2 lines 🙂"] {
                XCTAssertEqual(
                    try XCTUnwrap(PageWordsCore.endAgent(reason: reason.spelling, name: name)),
                    PageWordsRules.unansweredEndAgent(reason: reason, name: name), "\(reason) \(name ?? "-")")
            }
        }
    }
}
