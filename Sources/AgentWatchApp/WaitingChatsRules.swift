import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The waiting chats' list and search, asked of the core first
/// (`docs/rust-core-decisions.md`, «Ждущие чаты»). If the core refuses, a release build falls
/// back on the rules in `Swift`, and a debug build stops, as on any refusal of the bridge.
enum WaitingChatsRules {
    /// The rules the fixture is recorded with (`WaitingChatsFixtureTests`).
    @TaskLocal static var usesSwiftRules = false

    static func rows(of sessions: [SessionSnapshot]) -> [WaitingChatsModel.Row] {
        guard !usesSwiftRules, let rows = WaitingChatsCore.rows(of: sessions) else {
            return Swift.rows(of: sessions)
        }
        return rows.map(WaitingChatsModel.Row.init)
    }

    /// The rows `search` leaves. `rows` is the list made from `sessions`, which the core lists
    /// again to search it.
    static func visibleRows(
        _ rows: [WaitingChatsModel.Row], of sessions: [SessionSnapshot], search: String,
        projectEntries: [ProjectBrowserEntry]
    ) -> [WaitingChatsModel.Row] {
        guard !usesSwiftRules,
            let ids = WaitingChatsCore.visibleIDs(
                of: sessions, search: search, entries: projectEntries.map(entry))
        else {
            return Swift.visibleRows(rows, search: search, projectEntries: projectEntries)
        }
        let byID = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return ids.compactMap { byID[$0] }
    }

    private static func entry(_ entry: ProjectBrowserEntry) -> WaitingChatsCore.Entry {
        WaitingChatsCore.Entry(
            session: entry.session,
            copy: entry.copy.map {
                WaitingChatsCore.Copy(
                    commonDirectory: $0.commonDirectory.path, root: $0.root.path, project: $0.projectURL.path)
            })
    }

    /// The rules as the app had them before the core: the fallback, and what the fixture records.
    enum Swift {
        static func rows(of sessions: [SessionSnapshot]) -> [WaitingChatsModel.Row] {
            sessions.filter { $0.needsUserReply && !$0.isHeadlessRun }
                .sorted { lhs, rhs in
                    lhs.lastObservedAt == rhs.lastObservedAt
                        ? lhs.id < rhs.id : lhs.lastObservedAt > rhs.lastObservedAt
                }.map(WaitingChatsModel.Row.init)
        }

        static func visibleRows(
            _ rows: [WaitingChatsModel.Row], search: String, projectEntries: [ProjectBrowserEntry]
        ) -> [WaitingChatsModel.Row] {
            let needle = search.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !needle.isEmpty else { return rows }
            let projectMatches = Set(projectEntries.lazy.filter { $0.matchesSearch(needle) }.map(\.id))
            return rows.filter { row in
                projectMatches.contains(row.id) || row.title.localizedCaseInsensitiveContains(needle)
                    || row.detail.localizedCaseInsensitiveContains(needle)
            }
        }
    }
}
