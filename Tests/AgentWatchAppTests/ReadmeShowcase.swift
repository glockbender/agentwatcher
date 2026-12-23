import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchGit
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchLookup

/// The sessions every README picture is drawn with.
///
/// Invented and in English, so a picture never shows somebody's real work, and the same cast
/// in every picture, so a reader comparing two of them sees only the setting that changed.
/// `ReadmeShowcaseTests` keeps the legend whole: a phase added to the app without a row here
/// fails a test instead of quietly missing from the README.
enum ReadmeShowcase {
    static let now = Date(timeIntervalSince1970: 100_000)

    static var menuResourceReport: ResourceReport {
        let memory = MachineMemory(physical: 48 << 30, used: 10 << 30, swapUsed: 0, swapTotal: 0, pressure: .normal)
        let start = ProcessTable(
            sampledAt: now, processes: [], machine: memory,
            processor: ProcessorTicks(busy: 1000, total: 4000, cores: 4))
        let end = ProcessTable(
            sampledAt: now.addingTimeInterval(5), processes: [], machine: memory,
            processor: ProcessorTicks(busy: 2000, total: 8000, cores: 4))
        let first = ResourceAttribution.report(table: start, sessions: [], previous: nil)
        return ResourceAttribution.report(table: end, sessions: [], previous: first)
    }

    /// An ordinary afternoon: seven sessions, at least one in each of the menu bar's four
    /// states. Listed in arrival order, which is deliberately not the order of their states,
    /// so the pictures of the other orders show something move.
    static func sessions() -> [SessionSnapshot] {
        var changelog = session(0, "Tidy the changelog", .disconnected, project: "docs", secondsAgo: 3_900)
        changelog.workedOnce = true

        var dependencies = session(
            1, "Update dependencies", .completed, source: .codex, project: "web-app", secondsAgo: 240)
        dependencies.contextTelemetry = .init(totalInputTokens: 160_000, usedPercentage: 63)
        dependencies.modelName = "gpt-5.5"
        dependencies.gitBranch = "deps/october"

        var loginTest = session(2, "Fix the flaky login test", .executing, project: "checkout-api", secondsAgo: 12)
        loginTest.activities = [
            SessionActivity(id: "shell", kind: .shell, startedAt: now),
            SessionActivity(id: "agent", kind: .subagent, startedAt: now, outlivesTurn: true),
        ]
        loginTest.contextTelemetry = .init(totalInputTokens: 82_000)
        loginTest.modelName = "Opus 5.5"
        loginTest.gitBranch = "fix/login-test"

        var ingress = session(3, "Refactor the ingress", .failed, project: "infra", secondsAgo: 360)
        ingress.gitBranch = "ingress-v2"

        var releaseNotes = session(
            4, "Review the release notes", .waitingForUser, source: .codex, project: "web-app", secondsAgo: 95)
        releaseNotes.userInputRequestKind = .approval
        releaseNotes.modelName = "gpt-5.5"

        var searchPlan = session(5, "Plan the search index", .planning, project: "search", secondsAgo: 30)
        searchPlan.modelName = "Opus 5.5"

        var billing = session(6, "Migrate billing to v2", .waitingForChildren, project: "billing", secondsAgo: 140)
        billing.activities = [
            SessionActivity(id: "agent", kind: .subagent, startedAt: now, outlivesTurn: true)
        ]
        billing.gitBranch = "billing-v2"

        return [changelog, dependencies, loginTest, ingress, releaseNotes, searchPlan, billing]
    }

    /// Claude account usage for the line under the rows.
    static let usageLimits = [
        AgentUsageLimits(
            source: .claude,
            fiveHour: .init(usedPercentage: 23, resetsAt: now.addingTimeInterval(2 * 60 * 60)),
            sevenDay: .init(usedPercentage: 41, resetsAt: now.addingTimeInterval(4 * 24 * 60 * 60)),
            observedAt: now.addingTimeInterval(-8 * 60))
    ]

    static let codexMenuLimit = AgentUsageLimits(
        source: .codex,
        fiveHour: .init(usedPercentage: 31, resetsAt: now.addingTimeInterval(30 * 60)),
        sevenDay: .init(usedPercentage: 12),
        observedAt: now
    )

    /// **Usage profiles** writes dates out, so its readings need a believable one: 2026-10-07.
    private static let profilesReadAt = Date(timeIntervalSince1970: 1_791_370_000)

