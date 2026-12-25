import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The waiting chats' list and search, asked of the core (`docs/rust-core-decisions.md`, «Ждущие
/// чаты»). Without an answer the list stays as it is.
enum WaitingChatsRules {
    static func rows(of sessions: [SessionSnapshot]) -> [WaitingChatsModel.Row]? {
        WaitingChatsCore.rows(of: sessions)?.map(WaitingChatsModel.Row.init)
    }

    /// The rows `search` leaves. `rows` is the list made from `sessions`, which the core lists
    /// again to search it.
    ///
    /// Only the sessions behind the rows go over, and only the catalog entries of those chats:
    /// a search leaves waiting chats alone, and an entry counts only for a chat in the list. The
    /// window asks on every redraw, so the question stays the size of the list, not the catalog.
    static func visibleRows(
        _ rows: [WaitingChatsModel.Row], of sessions: [SessionSnapshot], search: String,
        projectEntries: [ProjectBrowserEntry]
    ) -> [WaitingChatsModel.Row] {
        let listed = Set(rows.map(\.id))
        guard
            let ids = WaitingChatsCore.visibleIDs(
                of: sessions, search: search,
                entries: projectEntries.filter { listed.contains($0.id) }.map(\.core))
        else {
            return rows
        }
        let found = Set(ids)
        return rows.filter { found.contains($0.id) }
    }
}
