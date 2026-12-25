import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchLookup

final class AgentProcessScannerTests: XCTestCase {
    /// `launchd` is the oldest process on the machine, and the kernel lists processes newest
    /// first — so it is the last entry, and the first one a listing cut short would lose.
    /// A scanner that cannot see pid 1 cannot see an agent that has been running for a day.
    func testProcessListingReachesLaunchd() {
        let identifiers = AgentProcessScanner.allProcessIDs()

        XCTAssertTrue(identifiers.contains(1), "pid 1 missing from \(identifiers.count) listed processes")
        XCTAssertTrue(identifiers.contains(getpid()), "the test process itself is missing")
    }

    /// The search runs until the core lacks nothing, and what it wants of a few processes it asks
    /// the kernel once. Which of them are sessions is the core's (`live_sessions`).
    func testASearchAsksTheKernelOnlyWhatTheRulesWantAndOnlyOnce() {
        let version = "/Users/me/.local/share/claude/versions/2.1.334"
        let asked = Asked()
        let search = ProcessSearch(
            processes: [
                process(10, under: 1, path: "/bin/zsh"),
                process(20, under: 10, path: version),
                process(30, under: 1, path: version),
                process(40, under: 10, path: "/usr/bin/vim"),
            ],
            records: [],
            kernel: ProcessSearch.Kernel(
                arguments: { processID in
                    asked.arguments.append(processID)
                    return [10: ["zsh"], 20: ["claude"], 30: ["claude", "attach", "3345bfdf"]][processID]
                },
                folder: { processID in
                    asked.folders.append(processID)
                    return "/Users/me/orchard"
                }))

        XCTAssertEqual(
            search.liveSessions(ownProcessID: 42),
            [
                DiscoveredAgentProcess(
                    source: .claude, processID: 20, startedAt: started, projectName: "orchard", clientKind: .cli)
            ])
        XCTAssertEqual(asked.arguments, [10, 20, 30])
        XCTAssertEqual(asked.folders, [20])
        XCTAssertEqual(search.isClaudeRunning(withWords: ["attach", "3345bfdf"]), true)
        XCTAssertEqual(search.isClaudeRunning(withWords: ["attach", "77777777"]), false)
    }

    /// Only once the words of the helper are known does the Claude under its shell count, and only
    /// then are the shell's wanted: a fourth pass.
    func testASessionInAShellUnderAnAgentsHelperIsFound() {
        let version = "/Users/me/.local/share/claude/versions/2.1.334"
        let search = ProcessSearch(
            processes: [
                process(20, under: 1, path: version),
                process(21, under: 20, path: "/bin/zsh"),
                process(22, under: 21, path: version),
            ],
            records: [],
            kernel: ProcessSearch.Kernel(
                arguments: { [20: ["claude", "bg-spare"], 21: ["zsh"], 22: ["claude"]][$0] },
                folder: { _ in "/Users/me/orchard" }))

        XCTAssertEqual(search.liveSessions(ownProcessID: 42)?.map(\.processID), [22])
    }

    /// With no path — an update deleted the version it runs — the process is known by its own
    /// record alone, which names its session too.
    func testARecordNamesTheSessionOfAProcessWithNoPath() {
        let record = """
            {"pid":20,"sessionId":"b95a16c1","startedAt":\(Int(started.timeIntervalSince1970 * 1000))}
            """
        func sessions(startedAt: Date) -> [String?]? {
            ProcessSearch(
                processes: [process(20, under: 1, path: nil, startedAt: startedAt)],
                records: [ProcessSearch.Record(processID: 20, text: record)],
                kernel: ProcessSearch.Kernel(arguments: { _ in ["claude"] }, folder: { _ in nil })
            )
            .liveSessions(ownProcessID: 42)?.map(\.knownSessionLabel)
        }

        XCTAssertEqual(
            sessions(startedAt: started), [HookCaptureRedactor.label(forRawIdentifier: "b95a16c1")])
        XCTAssertEqual(sessions(startedAt: started + 3_600), [], "the number is another process's by now")
    }

    /// The whole search over this machine: it answers, whatever runs here.
    func testTheSearchOfThisMachineAnswers() throws {
        let folders = AgentFolders(home: URL(fileURLWithPath: "/private/tmp/agent-watch-no-home"))
        for process in try XCTUnwrap(AgentProcessScanner.liveAgentProcesses(in: folders)) {
            XCTAssertEqual(process.source, .claude)
            XCTAssertNotNil(process.clientKind)
        }
    }

    private final class Asked {
        var arguments: [Int32] = []
        var folders: [Int32] = []
    }

    private let started = Date(timeIntervalSince1970: 1_789_398_361)

    private func process(
        _ processID: Int32, under parent: Int32, path: String?, startedAt: Date? = nil
    ) -> ProcessSearch.Process {
        ProcessSearch.Process(
            processID: processID, parentProcessID: parent, name: "2.1.334", path: path,
            startedAt: startedAt ?? started)
    }
}