    static let claudeProfileLimits = AgentUsageLimits(
        source: .claude,
        fiveHour: .init(usedPercentage: 23, resetsAt: profilesReadAt.addingTimeInterval(2 * 60 * 60)),
        sevenDay: .init(usedPercentage: 41, resetsAt: profilesReadAt.addingTimeInterval(4 * 24 * 60 * 60)),
        observedAt: profilesReadAt.addingTimeInterval(-8 * 60))

    /// What two Codex folders last wrote about their limits, as a transcript holds it.
    static let codexProfileLines: [String] = [(31, 12, -240.0), (64, 48, -3_900.0)].map { short, week, ago in
        let seen = profilesReadAt.addingTimeInterval(ago)
        let renews = [2.0 * 3600, 4 * 86_400].map { Int(profilesReadAt.addingTimeInterval($0).timeIntervalSince1970) }
        return """
            {"timestamp":"\(seen.ISO8601Format())","type":"event_msg","payload":{"type":"token_count",\
            "rate_limits":{"primary":{"used_percent":\(short),"window_minutes":300,"resets_at":\(renews[0])},\
            "secondary":{"used_percent":\(week),"window_minutes":10080,"resets_at":\(renews[1])}}}}
            """
    }

    /// One row per lamp, named by what the lamp means.
    static func legend() -> [SessionSnapshot] {
        let rows: [(String, SessionPhase)] = [
            ("Working", .executing),
            ("Planning", .planning),
            ("Waiting for a subagent", .waitingForChildren),
            ("Needs your answer", .waitingForUser),
            ("Done", .completed),
            ("Started, nothing asked yet", .idle),
            ("Failed", .failed),
            ("Usage limit reached", .rateLimited),
            ("No signal", .disconnected),
            ("Terminal closed, agent left behind", .terminalClosed),
            ("Closed", .sessionClosed),
        ]
        return rows.enumerated().map { index, row in
            var snapshot = session(index, row.0, row.1, project: "legend", secondsAgo: 10)
            if row.1 == .waitingForUser {
                snapshot.userInputRequestKind = .approval
            }
            return snapshot
        }
    }

    static let terminalText = """
        ⏺ Update(src/cart/checkout.ts)
          ⎿  Added 14 lines, removed 9 lines

        ⏺ Bash(npm test -- checkout)
          ⎿  Running…

        ✻ Working… (2m 41s)
        """

    /// Two readings five seconds apart, so that the page has a processor load to show.
    static var resourcePageReport: ResourceReport {
        func table(_ seconds: TimeInterval, _ agent: TimeInterval, _ busy: UInt64) -> ProcessTable {
            ProcessTable(
                sampledAt: now.addingTimeInterval(seconds),
                processes: [
                    SampledProcess(
                        processID: 100, parentProcessID: 1, name: "claude", footprint: 3_482 << 20,
                        cpuTime: agent),
                    SampledProcess(
                        processID: 50, parentProcessID: 1, name: "Claude", footprint: 1_178 << 20, cpuTime: agent / 4),
                ],
                applications: [DesktopApplication(processID: 50, name: "Claude.app")],
                agentWatch: ResourceUsage(footprint: 83 << 20, processCount: 1),
                machine: MachineMemory(
                    physical: 48 << 30, used: 21_298 << 20, swapUsed: 0, swapTotal: 0, pressure: .normal),
                processor: ProcessorTicks(busy: busy, total: 4 * busy, cores: 12))
        }
        let sessions = [
            SessionSnapshot(
                id: "claude:a", source: .claude, arrivalIndex: 0, phase: .executing, lastObservedAt: now,
                agentProcessID: 100)
        ]
        let first = ResourceAttribution.report(table: table(0, 10, 1000), sessions: sessions, previous: nil)
        return ResourceAttribution.report(table: table(5, 12, 2000), sessions: sessions, previous: first)
    }

