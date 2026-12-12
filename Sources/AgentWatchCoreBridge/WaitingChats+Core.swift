import AgentWatchCore
import Foundation

/// The waiting chats, asked of the core (`waiting_chats`). Each answer is `nil` when the core
/// refused — one session it cannot read refuses the whole list — and the caller then keeps its
/// own rules.
public enum WaitingChatsCore {
    /// One chat in the list, with the words the list shows.
    public struct Row: Decodable, Equatable, Sendable {
        public let id: String
        public let title: String
        public let detail: String
        public let canResetBeacon: Bool
    }

    /// A chat in the window's catalog, so a search finds a waiting chat by its working copy too.
    public struct Entry: Encodable {
        public let session: SessionSnapshot
        public let copy: Copy?

        public init(session: SessionSnapshot, copy: Copy?) {
            self.session = session
            self.copy = copy
        }
    }

    /// A working copy's paths, as this app writes them.
    public struct Copy: Encodable {
        public let commonDirectory: String
        public let root: String
        public let project: String

        public init(commonDirectory: String, root: String, project: String) {
            self.commonDirectory = commonDirectory
            self.root = root
            self.project = project
        }
    }

    /// The waiting chats among `sessions`, in the list's order.
    public static func rows(of sessions: [SessionSnapshot]) -> [Row]? {
        RustCore.ask(Rows(sessions: sessions), answering: [Row].self)
    }

    /// The identifiers of the waiting chats among `sessions` that `search` leaves, in order.
    public static func visibleIDs(of sessions: [SessionSnapshot], search: String, entries: [Entry]) -> [String]? {
        RustCore.ask(Search(sessions: sessions, search: search, entries: entries), answering: [String].self)
    }

    private struct Rows: Encodable {
        let op = "waitingRows"
        let sessions: [SessionSnapshot]
    }

    private struct Search: Encodable {
        let op = "waitingSearch"
        let sessions: [SessionSnapshot]
        let search: String
        let entries: [Entry]
    }
}
