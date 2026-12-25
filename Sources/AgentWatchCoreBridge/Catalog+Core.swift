import AgentWatchCore
import Foundation

/// The Projects & Recent window, asked of the core (`project_catalog`). Each answer is `nil`
/// when the core refused.
public enum CatalogCore {
    /// A chat the window can list, with its working copy when the window found one.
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

    /// The part of the sidebar chosen.
    public enum Scope: Encodable, Sendable {
        case recent
        /// One repository, named by its shared Git folder.
        case project(commonDirectory: String)
        case unknown
        case profiles

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case .recent: try container.encode("recent", forKey: .kind)
            case .project(let commonDirectory):
                try container.encode("project", forKey: .kind)
                try container.encode(commonDirectory, forKey: .commonDirectory)
            case .unknown: try container.encode("unknown", forKey: .kind)
            case .profiles: try container.encode("profiles", forKey: .kind)
            }
        }

        private enum CodingKeys: String, CodingKey { case kind, commonDirectory }
    }

    /// A chat as the window lists it.
    public struct Row: Decodable, Equatable, Sendable {
        public let id: String
        public let title: String
        /// The line under the name.
        public let detail: String
    }

    /// What the window keeps of the app's sessions, by identifier.
    public struct Update: Decodable, Equatable, Sendable {
        /// The chats it may list, in the order it looks them up.
        public let candidates: [String]
        /// The sessions its usage page counts.
        public let profileSessions: [String]
        /// Whether the chats must be found on disk again.
        public let reread: Bool
    }

    /// The sidebar's projects, each by its shared Git folder.
    public struct Sidebar: Decodable, Equatable, Sendable {
        public let projects: [String]
        public let hasUnknown: Bool

        public init(projects: [String], hasUnknown: Bool) {
            self.projects = projects
            self.hasUnknown = hasUnknown
        }
    }

    /// The words of the window, of the waiting chats' list and of the beacon.
    public struct Words: Decodable, Equatable, Sendable {
        public let windowTitle: String
        public let recent: String
        public let usageProfiles: String
        public let projects: String
        public let unknownProject: String
        public let searchPrompt: String
        public let refresh: String
        public let reading: String
        public let note: String
        public let chatGone: String
        public let noMatch: String
        public let nothingWaiting: String
        public let unavailable: String
        public let resetBeacon: String
        public let nothingToReset: String
        public let beaconSettings: String
    }

    public static let words: Words = RustCore.require(
        Asked(rule: Plain(rule: "words")), answering: Words.self)

    /// What `sessions` mean to a window that lists `previous`.
    public static func update(
        previous: [SessionSnapshot], sessions: [SessionSnapshot], sourceChanged: Bool, refresh: Bool
    ) -> Update? {
        RustCore.ask(
            Asked(
                rule: UpdateRule(
                    previous: previous, sessions: sessions, sourceChanged: sourceChanged, refresh: refresh)),
            answering: Update.self)
    }

    /// Whether the window shows the waiting chats' own list rather than its catalog. `scope` is
    /// `nil` while the sidebar has nothing selected.
    public static func showsWaitingChats(scope: Scope?, filter: String) -> Bool? {
        RustCore.ask(Asked(rule: WaitingRule(scope: scope, filter: filter)), answering: Bool.self)
    }

    /// What a click on a chat no longer found on disk comes to.
    public enum MissedChat: String, Decodable, Sendable {
        /// The chat came back under another process: the same click is asked about again.
        case askAgain
        /// The chat leaves the list.
        case gone
        /// It leaves the list, and the chats are found on disk again.
        case goneAndReread
    }

    /// `now` is the chat as the window has it by now. `readMayBeOlder` says that a reading of the
    /// disk is under way or was made since the click.
    public static func missed(
        clicked: SessionSnapshot, now: SessionSnapshot?, readMayBeOlder: Bool
    ) -> MissedChat? {
        RustCore.ask(
            Asked(rule: MissedRule(clicked: clicked, now: now, readMayBeOlder: readMayBeOlder)),
            answering: MissedChat.self)
    }

    /// The sidebar for the listed chats' working copies, `nil` for a chat of none.
    public static func sidebar(of copies: [Copy?]) -> Sidebar? {
        RustCore.ask(Asked(rule: SidebarRule(copies: copies)), answering: Sidebar.self)
    }

    /// The chats `scope`, the filter named `filter` and `search` leave at `now`, in the order the
    /// window lists them.
    public static func visible(
        of entries: [Entry], scope: Scope, filter: String, search: String, now: Date
    ) -> [Row]? {
        RustCore.ask(
            Visible(
                entries: entries, scope: scope, filter: filter, search: search,
                now: now.timeIntervalSinceReferenceDate),
            answering: [Row].self)
    }

    /// The page `link` names, as the core names it (`projects`, `waiting`, `settings`); the
    /// outer `nil` is a refusal, the inner one a link that names no page.
    public static func destination(of link: String, development: Bool) -> String?? {
        RustCore.ask(Destination(link: link, development: development), answering: DestinationAnswer.self)
            .map(\.destination)
    }

    private struct Asked<Rule: Encodable>: Encodable {
        let op = "catalogRule"
        let rule: Rule
    }

    private struct Plain: Encodable {
        let rule: String
    }

    private struct UpdateRule: Encodable {
        let rule = "update"
        let previous: [SessionSnapshot]
        let sessions: [SessionSnapshot]
        let sourceChanged: Bool
        let refresh: Bool
    }

    private struct WaitingRule: Encodable {
        let rule = "showsWaitingChats"
        let scope: Scope?
        let filter: String
    }

    private struct MissedRule: Encodable {
        let rule = "missed"
        let clicked: SessionSnapshot
        let now: SessionSnapshot?
        let readMayBeOlder: Bool
    }

    private struct SidebarRule: Encodable {
        let rule = "sidebar"
        let copies: [Copy?]
    }

    private struct Visible: Encodable {
        let op = "catalogVisible"
        let entries: [Entry]
        let scope: Scope
        let filter: String
        let search: String
        let now: TimeInterval
    }

    private struct Destination: Encodable {
        let op = "watchDestination"
        let link: String
        let development: Bool
    }

    private struct DestinationAnswer: Decodable {
        let destination: String?
    }
}
