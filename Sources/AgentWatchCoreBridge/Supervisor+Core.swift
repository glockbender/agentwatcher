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

    /// Whether the sweep has anything to do, from the rows' phases; `keepClosedFor` is `nil`
    /// while a closed row is kept until dismissed.
    public static func hasMaintenanceWork(phases: [SessionPhase], keepClosedFor: TimeInterval?) -> Bool? {
        ask(.hasMaintenanceWork(phases: phases, keepClosedFor: keepClosedFor), Bool.self)
    }

    public static func claudeIsWorking(_ sessions: [SessionSnapshot]) -> Bool? {
        ask(.claudeIsWorking(sessions: sessions), Bool.self)
    }

    public static func endAgentQuestion(_ session: SessionSnapshot) -> EndAgentQuestion? {
        ask(.endAgentQuestion(session: session), EndAgentQuestion.self)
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

        private enum Keys: String, CodingKey {
            case rule, phases, keepClosedFor, sessions, session, label, defaultFolder, startedAt
            case desktopAppRunning, processID, ownProcessID, folder, programs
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
            }
        }
    }
}
