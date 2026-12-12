import AgentWatchCore
import Foundation

/// The Projects & Recent window, asked of the core (`project_catalog`). Each answer is `nil`
/// when the core refused, and the caller then keeps its own rules.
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

    /// The identifiers of the chats `scope`, the filter named `filter` and `search` leave at
    /// `now`, in the order the window lists them.
    public static func visibleIDs(
        of entries: [Entry], scope: Scope, filter: String, search: String, now: Date
    ) -> [String]? {
        RustCore.ask(
            Visible(
                entries: entries, scope: scope, filter: filter, search: search,
                now: now.timeIntervalSinceReferenceDate),
            answering: [String].self)
    }

    /// The page `link` names, as the core names it (`projects`, `waiting`, `settings`); the
    /// outer `nil` is a refusal, the inner one a link that names no page.
    public static func destination(of link: String, development: Bool) -> String?? {
        RustCore.ask(Destination(link: link, development: development), answering: DestinationAnswer.self)
            .map(\.destination)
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