    /// Three working copies of an invented project: one cache may go, one copy holds work.
    static func workingCopies(under folder: URL) throws -> WorktreeDiskReport {
        let scratch = folder.appendingPathComponent("AgentWatchCopies.\(UUID())")
        defer { try? FileManager.default.removeItem(at: scratch) }
        let main = scratch.appendingPathComponent("web-app")
        let cache = main.appendingPathComponent("target")
        try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
        try Data("Signature: 8a477f597d28d172789f06886806bc55\n".utf8)
            .write(to: cache.appendingPathComponent("CACHEDIR.TAG"))
        try Data("target/\n".utf8).write(to: main.appendingPathComponent(".gitignore"))
        for arguments in [
            ["init", "-q", "-b", "main"], ["add", ".gitignore"],
            ["-c", "user.name=a", "-c", "user.email=a@b", "-c", "commit.gpgsign=false", "commit", "-qm", "a"],
        ] {
            let result = try GitCommand.run(arguments, in: main)
            XCTAssertEqual(result.status, 0, "git \(arguments)")
        }
        let real = try WorktreeDiskScanner.scan(in: main, activeFolders: [])
        let assessment = real.worktrees.first?.folders.first?.cleanup
        XCTAssertNotNil(assessment?.candidate, assessment?.reason ?? "no cache found")

        let project = URL(fileURLWithPath: "/Users/someone/Projects/web-app")
        let linked = URL(fileURLWithPath: "/Users/someone/Projects/.worktrees/web-app")
        func entry(
            _ folder: URL, _ branch: String, gigabytes: Double, cache: WorktreeCacheAssessment?,
            concerns: [String] = []
        ) -> WorktreeDiskEntry {
            let size = Int64(gigabytes * 1_000_000_000)
            let build = WorktreeBuildFolder(
                folder: folder.appendingPathComponent("target"), allocatedBytes: size * 3 / 4,
                evidence: "Ignored by Git", concern: nil, cleanup: cache)
            return WorktreeDiskEntry(
                folder: folder, branch: branch, owner: nil, ownerEvidence: nil, remoteHistory: nil,
                allocatedBytes: size, changes: nil, concerns: concerns, folders: [build])
        }
        return WorktreeDiskReport(
            repository: project, scannedAt: now,
            worktrees: [
                entry(linked.appendingPathComponent("october"), "deps/october", gigabytes: 8.4, cache: assessment),
                entry(project, "main", gigabytes: 5.1, cache: assessment),
                entry(
                    linked.appendingPathComponent("cart"), "new-cart", gigabytes: 2.7, cache: nil,
                    concerns: ["The working copy has local changes."]),
            ])
    }

    /// The chats of `Projects & Recent`: three projects, one of them with a linked working copy.
    static func desktopChats() -> [(session: SessionSnapshot, copy: GitWorkingCopy)] {
        let rows: [(String, SessionPhase, AgentSource, String, String, String?, TimeInterval)] = [
            ("Fix the flaky login test", .executing, .claude, "checkout-api", "fix/login-test", "login-test", 12),
            ("Review the release notes", .waitingForUser, .codex, "web-app", "main", nil, 95),
            ("Plan the search index", .planning, .claude, "search", "search-index", nil, 30),
            ("Move the cart to the new API", .completed, .claude, "checkout-api", "main", nil, 1_500),
            ("Update dependencies", .completed, .codex, "web-app", "deps/october", nil, 5_400),
        ]
        return rows.enumerated().map { index, row in
            var chat = session(index, row.0, row.1, source: row.2, project: row.3, secondsAgo: 0)
            chat.lastObservedAt = Date().addingTimeInterval(-row.6)
            chat.clientKind = .desktop
            chat.gitBranch = row.4
            let project = URL(fileURLWithPath: "/Users/someone/Projects/\(row.3)")
            let root =
                row.5.map { URL(fileURLWithPath: "/Users/someone/Projects/.worktrees/\(row.3)/\($0)") } ?? project
            return (chat, GitWorkingCopy(commonDirectory: project.appendingPathComponent(".git"), root: root))
        }
    }

    private static func session(
        _ index: Int,
        _ title: String,
        _ phase: SessionPhase,
        source: AgentSource = .claude,
        project: String,
        secondsAgo: TimeInterval
    ) -> SessionSnapshot {
        var snapshot = testSession(
            index: index,
            source: source,
            title: title,
            projectName: project,
            phase: phase,
            clientKind: .cli,
            lastObservedAt: now.addingTimeInterval(-secondsAgo)
        )
        snapshot.workedOnce = phase.meansTheSessionHasWorked
        return snapshot
    }
}

final class ReadmeShowcaseTests: XCTestCase {
    func testTheLegendHasARowForEveryPhase() {
        let shown = Set(ReadmeShowcase.legend().map(\.phase))
        XCTAssertEqual(shown, Set(SessionPhase.allCases), "a phase without a row in the README's legend")
    }

    func testTheAfternoonFillsEveryStateOfTheMenuBar() {
        let counts = SessionAttentionCounts(sessions: ReadmeShowcase.sessions())
        for attention in SessionAttention.counted {
            XCTAssertGreaterThan(counts.count(of: attention), 0, "no session in \(attention)")
        }
    }
}
