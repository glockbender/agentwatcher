import AgentWatchCore
import Foundation

/// The supervisor's small rules, asked of the core (`supervisor_bridge`, `session_reach`), with
/// the facts about processes already found. The two asked often send only what their rule reads.
/// Every answer is `nil` when the core refused.
public enum SupervisorCore {
    /// Why the question to end an agent is put, and what it calls the session.
    public struct EndAgentQuestion: Decodable, Equatable, Sendable {
        public enum Reason: String, Decodable, Sendable { case closedTerminal, headlessRun }
        public let reason: Reason
        public let name: String?
    }

    /// Which of its agent's folders an event came from.
    public enum Folder: Decodable, Equatable, Sendable {
        case `default`
        case listed(label: String)

        private enum Keys: String, CodingKey { case kind, label }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            switch try container.decode(String.self, forKey: .kind) {
            case "default": self = .default
            case "listed": self = .listed(label: try container.decode(String.self, forKey: .label))
            case let kind:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "no folder \(kind)")
            }
        }
    }

    /// How often the sweep runs, how long a session nothing vouches for may be silent, how often a
    /// waiting session's record and the machine's resources are read, and how long after its start
    /// the app looks for an update.
    public struct Timings: Decodable, Sendable {
        public let maintenanceInterval: TimeInterval
        public let disconnectAfter: TimeInterval
        public let recordReadInterval: TimeInterval
        public let resourceInterval: TimeInterval
        public let firstUpdateCheck: TimeInterval
    }

    /// What a click does with the application a session is in.
    public enum FocusPlan: Decodable, Equatable, Sendable {
        /// Nothing comes forward, and why.
        case nothing(TabFocusAttempt)
        /// The session's own link is sent, and the application is not raised apart from it.
        case openLink
        case raise(everyWindow: Bool)

        private enum Keys: String, CodingKey { case plan, tab, everyWindow }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            switch try container.decode(String.self, forKey: .plan) {
            case "nothing": self = .nothing(try container.decode(TabForm.self, forKey: .tab).attempt())
            case "openLink": self = .openLink
            case "raise": self = .raise(everyWindow: try container.decode(Bool.self, forKey: .everyWindow))
            case let plan:
                throw DecodingError.dataCorruptedError(
                    forKey: .plan, in: container, debugDescription: "no plan \(plan)")
            }
        }
    }

    /// The way to a session's tab, without the address an addressed one has.
    public enum Route: Encodable {
        case ghostty
        case desktopClient
        case noTab(TabFocusAttempt)

        private enum Keys: String, CodingKey { case kind, tab }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case .ghostty: try container.encode("ghostty", forKey: .kind)
            case .desktopClient: try container.encode("desktopClient", forKey: .kind)
            case .noTab(let tab):
                try container.encode("noTab", forKey: .kind)
                try container.encode(TabForm(tab), forKey: .tab)
            }
        }
    }

    /// The desktop client asked for a session, with what names the session there.
    public enum DesktopClient: Encodable {
        /// Claude Code's record of the row's process as text, and when the process holding that
        /// number started.
        case claude(record: String?, startedAt: Date?)
        /// The name of the transcript found for the row, without its extension.
        case codex(transcriptStem: String?)

        private enum Keys: String, CodingKey { case kind, record, startedAt, transcriptStem }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .claude(record, startedAt):
                try container.encode("claude", forKey: .kind)
                try container.encode(record, forKey: .record)
                try container.encode(startedAt, forKey: .startedAt)
            case .codex(let stem):
                try container.encode("codex", forKey: .kind)
                try container.encode(stem, forKey: .transcriptStem)
            }
        }
    }

    /// The way to a session in its desktop client.
    public enum DesktopRoute: Decodable, Equatable, Sendable {
        case link(String)
        case noTab(TabFocusAttempt)

        private enum Keys: String, CodingKey { case link, noTab }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if let link = try container.decodeIfPresent(String.self, forKey: .link) {
                self = .link(link)
            } else {
                self = .noTab(try container.decode(TabForm.self, forKey: .noTab).attempt())
            }
        }
    }

    public static let timings = RustCore.require(Envelope(rule: .timings), answering: Timings.self)

    /// The process whose exit ends the session, `nil` when the row is watched another way.
    public static func watchedProcess(of session: SessionSnapshot) -> Int32? {
        ask(.watchedProcess(session: session), Int32?.self) ?? nil
    }

    /// Whether a process started at `startedAt` can be the agent last heard at `lastObservedAt`.
    public static func isStillTheAgent(startedAt: Date?, lastObservedAt: Date) -> Bool? {
        ask(.isStillTheAgent(startedAt: startedAt, lastObservedAt: lastObservedAt), Bool.self)
    }

    public static func focusPlan(
        hostKind: SessionClientKind?, route: Route, requireDesktopLink: Bool, desktopApplication: Bool
    ) -> FocusPlan? {
        ask(
            .focusPlan(
                hostKind: hostKind, route: route, requireDesktopLink: requireDesktopLink,
                desktopApplication: desktopApplication), FocusPlan.self)
    }

    public static func desktopRoute(of session: SessionSnapshot, in client: DesktopClient) -> DesktopRoute? {
        ask(.desktopRoute(session: session, client: client), DesktopRoute.self)
    }

    /// Whether the sweep has anything to do, from the rows' phases; `keepClosedFor` is `nil`
    /// while a closed row is kept until dismissed.
    public static func hasMaintenanceWork(phases: [SessionPhase], keepClosedFor: TimeInterval?) -> Bool? {
        ask(.hasMaintenanceWork(phases: phases, keepClosedFor: keepClosedFor), Bool.self)
    }

    public static func claudeIsWorking(_ sessions: [SessionSnapshot]) -> Bool? {
        ask(.claudeIsWorking(sessions: sessions), Bool.self)
    }

    public static func endAgentQuestion(_ session: SessionSnapshot) -> EndAgentQuestion? {
        ask(.endAgentQuestion(session: session), EndAgentQuestion?.self) ?? nil
    }

    /// Whether an ending may reach `processID`: never zero, one or a negative number, which
    /// `kill` reads as a group or as everything, and never the app itself.
    public static func mayTerminate(_ processID: Int32, ownProcessID: Int32) -> Bool? {
        ask(.mayTerminate(processID: processID, ownProcessID: ownProcessID), Bool.self)
    }

    /// The programs that may be showing the session's thread, which works in `folder`, by their
    /// process numbers (`codex_clients::clients_of`).
    public static func codexClients(
        of session: SessionSnapshot, folder: String?, among programs: [CodexTerminalProgram]
    ) -> [Int32]? {
        ask(.codexClients(session: session, folder: folder, programs: programs), [Int32].self)
    }

    /// `label` as the request carries it; `defaultFolder` is the default folder's canonical path.
    public static func reportingFolder(label: String?, defaultFolder: String) -> Folder? {
        ask(.reportingFolder(label: label, defaultFolder: defaultFolder), Folder.self)
    }

    /// `startedAt`: when the process holding the agent's number started, `nil` when none does.
    /// `desktopAppRunning`: whether the agent's desktop app runs, `nil` when it has none.
    public static func isHostAlive(
        _ session: SessionSnapshot, startedAt: Date?, desktopAppRunning: Bool?
    ) -> Bool? {
        ask(.isHostAlive(session: session, startedAt: startedAt, desktopAppRunning: desktopAppRunning), Bool.self)
    }

    private static func ask<Result: Decodable>(_ rule: Rule, _ answer: Result.Type) -> Result? {
        RustCore.ask(Envelope(rule: rule), answering: answer)
    }

    private struct Envelope: Encodable {
        let op = "supervisorRule"
        let rule: Rule
    }

    private enum Rule: Encodable {
        case hasMaintenanceWork(phases: [SessionPhase], keepClosedFor: TimeInterval?)
        case claudeIsWorking(sessions: [SessionSnapshot])
        case endAgentQuestion(session: SessionSnapshot)
        case mayTerminate(processID: Int32, ownProcessID: Int32)
        case codexClients(session: SessionSnapshot, folder: String?, programs: [CodexTerminalProgram])
        case reportingFolder(label: String?, defaultFolder: String)
        case isHostAlive(session: SessionSnapshot, startedAt: Date?, desktopAppRunning: Bool?)
        case timings
        case watchedProcess(session: SessionSnapshot)
        case isStillTheAgent(startedAt: Date?, lastObservedAt: Date)
        case focusPlan(
            hostKind: SessionClientKind?, route: Route, requireDesktopLink: Bool, desktopApplication: Bool)
        case desktopRoute(session: SessionSnapshot, client: DesktopClient)

        private enum Keys: String, CodingKey {
            case rule, phases, keepClosedFor, sessions, session, label, defaultFolder, startedAt
            case desktopAppRunning, processID, ownProcessID, folder, programs, lastObservedAt
            case hostKind, route, requireDesktopLink, desktopApplication, client
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .hasMaintenanceWork(phases, keepClosedFor):
                try container.encode("hasMaintenanceWork", forKey: .rule)
                try container.encode(phases, forKey: .phases)
                try container.encode(keepClosedFor, forKey: .keepClosedFor)
            case let .claudeIsWorking(sessions):
                try container.encode("claudeIsWorking", forKey: .rule)
                try container.encode(sessions, forKey: .sessions)
            case let .endAgentQuestion(session):
                try container.encode("endAgentQuestion", forKey: .rule)
                try container.encode(session, forKey: .session)
            case let .mayTerminate(processID, ownProcessID):
                try container.encode("mayTerminate", forKey: .rule)
                try container.encode(processID, forKey: .processID)
                try container.encode(ownProcessID, forKey: .ownProcessID)
            case let .codexClients(session, folder, programs):
                try container.encode("codexClients", forKey: .rule)
                try container.encode(session, forKey: .session)
                try container.encode(folder, forKey: .folder)
                try container.encode(programs, forKey: .programs)
            case let .reportingFolder(label, defaultFolder):
                try container.encode("reportingFolder", forKey: .rule)
                try container.encode(label, forKey: .label)
                try container.encode(defaultFolder, forKey: .defaultFolder)
            case let .isHostAlive(session, startedAt, desktopAppRunning):
                try container.encode("isHostAlive", forKey: .rule)
                try container.encode(session, forKey: .session)
                try container.encode(startedAt, forKey: .startedAt)
                try container.encode(desktopAppRunning, forKey: .desktopAppRunning)
            case .timings: try container.encode("timings", forKey: .rule)
            case .watchedProcess(let session):
                try container.encode("watchedProcess", forKey: .rule)
                try container.encode(session, forKey: .session)
            case let .isStillTheAgent(startedAt, lastObservedAt):
                try container.encode("isStillTheAgent", forKey: .rule)
                try container.encode(startedAt, forKey: .startedAt)
                try container.encode(lastObservedAt, forKey: .lastObservedAt)
            case let .focusPlan(hostKind, route, requireDesktopLink, desktopApplication):
                try container.encode("focusPlan", forKey: .rule)
                try container.encode(hostKind, forKey: .hostKind)
                try container.encode(route, forKey: .route)
                try container.encode(requireDesktopLink, forKey: .requireDesktopLink)
                try container.encode(desktopApplication, forKey: .desktopApplication)
            case let .desktopRoute(session, client):
                try container.encode("desktopRoute", forKey: .rule)
                try container.encode(session, forKey: .session)
                try container.encode(client, forKey: .client)
            }
        }
    }
}
