import AgentWatchCoreBridge
import Foundation
import XCTest

@testable import AgentWatchCore

/// Which session a process's memory and processor time belong to, and how the time becomes a
/// load. The rules are listed on `ResourceAttribution`; each test here holds one of them.
final class ResourceAttributionTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_000_000)
    private let megabyte: UInt64 = 1 << 20

    // MARK: - Parts of a session

    func testSessionSplitsIntoAgentHelpersCommandsAndFinishedCommands() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 237, cpu: 600, finished: 30),
                process(101, parent: 100, "plata-mcp", megabytes: 200, cpu: 20),
                process(102, parent: 101, "node", megabytes: 10, cpu: 1),
                process(103, parent: 100, "zsh", megabytes: 2, cpu: 1),
                process(104, parent: 103, "go", megabytes: 50, cpu: 40),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)
        let session = report.sessions["claude:a"]

        XCTAssertEqual(session?.parts[.agent], usage(megabytes: 237, cpu: 600, processes: 1))
        XCTAssertEqual(session?.parts[.helper("plata-mcp")], usage(megabytes: 210, cpu: 21, processes: 2))
        XCTAssertEqual(session?.parts[.commands], usage(megabytes: 52, cpu: 41, processes: 2))
        XCTAssertEqual(session?.parts[.finishedCommands], usage(megabytes: 0, cpu: 30, processes: 0))
        XCTAssertEqual(session?.total, usage(megabytes: 499, cpu: 692, processes: 5))
        XCTAssertNil(session?.cpuLoad, "a first report has nothing to measure a load against")
    }

    /// A `claude -p` started from a session's shell inherits that session's marker. Its own
    /// commands are still its own: the nearest root above a process decides, not the marker.
    func testNestedRowKeepsItsProcessesThoughTheyInheritedTheParentsMarker() {
        let parent = marker("a")
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 200),
                process(101, parent: 100, "zsh", megabytes: 2, markers: [parent]),
                process(102, parent: 101, "claude", megabytes: 150, markers: [parent]),
                process(103, parent: 102, "zsh", megabytes: 3, markers: [parent]),
            ]
        )

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("a", processID: 100), row("b", processID: 102, index: 1)],
            previous: nil
        )

        XCTAssertEqual(report.sessions["claude:a"]?.total.processCount, 2)
        XCTAssertEqual(report.sessions["claude:a"]?.parts[.commands]?.footprint, 2 * megabyte)
        XCTAssertEqual(report.sessions["claude:b"]?.parts[.agent]?.footprint, 150 * megabyte)
        XCTAssertEqual(report.sessions["claude:b"]?.parts[.commands]?.footprint, 3 * megabyte)
    }

    func testAnAgentThatReapedNothingHasNoFinishedCommands() {
        let table = ProcessTable(sampledAt: start, processes: [process(100, parent: 1, "claude", cpu: 3)])

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(parts(of: "claude:a", in: report), [.agent])
    }

    /// The names are spelled here and not taken from the code: these are the shells both agents
    /// start, and a name missing from the code would turn every command of that shell into a
    /// helper.
    func testAChildOfAnAgentIsACommandWhenItIsAShellAndAHelperOtherwise() {
        let shells = ["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "csh"]
        var processes = [process(100, parent: 1, "claude")]
        for (number, shell) in zip(Int32(101)..., shells) {
            processes.append(process(number, parent: 100, shell))
        }
        processes.append(process(200, parent: 100, "zsh-helper"))
        processes.append(process(201, parent: 100, "python3"))

        let report = ResourceAttribution.report(
            table: ProcessTable(sampledAt: start, processes: processes),
            sessions: [row("a", processID: 100)],
            previous: nil
        )

        let session = report.sessions["claude:a"]
        XCTAssertEqual(session?.parts[.commands]?.processCount, 8)
        XCTAssertEqual(session?.parts[.helper("zsh-helper")]?.processCount, 1)
        XCTAssertEqual(session?.parts[.helper("python3")]?.processCount, 1)
    }

    /// Two rows can name one process — one terminal seen twice. The row that arrived first has
    /// it, whatever order the rows are handed in.
    func testAProcessTwoRowsNameBelongsToTheOneThatArrivedFirst() {
        let table = ProcessTable(sampledAt: start, processes: [process(100, parent: 1, "claude")])

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("late", processID: 100, index: 1), row("early", processID: 100)],
            previous: nil
        )

        XCTAssertEqual(Array(report.sessions.keys), ["claude:early"])
    }

    // MARK: - Orphans

    func testOrphanBelongsToTheRowItsMarkerNamesAndTakesItsChildrenAlong() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 200),
                process(200, parent: 1, "node", megabytes: 80, markers: [marker("a")]),
                process(201, parent: 200, "node", megabytes: 20),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.sessions["claude:a"]?.parts[.orphans], usage(megabytes: 100, cpu: 0, processes: 2))
        XCTAssertEqual(report.totals.orphans.processCount, 2)
    }

    func testOrphanOfAClosedOrUnknownRowIsUnattributed() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(300, parent: 1, "node", megabytes: 10, markers: [marker("closed")]),
                process(301, parent: 1, "node", megabytes: 20, markers: [marker("nobody")]),
                process(302, parent: 1, "claude", megabytes: 30),
            ]
        )

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("closed", processID: 302, phase: .sessionClosed)],
            previous: nil
        )

        XCTAssertTrue(report.sessions.isEmpty, "a closed row is neither a root nor a marker's answer")
        XCTAssertEqual(report.totals.unattributed, usage(megabytes: 60, cpu: 0, processes: 3))
    }

    /// The engine sends a copy's events to the row it continues; a marker naming the copy goes
    /// the same way.
    func testMarkerOfACopyResolvesToTheRowItContinues() {
        var original = row("a", processID: 100)
        original.continuedBy = ["a-copy"]
        let table = ProcessTable(
            sampledAt: start,
            processes: [process(200, parent: 1, "node", megabytes: 5, markers: [marker("a-copy")])]
        )

        let report = ResourceAttribution.report(table: table, sessions: [original], previous: nil)

        XCTAssertEqual(report.sessions["claude:a"]?.parts[.orphans]?.processCount, 1)
    }

    func testAMarkerNamesTheRowOfThatLabelBeforeARowThatContinuesIt() {
        var continued = row("a", processID: 100)
        continued.continuedBy = ["b"]
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(102, parent: 1, "claude"),
                process(200, parent: 1, "node", markers: [marker("b")]),
            ]
        )

        let report = ResourceAttribution.report(
            table: table, sessions: [continued, row("b", processID: 102, index: 1)], previous: nil)

        XCTAssertEqual(parts(of: "claude:b", in: report), [.agent, .orphans])
        XCTAssertEqual(parts(of: "claude:a", in: report), [.agent])
    }

    /// A process can carry two markers: one agent started from inside the other. The one a live
    /// row answers to is the one that names it.
    func testOfTwoMarkersTheOneALiveRowAnswersToNamesTheProcess() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [process(200, parent: 1, "node", markers: [marker("gone"), marker("t1", source: .codex)])]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("t1", source: .codex)], previous: nil)

        XCTAssertEqual(parts(of: "codex:t1", in: report), [.orphans])
    }

    /// The first process with a marker decides for the subtree, a live row or not: what hangs
    /// under a closed session's orphan is that session's too.
    func testTheMarkerAtTheTopOfASubtreeDecidesThoughNoRowAnswersToIt() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(200, parent: 1, "node", markers: [marker("gone")]),
                process(201, parent: 200, "node", markers: [marker("a")]),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.totals.unattributed.processCount, 2)
        XCTAssertEqual(parts(of: "claude:a", in: report), [.agent])
    }

    /// Of the markers in a subtree, the one nearest its top names the row, and of two as near,
    /// the one the sampler listed first. What hangs below goes with the top whatever it is
    /// marked with itself.
    func testTheFirstMarkerOfASubtreeIsTheNearestToItsTopAndThenTheFirstListed() {
        let rows = [
            row("a", processID: 100),
            row("b", processID: 102, index: 1),
            row("c", processID: 104, index: 2),
        ]
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(102, parent: 1, "claude"),
                process(104, parent: 1, "claude"),
                // Nearest the top: `b`, though `a` is listed before it, a step further down.
                process(200, parent: 1, "node"),
                process(201, parent: 200, "node"),
                process(202, parent: 201, "node", markers: [marker("a")]),
                process(203, parent: 200, "node", markers: [marker("b")]),
                // As near: `c`, listed first, though its process number is the larger.
                process(300, parent: 1, "node"),
                process(302, parent: 300, "node", markers: [marker("c")]),
                process(301, parent: 300, "node", markers: [marker("a")]),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: rows, previous: nil)

        XCTAssertEqual(report.sessions["claude:b"]?.parts[.orphans]?.processCount, 4)
        XCTAssertEqual(report.sessions["claude:c"]?.parts[.orphans]?.processCount, 3)
        XCTAssertEqual(parts(of: "claude:a", in: report), [.agent])
    }

    /// What is under the root of a row, a host or an application is theirs, so a marker found
    /// there says nothing about the process above the root.
    func testAMarkerUnderAnotherRootNamesNothingAboveIt() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(200, parent: 1, "node"),
                process(102, parent: 200, "claude", markers: [marker("a")]),
                process(210, parent: 1, "node"),
                process(500, parent: 210, "codex", markers: [marker("a")]),
                process(220, parent: 1, "node"),
                process(50, parent: 220, "Claude", markers: [marker("a")]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)],
            applications: [DesktopApplication(processID: 50, name: "Claude.app")]
        )

        let report = ResourceAttribution.report(
            table: table, sessions: [row("a", processID: 100), row("b", processID: 102, index: 1)], previous: nil)

        XCTAssertEqual(report.totals.unattributed.processCount, 3)
        XCTAssertEqual(parts(of: "claude:a", in: report), [.agent])
    }

    // MARK: - A shared host

    /// The shell under `app-server` shows no environment, and the thread's identifier is on the
    /// command under it: `docs/agent-processes.md`, «Маркер сессии в окружении».
    func testHostSplitsCommandsByThreadAndGroupsHelpersByFolder() {
        let thread = marker("t1", source: .codex)
        let closedThread = marker("t2", source: .codex)
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(500, parent: 1, "codex", megabytes: 1100, cpu: 100, finished: 900),
                process(501, parent: 500, "zsh", megabytes: 2, cpu: 1),
                process(502, parent: 501, "go", megabytes: 40, cpu: 9, markers: [thread]),
                process(503, parent: 500, "plata-mcp", megabytes: 300, workingDirectory: "/p/agent-watch"),
                process(504, parent: 500, "plata-mcp", megabytes: 310, workingDirectory: "/p/agent-watch"),
                process(505, parent: 500, "plata-mcp", megabytes: 290, workingDirectory: "/p/devx"),
                process(506, parent: 500, "zsh", megabytes: 2),
                process(507, parent: 500, "zsh", megabytes: 2),
                process(508, parent: 507, "python3", megabytes: 30, markers: [closedThread]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("t1", source: .codex), row("t2", source: .codex, index: 1, phase: .sessionClosed)],
            previous: nil
        )
        let host = report.hosts.first

        XCTAssertEqual(report.sessions["codex:t1"]?.parts[.commands], usage(megabytes: 42, cpu: 10, processes: 2))
        XCTAssertEqual(host?.parts[.host], usage(megabytes: 1100, cpu: 1000, processes: 1))
        XCTAssertEqual(
            host?.parts[.helper(name: "plata-mcp", workingDirectory: "/p/agent-watch")]?.footprint,
            610 * megabyte)
        XCTAssertEqual(host?.parts[.helper(name: "plata-mcp", workingDirectory: "/p/devx")]?.processCount, 1)
        XCTAssertEqual(host?.parts[.unclaimedCommands], usage(megabytes: 34, cpu: 0, processes: 3))
    }

    /// A shared host is one wherever it was started from: under a session's agent it is still
    /// not that session's helper.
    func testASharedHostStartedUnderARowIsStillAHost() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(500, parent: 100, "codex"),
                process(501, parent: 500, "plata-mcp", workingDirectory: "/p"),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.hosts.first?.total.processCount, 2)
        XCTAssertEqual(report.sessions["claude:a"]?.total.processCount, 1)
    }

    /// A host runs the threads of one agent, so only that agent's marker names a thread under
    /// it.
    func testAnotherAgentsMarkerUnderAHostNamesNoThread() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(500, parent: 1, "codex"),
                process(501, parent: 500, "node", markers: [marker("a")]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)

        XCTAssertEqual(report.sessions["claude:a"]?.total.processCount, 1)
        XCTAssertEqual(report.hosts.first?.parts[.helper(name: "node", workingDirectory: nil)]?.processCount, 1)
    }

    /// A command names its thread whatever program it is. With no live row for the thread it is
    /// a command nobody claims, not a helper of the host.
    func testAMarkedChildOfAHostWithNoLiveRowIsAnUnclaimedCommand() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(500, parent: 1, "codex"),
                process(501, parent: 500, "python3", markers: [marker("gone", source: .codex)]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(table: table, sessions: [], previous: nil)

        XCTAssertEqual(report.hosts.first?.parts[.unclaimedCommands]?.processCount, 1)
    }

    // MARK: - Every process once

    func testEveryProcessLandsInExactlyOneBucket() {
        let thread = marker("t1", source: .codex)
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 200, cpu: 10, finished: 5),
                process(101, parent: 100, "plata-mcp", megabytes: 160, cpu: 2),
                process(102, parent: 100, "zsh", megabytes: 2, cpu: 1),
                process(200, parent: 1, "node", megabytes: 50, markers: [marker("a")]),
                process(300, parent: 1, "node", megabytes: 7, markers: [marker("gone")]),
                process(500, parent: 1, "codex", megabytes: 900, cpu: 50, finished: 70),
                process(501, parent: 500, "zsh", megabytes: 2),
                process(502, parent: 501, "go", megabytes: 40, cpu: 3, markers: [thread]),
                process(503, parent: 500, "plata-mcp", megabytes: 300, workingDirectory: "/p"),
                process(50, parent: 1, "Claude", megabytes: 400),
                process(51, parent: 50, "disclaimer", megabytes: 1),
                process(52, parent: 51, "plata-mcp", megabytes: 150),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)],
            applications: [DesktopApplication(processID: 50, name: "Claude.app")]
        )

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("a", processID: 100), row("t1", source: .codex, index: 1)],
            previous: nil
        )
        var buckets = report.totals.unattributed
        report.sessions.values.forEach { buckets.add($0.total) }
        report.hosts.forEach { buckets.add($0.total) }
        report.applications.forEach { buckets.add($0.total) }

        XCTAssertEqual(report.totals.all.processCount, table.processes.count)
        XCTAssertEqual(report.totals.all.footprint, table.processes.reduce(0) { $0 + $1.footprint })
        XCTAssertEqual(buckets, report.totals.all)
    }

    func testTheTotalsCountEveryProcessByItsKind() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 200, finished: 5),
                process(101, parent: 100, "plata-mcp", megabytes: 160),
                process(102, parent: 100, "zsh", megabytes: 2),
                process(200, parent: 1, "node", megabytes: 50, markers: [marker("a")]),
                process(500, parent: 1, "codex", megabytes: 900),
                process(503, parent: 500, "plata-mcp", megabytes: 300, workingDirectory: "/p"),
                process(506, parent: 500, "zsh", megabytes: 4),
                process(501, parent: 500, "zsh", megabytes: 2),
                process(502, parent: 501, "go", megabytes: 40, markers: [marker("t1", source: .codex)]),
            ],
            hosts: [SharedAgentHost(processID: 500, source: .codex)]
        )

        let report = ResourceAttribution.report(
            table: table,
            sessions: [row("a", processID: 100), row("t1", source: .codex, index: 1)],
            previous: nil
        )

        let totals = report.totals
        XCTAssertEqual(totals.agents, usage(megabytes: 1100, cpu: 0, processes: 2), "agents and hosts")
        XCTAssertEqual(totals.helpers, usage(megabytes: 460, cpu: 0, processes: 2), "of a session and a host")
        XCTAssertEqual(
            totals.commands, usage(megabytes: 48, cpu: 5, processes: 4),
            "running, unclaimed, and the time of finished ones")
        XCTAssertEqual(totals.orphans, usage(megabytes: 50, cpu: 0, processes: 1))
    }

    /// A sampler that lists a process, a host or an application twice has not found two. The
    /// first entry says what it is and where it hangs — a second one under another row moves
    /// nothing — and every entry is counted, so the totals add up to what was handed in.
    func testWhatIsListedTwiceIsItsFirstEntryAndEveryEntryIsCounted() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude"),
                process(101, parent: 100, "zsh", megabytes: 2),
                process(300, parent: 1, "claude"),
                process(101, parent: 300, "node", megabytes: 5),
                process(500, parent: 1, "codex"),
                process(501, parent: 500, "zsh"),
                process(502, parent: 501, "go", markers: [marker("t1", source: .codex)]),
                process(50, parent: 1, "Claude"),
            ],
            hosts: [
                SharedAgentHost(processID: 500, source: .codex),
                SharedAgentHost(processID: 500, source: .claude),
            ],
            applications: [
                DesktopApplication(processID: 50, name: "Claude.app"),
                DesktopApplication(processID: 50, name: "Other.app"),
            ]
        )
        let rows = [
            row("a", processID: 100),
            row("b", processID: 300, index: 1),
            row("t1", source: .codex, index: 2),
        ]

        let report = ResourceAttribution.report(table: table, sessions: rows, previous: nil)

        XCTAssertEqual(report.sessions["claude:a"]?.parts[.commands], usage(megabytes: 7, cpu: 0, processes: 2))
        XCTAssertEqual(report.sessions["claude:b"]?.total.processCount, 1)
        XCTAssertEqual(report.sessions["codex:t1"]?.parts[.commands]?.processCount, 2)
        XCTAssertEqual(report.applications.first?.name, "Claude.app")
        XCTAssertEqual(report.totals.all.processCount, 8)
    }

    // MARK: - Load

    /// A command that ends moves its time into the agent's counter of finished children. The
    /// session's time keeps counting through that move; only the second of real work shows.
    func testLoadIsTheSessionsTimeOverTheInterval() {
        let sessions = [row("a", processID: 100)]
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(100, parent: 1, "claude", cpu: 10),
                    process(101, parent: 100, "zsh", cpu: 5),
                ]),
            sessions: sessions,
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [process(100, parent: 1, "claude", cpu: 11, finished: 6)]),
            sessions: sessions,
            previous: first
        )

        XCTAssertEqual(second.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    func testLoadReadsIdleWhenTimeLeftTheTreeUnreaped() {
        let sessions = [row("a", processID: 100)]
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(100, parent: 1, "claude", cpu: 10),
                    process(101, parent: 100, "node", cpu: 30),
                ]),
            sessions: sessions,
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [process(100, parent: 1, "claude", cpu: 10)]),
            sessions: sessions,
            previous: first
        )

        XCTAssertEqual(second.sessions["claude:a"]?.cpuLoad, 0)
    }

    /// A nested row's root that ends is reaped by its parent session's shell, and its whole
    /// life lands in that shell's counter at once. The parent's load must not show it: the time
    /// was the nested row's, and its load already did.
    func testReapedNestedRowDoesNotSpikeTheSessionThatReapedIt() {
        let sessions = [row("a", processID: 100), row("b", processID: 102, index: 1)]
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(100, parent: 1, "claude", cpu: 10),
                    process(101, parent: 100, "zsh", cpu: 1),
                    process(102, parent: 101, "claude", cpu: 50),
                ]),
            sessions: sessions,
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [
                    process(100, parent: 1, "claude", cpu: 10),
                    process(101, parent: 100, "zsh", cpu: 1, finished: 51),
                ]),
            sessions: sessions,
            previous: first
        )

        XCTAssertEqual(second.sessions["claude:a"]?.cpuLoad ?? -1, 0.2, accuracy: 0.0001)
    }

    /// A thread's command under `app-server` is reaped by the host when it ends, and its time
    /// lands in the host's counter — after the thread's row already showed it. The host must
    /// not show it a second time.
    func testThreadCommandThatEndsDoesNotSpikeTheHostThatReapedIt() {
        let sessions = [row("t1", source: .codex)]
        let hosts = [SharedAgentHost(processID: 500, source: .codex)]
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 1),
                    process(502, parent: 501, "go", cpu: 9, markers: [marker("t1", source: .codex)]),
                ],
                hosts: hosts),
            sessions: sessions,
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [process(500, parent: 1, "codex", cpu: 100, finished: 10)],
                hosts: hosts),
            sessions: sessions,
            previous: first
        )

        XCTAssertEqual(second.hosts.first?.cpuLoad, 0)
    }

    /// A thread's row closes while its command still runs: the command moves to the host. The
    /// host's load is the command's work over the interval, not the whole life it brings along.
    func testACommandThatChangesOwnerBringsOnlyItsNewWork() {
        let hosts = [SharedAgentHost(processID: 500, source: .codex)]
        let thread = row("t1", source: .codex)
        var closed = thread
        closed.phase = .sessionClosed
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 1),
                    process(502, parent: 501, "go", cpu: 121, markers: [marker("t1", source: .codex)]),
                ],
                hosts: hosts),
            sessions: [thread],
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 1),
                    process(502, parent: 501, "go", cpu: 126, markers: [marker("t1", source: .codex)]),
                ],
                hosts: hosts),
            sessions: [closed],
            previous: first
        )

        XCTAssertNil(second.sessions[thread.id], "the closed row holds nothing")
        XCTAssertEqual(second.hosts.first?.cpuLoad ?? -1, 1, accuracy: 0.001, "five seconds of work over five")
    }

    func testAReusedProcessNumberDoesNotTransferItsPredecessorsCPUTime() {
        let hosts = [SharedAgentHost(processID: 500, source: .codex)]
        let thread = row("t1", source: .codex)
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 20, markers: [marker("t1", source: .codex)], startedAt: 1),
                ],
                hosts: hosts),
            sessions: [thread],
            previous: nil)
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [
                    process(500, parent: 1, "codex", cpu: 100, finished: 20),
                    process(501, parent: 500, "zsh", cpu: 5, startedAt: 2),
                ],
                hosts: hosts),
            sessions: [thread],
            previous: first)

        XCTAssertEqual(second.hosts.first?.cpuLoad ?? -1, 1, accuracy: 0.001)
    }

    /// The thread's command ends in the same interval its shell moves to the host: with no
    /// marker left below it, the shell is the host's now, holding the command's whole life in
    /// its counter of finished children. That life was the thread's; the host gets only what
    /// the shell itself did.
    func testAShellThatChangesOwnerKeepsWhatItReapedOutOfTheNewBucket() {
        let hosts = [SharedAgentHost(processID: 500, source: .codex)]
        let thread = row("t1", source: .codex)
        var closed = thread
        closed.phase = .sessionClosed
        let first = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start,
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 1),
                    process(502, parent: 501, "go", cpu: 121, markers: [marker("t1", source: .codex)]),
                ],
                hosts: hosts),
            sessions: [thread],
            previous: nil
        )
        let second = ResourceAttribution.report(
            table: ProcessTable(
                sampledAt: start.addingTimeInterval(5),
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(501, parent: 500, "zsh", cpu: 1.5, finished: 126),
                ],
                hosts: hosts),
            sessions: [closed],
            previous: first
        )

        XCTAssertEqual(
            second.hosts.first?.cpuLoad ?? -1, 0.1, accuracy: 0.001, "half a second of the shell's own work over five")
    }

    func testASessionFirstSeenInAReportHasNoLoadYet() {
        let known = row("a", processID: 100)
        let new = row("b", processID: 300, index: 1)
        let first = ProcessTable(sampledAt: start, processes: [process(100, parent: 1, "claude", cpu: 10)])
        let second = ProcessTable(
            sampledAt: start.addingTimeInterval(5),
            processes: [
                process(100, parent: 1, "claude", cpu: 11),
                process(300, parent: 1, "claude", cpu: 40),
            ]
        )

        let report = secondReport((first, [known]), (second, [known, new]))

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.2, accuracy: 0.0001)
        XCTAssertNil(report.sessions["claude:b"]?.cpuLoad)
    }

    /// A load counted from processor time is that time over an interval, and a table sampled at
    /// the moment of the report before it, or earlier, has none. The machine's load is counted
    /// from ticks and is not this rule's.
    func testATableSampledNoLaterThanTheLastOneHasNoLoadCountedFromTime() {
        let sessions = [row("a", processID: 100)]
        func table(at moment: Date, cpu: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [process(100, parent: 1, "claude", cpu: cpu)],
                agentWatch: ResourceUsage(cpuTime: cpu)
            )
        }
        let first = ResourceAttribution.report(
            table: table(at: start.addingTimeInterval(5), cpu: 10), sessions: sessions, previous: nil)

        for moment in [start.addingTimeInterval(5), start] {
            let second = ResourceAttribution.report(
                table: table(at: moment, cpu: 12), sessions: sessions, previous: first)

            XCTAssertNil(second.sessions["claude:a"]?.cpuLoad)
            XCTAssertNil(second.agentWatchLoad)
        }
    }

    func testAgentWatchsOwnTimeThatWentBackReadsAsIdle() {
        func table(at moment: Date, cpu: TimeInterval) -> ProcessTable {
            ProcessTable(sampledAt: moment, processes: [], agentWatch: ResourceUsage(cpuTime: cpu))
        }

        let second = secondReport(
            (table(at: start, cpu: 100), []), (table(at: start.addingTimeInterval(5), cpu: 90), []))

        XCTAssertEqual(second.agentWatchLoad, 0)
    }

    func testEveryHostAndEveryApplicationHasALoadOfItsOwn() {
        func table(at moment: Date, _ times: [TimeInterval]) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(500, parent: 1, "codex", cpu: times[0]),
                    process(600, parent: 1, "codex", cpu: times[1]),
                    process(50, parent: 1, "Claude", cpu: times[2]),
                    process(70, parent: 1, "ChatGPT", cpu: times[3]),
                ],
                hosts: [
                    SharedAgentHost(processID: 600, source: .codex),
                    SharedAgentHost(processID: 500, source: .codex),
                ],
                applications: [
                    DesktopApplication(processID: 50, name: "Claude.app"),
                    DesktopApplication(processID: 70, name: "ChatGPT.app"),
                ]
            )
        }

        let report = secondReport(
            (table(at: start, [100, 200, 10, 20]), []),
            (table(at: start.addingTimeInterval(5), [105, 210, 11, 23]), [])
        )

        XCTAssertEqual(report.hosts.map(\.host.processID), [500, 600], "by process number")
        XCTAssertEqual(report.hosts.first?.cpuLoad ?? -1, 1, accuracy: 0.0001)
        XCTAssertEqual(report.hosts.dropFirst().first?.cpuLoad ?? -1, 2, accuracy: 0.0001)
        XCTAssertEqual(report.applications.map(\.name), ["ChatGPT.app", "Claude.app"], "by name")
        XCTAssertEqual(report.applications.first?.cpuLoad ?? -1, 0.6, accuracy: 0.0001)
        XCTAssertEqual(report.applications.dropFirst().first?.cpuLoad ?? -1, 0.2, accuracy: 0.0001)
    }

    /// What is taken off the session that reaped a nested row is the nested row's own time. A
    /// row nested deeper still has shown its time itself, and goes on running.
    func testAReapedSubtreeTakesOffOnlyTheTimeOfItsOwnBucket() {
        let sessions = [
            row("a", processID: 100),
            row("b", processID: 102, index: 1),
            row("c", processID: 104, index: 2),
        ]
        let first = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", cpu: 10),
                process(101, parent: 100, "zsh", cpu: 1),
                process(102, parent: 101, "claude", cpu: 50),
                process(103, parent: 102, "zsh", cpu: 1),
                process(104, parent: 103, "claude", cpu: 30),
            ]
        )
        let second = ProcessTable(
            sampledAt: start.addingTimeInterval(5),
            processes: [
                process(100, parent: 1, "claude", cpu: 12),
                process(101, parent: 100, "zsh", cpu: 1, finished: 51),
                process(104, parent: 1, "claude", cpu: 30),
            ]
        )

        let report = secondReport((first, sessions), (second, sessions))

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    /// What a nested row's root reaped before it ended is reaped along with it.
    func testAReapedSubtreeTakesOffWhatItsTopHadReapedToo() {
        let sessions = [row("a", processID: 100), row("b", processID: 102, index: 1)]
        let first = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", cpu: 10),
                process(101, parent: 100, "zsh", cpu: 1),
                process(102, parent: 101, "claude", cpu: 50, finished: 7),
            ]
        )
        let second = ProcessTable(
            sampledAt: start.addingTimeInterval(5),
            processes: [
                process(100, parent: 1, "claude", cpu: 10),
                process(101, parent: 100, "zsh", cpu: 2, finished: 57),
            ]
        )

        let report = secondReport((first, sessions), (second, sessions))

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.2, accuracy: 0.0001)
    }

    /// A nested row's root is still running while a process of its number that started when it
    /// did is there. A number that starts anew is another process: the old one ended, and what
    /// it had used went to the session that reaped it.
    func testAProcessUnderAnotherBucketIsGoneOnceItsNumberStartsAnew() {
        let sessions = [row("a", processID: 100), row("b", processID: 102, index: 1)]
        func table(
            at moment: Date, agent: TimeInterval, reaped: TimeInterval, nestedStartedAt: UInt64
        ) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(100, parent: 1, "claude", cpu: agent),
                    process(101, parent: 100, "zsh", cpu: 1, finished: reaped),
                    process(102, parent: 101, "claude", cpu: 50, startedAt: nestedStartedAt),
                ]
            )
        }
        let first = table(at: start, agent: 10, reaped: 0, nestedStartedAt: 7)
        let later = start.addingTimeInterval(5)

        let stillRunning = secondReport(
            (first, sessions), (table(at: later, agent: 12, reaped: 0, nestedStartedAt: 7), sessions))
        let startedAnew = secondReport(
            (first, sessions), (table(at: later, agent: 12, reaped: 50, nestedStartedAt: 8), sessions))

        XCTAssertEqual(stillRunning.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
        XCTAssertEqual(startedAnew.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    /// What nobody owns counts in a bucket of its own while it waits, so an orphan a row comes to
    /// claim brings no time along.
    func testAnOrphanARowComesToClaimBringsOnlyItsNewWork() {
        let before = row("a", processID: 100)
        var claiming = before
        claiming.continuedBy = ["a-copy"]
        func table(at moment: Date, orphan: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(100, parent: 1, "claude", cpu: 10),
                    process(200, parent: 1, "node", cpu: orphan, markers: [marker("a-copy")]),
                ]
            )
        }

        let report = secondReport(
            (table(at: start, orphan: 50), [before]),
            (table(at: start.addingTimeInterval(5), orphan: 52), [claiming])
        )

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    /// The row a process leaves is given back what the process had brought it, so the work the
    /// row did itself still shows.
    func testASessionThatLostAProcessStillShowsItsOwnWork() {
        let released = row("a", processID: 100)
        var holding = released
        holding.continuedBy = ["a-copy"]
        func table(at moment: Date, agent: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(100, parent: 1, "claude", cpu: agent),
                    process(200, parent: 1, "node", cpu: 50, markers: [marker("a-copy")]),
                ]
            )
        }

        let report = secondReport(
            (table(at: start, agent: 10), [holding]),
            (table(at: start.addingTimeInterval(5), agent: 12), [released])
        )

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    /// With no start time to tell two processes apart, the name is what is left: a number taken
    /// by another program is another process, and its predecessor's life is not taken off it.
    func testAProcessNumberTakenByAProgramOfAnotherNameBringsNothingAlong() {
        let sessions = [row("a", processID: 100)]
        let first = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", cpu: 10),
                process(200, parent: 1, "node", cpu: 50, markers: [marker("gone")]),
            ]
        )
        let second = ProcessTable(
            sampledAt: start.addingTimeInterval(5),
            processes: [
                process(100, parent: 1, "claude", cpu: 10),
                process(200, parent: 1, "python3", cpu: 3, markers: [marker("a")]),
            ]
        )

        let report = secondReport((first, sessions), (second, sessions))

        XCTAssertEqual(report.sessions["claude:a"]?.cpuLoad ?? -1, 0.6, accuracy: 0.0001)
    }

    /// A counter of finished children that reads lower than before reaped nothing in between.
    func testACounterOfFinishedChildrenThatWentBackAddsNothingToWhatMoved() {
        let thread = row("t1", source: .codex)
        var closed = thread
        closed.phase = .sessionClosed
        func table(at moment: Date, own: TimeInterval, finished: TimeInterval) -> ProcessTable {
            ProcessTable(
                sampledAt: moment,
                processes: [
                    process(500, parent: 1, "codex", cpu: 100),
                    process(
                        502, parent: 500, "go", cpu: own, finished: finished, markers: [marker("t1", source: .codex)]),
                ],
                hosts: [SharedAgentHost(processID: 500, source: .codex)]
            )
        }

        let report = secondReport(
            (table(at: start, own: 121, finished: 10), [thread]),
            (table(at: start.addingTimeInterval(5), own: 130, finished: 4), [closed])
        )

        // The command brought 131 s along and worked 3 s more; the host itself did nothing.
        XCTAssertEqual(report.hosts.first?.cpuLoad ?? -1, 0.6, accuracy: 0.0001)
    }

    /// A desktop application is a bucket like a host or a row. A session that ends under it and
    /// a session whose row closes while its agent runs on both leave the application only the
    /// work done since the report before.
    func testAnApplicationShowsOnlyItsOwnWorkWhenItsSessionsEndOrClose() {
        let ending = row("a", processID: 100)
        let closing = row("b", processID: 110, index: 1)
        var closed = closing
        closed.phase = .sessionClosed
        let applications = [DesktopApplication(processID: 50, name: "Claude.app")]
        let first = ProcessTable(
            sampledAt: start,
            processes: [
                process(50, parent: 1, "Claude", cpu: 20),
                process(53, parent: 50, "disclaimer"),
                process(100, parent: 53, "claude", cpu: 50),
                process(110, parent: 53, "claude", cpu: 30),
            ],
            applications: applications
        )
        // `a` ended and was reaped; `b` closed, and its agent worked a second more.
        let second = ProcessTable(
            sampledAt: start.addingTimeInterval(5),
            processes: [
                process(50, parent: 1, "Claude", cpu: 21),
                process(53, parent: 50, "disclaimer", finished: 50),
                process(110, parent: 53, "claude", cpu: 31),
            ],
            applications: applications
        )

        let report = secondReport((first, [ending, closing]), (second, [ending, closed]))

        XCTAssertEqual(report.applications.first?.total.processCount, 3)
        XCTAssertEqual(report.applications.first?.cpuLoad ?? -1, 0.4, accuracy: 0.0001)
    }

    func testTheMachinesLoadIsCountedOnlyFromTicksThatWentForward() {
        XCTAssertEqual(machineLoad(ticks(1000, 4000), ticks(1300, 5000)) ?? -1, 3, accuracy: 0.0001)
        XCTAssertNil(machineLoad(ticks(1000, 4000), ticks(1000, 4000)), "no tick has passed")
        XCTAssertNil(machineLoad(ticks(1000, 4000), ticks(900, 5000)), "the busy ticks went back")
        XCTAssertNil(machineLoad(ticks(1000, 4000), ticks(1300, 3000)))
        XCTAssertNil(machineLoad(nil, ticks(1300, 5000)))
        XCTAssertNil(machineLoad(ticks(1000, 4000), nil))
    }

    // MARK: - A background session's terminal

    /// After `/bg` the terminal the person typed it in keeps an interactive `claude` alive,
    /// with MCP servers of its own, showing the session. Its cost is the session's.
    /// The sampler is handed the same roots attribution splits by, or a viewer's helpers would
    /// never reach the table.
    func testARowsTreeStartsAtItsAgentAndItsViewerWhileItIsOpen() {
        var background = row("a", processID: 100)
        background.viewerProcessID = 200
        let closed = row("b", processID: 300, phase: .sessionClosed)
        let desktopThread = row("t", source: .codex)

        XCTAssertEqual(ResourceAttribution.rootProcessIDs(of: background), [100, 200])
        XCTAssertEqual(ResourceAttribution.rootProcessIDs(of: [background, closed, desktopThread]), [100, 200])
    }

    func testViewerOfABackgroundSessionCountsAsTheSessions() {
        var background = row("a", processID: 100)
        background.viewerProcessID = 200
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 300),
                process(200, parent: 1, "claude", megabytes: 200),
                process(201, parent: 200, "plata-mcp", megabytes: 160),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [background], previous: nil)

        XCTAssertEqual(report.sessions["claude:a"]?.parts[.agent]?.footprint, 500 * megabyte)
        XCTAssertEqual(report.sessions["claude:a"]?.parts[.helper("plata-mcp")]?.processCount, 1)
        XCTAssertEqual(report.totals.unattributed.processCount, 0)
    }

    // MARK: - Fixtures

    /// The parts a session holds, or `nil` when the report has no such session.
    /// The core keeps two helpers apart by the bytes of their names; Swift calls `café` written
    /// precomposed and with a separate accent one name. The app shows them as one part, and the
    /// session's parts still add up to its total.
    func testHelpersWhoseNamesSwiftCallsEqualAreAddedTogether() {
        let table = ProcessTable(
            sampledAt: start,
            processes: [
                process(100, parent: 1, "claude", megabytes: 100, cpu: 10),
                process(101, parent: 100, "caf\u{E9}", megabytes: 10, cpu: 1),
                process(102, parent: 100, "cafe\u{301}", megabytes: 20, cpu: 2),
            ]
        )

        let report = ResourceAttribution.report(table: table, sessions: [row("a", processID: 100)], previous: nil)
        let session = report.sessions["claude:a"]

        XCTAssertEqual(session?.parts[.helper("caf\u{E9}")], usage(megabytes: 30, cpu: 3, processes: 2))
        var sum = ResourceUsage.zero
        session?.parts.values.forEach { sum.add($0) }
        XCTAssertEqual(sum, session?.total)
    }

    /// The core stops a sum at the end of its count and hands it over; adding such figures again
    /// in the app stops there too instead of stopping the app.
    func testASumPastTheEndOfACountStopsAtItsEnd() {
        var usage = ResourceUsage(footprint: .max - 1, resident: .max, cpuTime: 1, processCount: .max)
        usage.add(ResourceUsage(footprint: 2, resident: 1, cpuTime: 1, processCount: 1))

        XCTAssertEqual(usage, ResourceUsage(footprint: .max, resident: .max, cpuTime: 2, processCount: .max))
    }

    private func parts(of session: String, in report: ResourceReport) -> Set<ResourcePart>? {
        report.sessions[session].map { Set($0.parts.keys) }
    }

    /// The report of `second`, counted from the report of `first`.
    private func secondReport(
        _ first: (table: ProcessTable, sessions: [SessionSnapshot]),
        _ second: (table: ProcessTable, sessions: [SessionSnapshot])
    ) -> ResourceReport {
        let before = ResourceAttribution.report(table: first.table, sessions: first.sessions, previous: nil)
        return ResourceAttribution.report(table: second.table, sessions: second.sessions, previous: before)
    }

    private func ticks(_ busy: UInt64, _ total: UInt64) -> ProcessorTicks {
        ProcessorTicks(busy: busy, total: total, cores: 10)
    }

    private func machineLoad(_ before: ProcessorTicks?, _ now: ProcessorTicks?) -> Double? {
        secondReport(
            (ProcessTable(sampledAt: start, processes: [], processor: before), []),
            (ProcessTable(sampledAt: start.addingTimeInterval(5), processes: [], processor: now), [])
        ).machineLoad
    }

    private func row(
        _ label: String,
        source: AgentSource = .claude,
        processID: Int32? = nil,
        index: Int = 0,
        phase: SessionPhase = .idle
    ) -> SessionSnapshot {
        SessionSnapshot(
            id: SessionSnapshot.id(source: source, sessionLabel: label),
            source: source,
            arrivalIndex: index,
            phase: phase,
            lastObservedAt: start,
            agentProcessID: processID
        )
    }

    private func marker(_ label: String, source: AgentSource = .claude) -> SessionMarker {
        SessionMarker(source: source, label: label)
    }

    private func process(
        _ processID: Int32,
        parent: Int32,
        _ name: String,
        megabytes: UInt64 = 0,
        cpu: TimeInterval = 0,
        finished: TimeInterval = 0,
        markers: [SessionMarker] = [],
        workingDirectory: String? = nil,
        startedAt: UInt64? = nil
    ) -> SampledProcess {
        SampledProcess(
            processID: processID,
            parentProcessID: parent,
            name: name,
            startedAt: startedAt,
            footprint: megabytes * megabyte,
            resident: megabytes * megabyte / 2,
            cpuTime: cpu,
            finishedChildrenCPUTime: finished,
            markers: markers,
            workingDirectory: workingDirectory
        )
    }

    private func usage(megabytes: UInt64, cpu: TimeInterval, processes: Int) -> ResourceUsage {
        ResourceUsage(
            footprint: megabytes * megabyte,
            resident: megabytes * megabyte / 2,
            cpuTime: cpu,
            processCount: processes
        )
    }
}
