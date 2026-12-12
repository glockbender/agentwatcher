import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchLookup

/// The Swift side of `Fixtures/WaitingChats/list.json`: which sessions `WaitingChatsModel`
/// lists, in what order and with what words, and which of them a search leaves. The Rust core's
/// `waiting_chats` checks itself against it (`native/core/tests/waiting_chats_fixture.rs`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter WaitingChatsFixtureTests` writes it again.
@MainActor
final class WaitingChatsFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/WaitingChats/list.json")

    private struct Row: Encodable {
        let id: String
        let title: String
        let detail: String
        let canResetBeacon: Bool
    }

    private struct Copy: Encodable {
        let commonDirectory: String
        let root: String
        let project: String
    }

    private struct Entry: Encodable {
        let id: String
        let copy: Copy?

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(id, forKey: .id)
            try container.encode(copy, forKey: .copy)
        }

        private enum CodingKeys: String, CodingKey { case id, copy }
    }

    private struct Search: Encodable {
        let search: String
        let ids: [String]
    }

    private struct Recording: Encodable {
        let sessions: [SessionSnapshot]
        let entries: [Entry]
        let rows: [Row]
        let searches: [Search]
    }

    private static let start = Date(timeIntervalSinceReferenceDate: 800_000_000)

    /// Sessions that wait and sessions that do not: a Codex question kept open while Codex works
    /// on, a headless run, an empty name, a name that is its project's, no name or project at
    /// all, equal moments, and words in Cyrillic, one with a decomposed letter.
    static func sessions() -> [SessionSnapshot] {
        func at(_ offset: TimeInterval) -> Date { start.addingTimeInterval(offset) }
        var login = testSession(
            index: 1, title: "Fix login", projectName: "app", phase: .waitingForUser, lastObservedAt: at(100))
        login.gitBranch = "main"
        var question = testSession(
            index: 2, source: .codex, title: nil, projectName: "api", phase: .executing, lastObservedAt: at(101))
        question.pendingCodexQuestions = ["question-1": at(90)]
        let headless = testSession(index: 3, phase: .waitingForUser, clientKind: .headless, lastObservedAt: at(200))
        let unnamed = testSession(index: 4, title: nil, phase: .waitingForUser, lastObservedAt: at(100))
        let idle = testSession(index: 5, title: "Quiet", projectName: "app", phase: .idle, lastObservedAt: at(300))
        var ownProject = testSession(
            index: 6, source: .codex, title: "api", projectName: "api", phase: .waitingForUser,
            lastObservedAt: at(102))
        ownProject.gitBranch = "feature/x"
        let empty = testSession(index: 7, title: "", projectName: "web", phase: .waitingForUser, lastObservedAt: at(99))
        var cyrillic = testSession(
            index: 8, title: "Проект и\u{306}ога", projectName: "Ёлка", phase: .waitingForUser, lastObservedAt: at(98))
        cyrillic.gitBranch = "ветка"
        var answered = testSession(index: 9, source: .codex, title: "Done", phase: .idle, lastObservedAt: at(400))
        answered.pendingCodexQuestions = [:]
        let background = testSession(
            index: 10, title: "In the background", projectName: "app", phase: .waitingForUser,
            clientKind: .background, lastObservedAt: at(97))
        let projectOnly = testSession(
            index: 11, title: nil, projectName: "docs", phase: .waitingForUser, lastObservedAt: at(100))
        // The name and the project are one name, spelled composed and decomposed.
        let spelledTwice = testSession(
            index: 12, title: "Ёлка", projectName: "Е\u{308}лка", phase: .waitingForUser, lastObservedAt: at(96))
        return [
            login, question, headless, unnamed, idle, ownProject, empty, cyrillic, answered, background, projectOnly,
            spelledTwice,
        ]
    }

    /// Catalog entries for three of them, so a search finds a chat by its working copy's path.
    static func entries(_ sessions: [SessionSnapshot]) -> [ProjectBrowserEntry] {
        func copy(common: String, root: String) -> GitWorkingCopy {
            GitWorkingCopy(commonDirectory: URL(fileURLWithPath: common), root: URL(fileURLWithPath: root))
        }
        let byIndex = Dictionary(uniqueKeysWithValues: sessions.map { ($0.arrivalIndex, $0) })
        return [
            ProjectBrowserEntry(
                session: byIndex[1]!, copy: copy(common: "/workspace/app/.git", root: "/workspace/app")),
            ProjectBrowserEntry(session: byIndex[6]!, copy: copy(common: "/w/api/.git", root: "/w/api-wt")),
            ProjectBrowserEntry(session: byIndex[8]!, copy: copy(common: "/srv/ёлка.git", root: "/srv/ёлка-копия")),
            ProjectBrowserEntry(session: byIndex[5]!, copy: nil),
        ]
    }

    static let searches = [
        "", "   ", "fix", "FIX LOGIN", " login ", "codex", "claude", "Codex", "api", "/w/api", "api-wt", "app", "main",
        "ёлка", "ЁЛКА", "йога", "и\u{306}", "chat", "feature/x", "web", "docs", "zzz", "·", "Claude · web", "quiet",
        "background", "копия", "session-4", "\u{3000}docs\u{3000}", "\u{00A0}web\u{00A0}", "\u{200B}web", "е\u{308}лка",
    ]

    private func recording(swiftRules: Bool) throws -> Data {
        let sessions = Self.sessions()
        let entries = Self.entries(sessions)
        let model = WaitingChatsModel(focus: { _ in .raised }, resetBeacon: { _ in })
        let searched = WaitingChatsRules.$usesSwiftRules.withValue(swiftRules) {
            model.update(sessions)
            return Self.searches.map { search in
                Search(search: search, ids: model.visibleRows(search: search, projectEntries: entries).map(\.id))
            }
        }
        let recording = Recording(
            sessions: sessions,
            entries: entries.map { entry in
                Entry(
                    id: entry.id,
                    copy: entry.copy.map {
                        Copy(commonDirectory: $0.commonDirectory.path, root: $0.root.path, project: $0.projectURL.path)
                    })
            },
            rows: model.rows.map {
                Row(id: $0.id, title: $0.title, detail: $0.detail, canResetBeacon: $0.canResetBeacon)
            },
            searches: searched)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(recording)
    }

    /// The Swift rules write the fixture; the app's own path, through the core, must give it back.
    func testTheListIsWhatWasRecorded() throws {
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
    func testTheCoreAnswersTheListAndASearch() throws {
        let sessions = Self.sessions()
        XCTAssertEqual(try XCTUnwrap(WaitingChatsCore.rows(of: sessions)).count, 9)
        XCTAssertEqual(
            WaitingChatsCore.visibleIDs(
                of: sessions, search: "api-wt",
                entries: [
                    WaitingChatsCore.Entry(
                        session: sessions[5],
                        copy: WaitingChatsCore.Copy(
                            commonDirectory: "/w/api/.git", root: "/w/api-wt", project: "/w/api"))
                ]), ["codex:session-6"])
    }
}
