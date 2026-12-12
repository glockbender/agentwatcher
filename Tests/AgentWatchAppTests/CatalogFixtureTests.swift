import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchLookup

/// The Swift side of `Fixtures/Catalog/catalog.json`: which chats the Projects & Recent window
/// lists for each scope, filter and search, which sessions it may list at all, which it counts
/// on the profile page, and which page an `agentwatch://` link names. The Rust core's
/// `project_catalog` checks itself against it (`native/core/tests/catalog_fixture.rs`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter CatalogFixtureTests` writes it again.
@MainActor
final class CatalogFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Catalog/catalog.json")

    private struct Visible: Encodable {
        let scope: CatalogCore.Scope
        let filter: String
        let search: String
        let ids: [String]
    }

    private struct Destination: Encodable {
        let link: String
        let development: Bool
        let destination: String?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(link, forKey: .link)
            try container.encode(development, forKey: .development)
            try container.encode(destination, forKey: .destination)
        }

        private enum CodingKeys: String, CodingKey { case link, development, destination }
    }

    private struct Recording: Encodable {
        let now: TimeInterval
        let sessions: [SessionSnapshot]
        let entries: [Entry]
        let visible: [Visible]
        let candidates: [String]
        let profileSessions: [String]
        let destinations: [Destination]
    }

    private struct Entry: Encodable {
        let id: String
        let copy: CatalogCore.Copy?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(id, forKey: .id)
            try container.encode(copy, forKey: .copy)
        }

        private enum CodingKeys: String, CodingKey { case id, copy }
    }

    private static let now = Date(timeIntervalSinceReferenceDate: 800_001_000)
    private static let alpha = GitWorkingCopy(
        commonDirectory: URL(fileURLWithPath: "/w/alpha/.git"), root: URL(fileURLWithPath: "/w/alpha-wt"))
    private static let beta = GitWorkingCopy(
        commonDirectory: URL(fileURLWithPath: "/srv/beta.git"), root: URL(fileURLWithPath: "/srv/beta-main"))

    /// More chats than Recent shows, spread over two repositories and none; a finished turn that
    /// is the newest; working chats just under, at and past the quiet limit; waiting chats below
    /// the twentieth, one headless, one a Codex question; equal moments; a name in Cyrillic.
    /// Then sessions the window may not list: a terminal, closed ones, a subagent, a background
    /// session a terminal shows.
    static func sessions() -> [SessionSnapshot] {
        func ago(_ seconds: TimeInterval) -> Date { now.addingTimeInterval(-seconds) }
        var sessions = (1...22).map { index in
            testSession(
                index: index, title: "Task \(index)", projectName: index.isMultiple(of: 3) ? "alpha" : "beta",
                phase: .idle, clientKind: .desktop, lastObservedAt: ago(Double(index * 10)))
        }
        sessions.append(
            testSession(index: 23, title: "Done", phase: .completed, clientKind: .desktop, lastObservedAt: ago(1)))
        for (index, age) in [(24, 59.0), (25, 60.0), (26, 61.0)] {
            sessions.append(
                testSession(
                    index: index, title: "Busy \(index)", phase: .executing, clientKind: .desktop,
                    lastObservedAt: ago(age)))
        }
        sessions.append(
            testSession(
                index: 27, title: "Needs you", phase: .waitingForUser, clientKind: .desktop, lastObservedAt: ago(900)))
        sessions.append(
            testSession(
                index: 28, title: "Headless", phase: .waitingForUser, clientKind: .headless, lastObservedAt: ago(950)))
        var question = testSession(
            index: 29, source: .codex, title: "Ёлка план", phase: .executing, clientKind: .desktop,
            lastObservedAt: ago(970))
        question.pendingCodexQuestions = ["question-1": ago(980)]
        sessions.append(question)
        for index in [30, 31] {
            var tie = testSession(
                index: index, title: "Tie", phase: .idle, clientKind: .desktop, lastObservedAt: ago(500))
            tie.gitBranch = "feature/tie-\(index)"
            sessions.append(tie)
        }
        sessions.append(testSession(index: 32, title: "Terminal", clientKind: .cli, lastObservedAt: ago(5)))
        sessions.append(
            testSession(index: 33, phase: .sessionClosed, clientKind: .desktop, lastObservedAt: ago(5)))
        sessions.append(
            testSession(
                index: 34, source: .codex, phase: .terminalClosed, clientKind: .desktop, lastObservedAt: ago(5)))
        var subagent = testSession(index: 35, clientKind: .desktop, lastObservedAt: ago(5))
        subagent.threadKind = .subagent
        sessions.append(subagent)
        var shown = testSession(index: 36, clientKind: .background, lastObservedAt: ago(5))
        shown.viewerProcessID = 4242
        sessions.append(shown)
        sessions.append(
            testSession(
                index: 37, source: .codex, phase: .sessionClosed, clientKind: .desktop, lastObservedAt: ago(5)))
        sessions.append(testSession(index: 38, source: .codex, clientKind: .cli, lastObservedAt: ago(5)))
        return sessions
    }

    /// The listable chats with their working copies: every third in alpha, the next in beta,
    /// the rest in none.
    static func entries(_ sessions: [SessionSnapshot]) -> [ProjectBrowserEntry] {
        sessions.filter { $0.arrivalIndex <= 31 }.map { session in
            let copy: GitWorkingCopy? =
                switch session.arrivalIndex % 3 {
                case 0: alpha
                case 1: beta
                default: nil
                }
            return ProjectBrowserEntry(session: session, copy: copy)
        }
    }

    static let scopes: [ProjectBrowserScope] = [
        .recent, .project(alpha.commonDirectory), .project(beta.commonDirectory), .unknown, .profiles,
    ]

    static let searches = [
        "", "  task 1 ", "CLAUDE", "codex", "/w/alpha-wt", "/w/alpha", ".git", "beta.git", "е\u{308}лка",
        "\u{3000}Task 2", "tie-31", "zzz",
    ]

    static let links = [
        "agentwatch://projects", "agentwatch://waiting", "agentwatch://settings", "agentwatch://projects/",
        "agentwatch://projects?x=1", "agentwatch://waiting#top", "agentwatch://Projects", "AGENTWATCH://projects",
        "agentwatch-dev://waiting", "agentwatch-dev://settings", "agentwatch://", "agentwatch:projects",
        "agentwatch://projects/extra", "agentwatch://waiting%20",
    ]

    private func recording(swiftRules: Bool) throws -> Data {
        let sessions = Self.sessions()
        let entries = Self.entries(sessions)
        let (visible, destinations) = ProjectBrowserCatalog.$usesSwiftRules.withValue(swiftRules) {
            let visible = Self.scopes.flatMap { scope in
                ProjectBrowserFilter.allCases.flatMap { filter in
                    Self.searches.map { search in
                        Visible(
                            scope: scope.core, filter: filter.rawValue, search: search,
                            ids: ProjectBrowserCatalog.visible(
                                entries, scope: scope, filter: filter, search: search, now: Self.now
                            ).map(\.id))
                    }
                }
            }
            let destinations = Self.links.flatMap { link in
                [false, true].compactMap { development in
                    URL(string: link).map {
                        Destination(
                            link: $0.absoluteString, development: development,
                            destination: WatchDestination(url: $0, development: development)?.rawValue)
                    }
                }
            }
            return (visible, destinations)
        }
        let recording = Recording(
            now: Self.now.timeIntervalSinceReferenceDate,
            sessions: sessions,
            entries: entries.map { Entry(id: $0.id, copy: $0.core.copy) },
            visible: visible,
            candidates: sessions.filter(ProjectSessionLookup.isCandidate).map(\.id).sorted(),
            profileSessions: sessions.filter { $0.source == .codex && $0.phase != .sessionClosed }.map(\.id),
            destinations: destinations)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(recording)
    }

    /// The Swift rules write the fixture; the app's own path, through the core, must give it back.
    func testTheCatalogIsWhatWasRecorded() throws {
        let swift = try recording(swiftRules: true)
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try swift.write(to: Self.fixture)
            return
        }
        let recorded = String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self)
        XCTAssertEqual(String(decoding: swift, as: UTF8.self), recorded, "the Swift rules")
        XCTAssertEqual(String(decoding: try recording(swiftRules: false), as: UTF8.self), recorded, "the core")
    }

    /// The core answers itself, not through the fallback.
    func testTheCoreAnswersTheCatalogAndALink() throws {
        let entries = Self.entries(Self.sessions())
        XCTAssertEqual(
            try XCTUnwrap(
                CatalogCore.visibleIDs(
                    of: entries.map(\.core), scope: .recent, filter: "All", search: "", now: Self.now)
            ).count, ProjectBrowserCatalog.recentLimit)
        XCTAssertEqual(CatalogCore.destination(of: "agentwatch://waiting", development: false), .some("waiting"))
        XCTAssertEqual(CatalogCore.destination(of: "agentwatch://waiting", development: true), .some(nil))
    }

    /// The window asks again only for a new question: new entries, scope, filter or search, and
    /// a new second only under the quiet filter while a chat claims work.
    func testTheWindowAsksAgainOnlyWhenTheQuestionChanges() {
        let entries = Self.entries(Self.sessions())
        let idle = entries.filter { !$0.session.phase.claimsWork }
        var answer = VisibleCatalogAnswer()
        var moments: [Date] = []
        func ask(
            _ filter: ProjectBrowserFilter, search: String = "", scope: ProjectBrowserScope = .recent,
            entries listed: [ProjectBrowserEntry]? = nil, after seconds: TimeInterval = 0
        ) -> Int {
            _ = answer.entries(
                for: VisibleCatalogAnswer.Question(
                    entries: listed ?? entries, scope: scope, filter: filter, search: search,
                    now: Self.now.addingTimeInterval(seconds)),
                listing: { entries, _, _, _, now in
                    moments.append(now)
                    return entries
                })
            return answer.asked
        }
        XCTAssertEqual(ask(.all), 1)
        XCTAssertEqual(ask(.all, after: 100), 1, "the clock means nothing to All")
        XCTAssertEqual(ask(.all, search: "task"), 2)
        XCTAssertEqual(ask(.all, search: "task", scope: .unknown), 3)
        XCTAssertEqual(ask(.all, search: "task", scope: .unknown, entries: idle), 4)
        XCTAssertEqual(ask(.waiting, entries: idle, after: 100), 5)
        XCTAssertEqual(ask(.waiting, entries: idle, after: 200), 5, "nor to Waiting")
        XCTAssertEqual(ask(.quiet, entries: idle), 6)
        XCTAssertEqual(ask(.quiet, entries: idle, after: 100), 6, "no chat claims work: nothing can turn quiet")
        XCTAssertEqual(ask(.quiet), 7)
        XCTAssertEqual(ask(.quiet, after: 0.4), 7, "the same second")
        XCTAssertEqual(ask(.quiet, after: 1.2), 8)
        XCTAssertEqual(moments.last, Self.now.addingTimeInterval(1), "asked at the whole second")
    }
}
