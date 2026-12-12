import AgentWatchCore
import Foundation

/// The Tooling page's rules, asked of the core (`tooling_bridge`, `tooling_page`, `tooling_text`)
/// with what the app read from the disk. Every answer is `nil` when the core refused; an answer
/// that may itself be nothing comes back as `.some(nil)`.
public enum ToolingCore {
    /// One row of the page, as the core builds it.
    public struct Row: Decodable, Equatable, Sendable {
        public enum Status: String, Decodable, Sendable { case running, notRunning }
        public let title: String
        public let status: Status?
        public let state: String
        public let details: [String]
        public let nextStep: String?
        public let actions: [Action]
    }

    public struct Action: Decodable, Equatable, Sendable {
        public let title: String
        public let press: Press
        public let isEnabled: Bool
        public let hint: String?
    }

    public enum Press: Decodable, Equatable, Sendable {
        case defaultHooks(AgentSource)
        case installHooks(AgentSource)
        case idePluginsPage(dataDirectoryName: String)
        case idePluginCheck(dataDirectoryName: String)
        case folderHooks(source: AgentSource, folder: String)
        case addFolder(AgentSource)
        case forgetFolder(source: AgentSource, folder: String)

        private enum Keys: String, CodingKey { case kind, agent, folder, dataDirectoryName }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            let agent = { try container.decode(AgentSource.self, forKey: .agent) }
            switch try container.decode(String.self, forKey: .kind) {
            case "defaultHooks": self = .defaultHooks(try agent())
            case "installHooks": self = .installHooks(try agent())
            case "idePluginsPage":
                self = .idePluginsPage(dataDirectoryName: try container.decode(String.self, forKey: .dataDirectoryName))
            case "idePluginCheck":
                self = .idePluginCheck(dataDirectoryName: try container.decode(String.self, forKey: .dataDirectoryName))
            case "folderHooks":
                self = .folderHooks(source: try agent(), folder: try container.decode(String.self, forKey: .folder))
            case "addFolder": self = .addFolder(try agent())
            case "forgetFolder":
                self = .forgetFolder(source: try agent(), folder: try container.decode(String.self, forKey: .folder))
            case let kind:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "no press \(kind)")
            }
        }
    }

    public struct Section: Decodable, Equatable, Sendable {
        public let title: String
        public let rows: [Row]
    }

    /// The default folder of one agent: where its hooks stand and the file this app writes there.
    public struct DefaultFolder: Encodable, Sendable {
        let state: ToolingInstallationState
        let hooksPath: String

        public init(state: ToolingInstallationState, hooksPath: String) {
            self.state = state
            self.hooksPath = hooksPath
        }

        private enum Keys: String, CodingKey { case state, hooksPath }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(StateForm(state), forKey: .state)
            try container.encode(hooksPath, forKey: .hooksPath)
        }
    }

    /// One of an agent's folders, as the app read it.
    public struct FolderReading: Encodable, Sendable {
        let folder: String
        let isDefault: Bool
        let exists: Bool
        let state: ToolingInstallationState
        let hooksPath: String

        public init(folder: String, isDefault: Bool, exists: Bool, state: ToolingInstallationState, hooksPath: String) {
            self.folder = folder
            self.isDefault = isDefault
            self.exists = exists
            self.state = state
            self.hooksPath = hooksPath
        }

        private enum Keys: String, CodingKey { case folder, isDefault, exists, state, hooksPath }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(folder, forKey: .folder)
            try container.encode(isDefault, forKey: .isDefault)
            try container.encode(exists, forKey: .exists)
            try container.encode(StateForm(state), forKey: .state)
            try container.encode(hooksPath, forKey: .hooksPath)
        }
    }

    /// The agents' sections, in the order the agents are declared. `defaultFolders` names every
    /// agent; `home` is the account's home folder, which a listed folder's title is written from.
    public static func agentSections(
        defaultFolders: [AgentSource: DefaultFolder],
        folders: [AgentSource: [FolderReading]],
        home: String?
    ) -> [Section]? {
        ask(.agentSections(defaultFolders: defaultFolders, folders: folders, home: home), [Section].self)
    }

    public static func senderNote(senderPath: String, isTiedToThisBuild: Bool) -> Row?? {
        ask(.senderNote(senderPath: senderPath, isTiedToThisBuild: isTiedToThisBuild), Row?.self)
    }

    /// `states`: every folder's of every agent.
    public static func complaint(states: [ToolingInstallationState]) -> String?? {
        ask(.complaint(states: states), String?.self)
    }

    public static func hookStateText(_ state: ToolingInstallationState) -> String? {
        ask(.hookStateText(state: state), String.self)
    }

    public static func hookActionTitle(_ state: ToolingInstallationState) -> String?? {
        ask(.hookActionTitle(state: state), String?.self)
    }

    /// `folder`: a listed folder, `nil` for the agent's default one.
    public static func hookNextStep(
        _ state: ToolingInstallationState, source: AgentSource, path: String, folder: String?
    ) -> String?? {
        ask(.hookNextStep(state: state, source: source, path: path, folder: folder), String?.self)
    }

    public static func hooksInstalledMessage(for source: AgentSource, folder: String?) -> String? {
        ask(.hooksInstalledMessage(source: source, folder: folder), String.self)
    }

    /// `path`: where the agent's program was found, `nil` when it was not.
    public static func agentInstallationText(_ path: String?) -> String? {
        ask(.agentInstallationText(path: path), String.self)
    }

    public static func setupWidgetToggleText(shortcut: String?) -> String? {
        ask(.setupWidgetToggleText(shortcut: shortcut), String.self)
    }

    public static func setupConnectionText(_ state: ToolingInstallationState) -> String? {
        ask(.setupConnectionText(state: state), String.self)
    }

    /// Hears each question as it is sent, for the fixture to check what the core gets.
    @TaskLocal static var hears: (@Sendable (Data) -> Void)?

    private static func ask<Result: Decodable>(_ rule: Rule, _ answer: Result.Type) -> Result? {
        if let hears, let question = try? JSONEncoder().encode(rule) {
            hears(question)
        }
        return RustCore.ask(Envelope(rule: rule), answering: answer)
    }

    private struct Envelope: Encodable {
        let op = "toolingRule"
        let rule: Rule
    }

    /// A state as the core reads it: `kind`, with `missing` or `senderPaths` where it has them.
    struct StateForm: Encodable {
        let state: ToolingInstallationState

        init(_ state: ToolingInstallationState) { self.state = state }

        private enum Keys: String, CodingKey { case kind, missing, senderPaths }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch state {
            case .absent: try container.encode("absent", forKey: .kind)
            case .installed: try container.encode("installed", forKey: .kind)
            case .unheard: try container.encode("unheard", forKey: .kind)
            case let .incomplete(missing):
                try container.encode("incomplete", forKey: .kind)
                try container.encode(missing, forKey: .missing)
            case let .stale(senderPaths):
                try container.encode("stale", forKey: .kind)
                try container.encode(senderPaths, forKey: .senderPaths)
            case .unreadable: try container.encode("unreadable", forKey: .kind)
            }
        }
    }

    private enum Rule: Encodable {
        case agentSections(
            defaultFolders: [AgentSource: DefaultFolder], folders: [AgentSource: [FolderReading]], home: String?)
        case senderNote(senderPath: String, isTiedToThisBuild: Bool)
        case complaint(states: [ToolingInstallationState])
        case hookStateText(state: ToolingInstallationState)
        case hookActionTitle(state: ToolingInstallationState)
        case hookNextStep(state: ToolingInstallationState, source: AgentSource, path: String, folder: String?)
        case hooksInstalledMessage(source: AgentSource, folder: String?)
        case agentInstallationText(path: String?)
        case setupWidgetToggleText(shortcut: String?)
        case setupConnectionText(state: ToolingInstallationState)

        private enum Keys: String, CodingKey {
            case rule, defaultFolders, folders, home, senderPath, isTiedToThisBuild, states, state, agent
            case path, folder, shortcut
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .agentSections(defaultFolders, folders, home):
                try container.encode("agentSections", forKey: .rule)
                try container.encode(byName(defaultFolders), forKey: .defaultFolders)
                try container.encode(byName(folders), forKey: .folders)
                try container.encode(home, forKey: .home)
            case let .senderNote(senderPath, isTiedToThisBuild):
                try container.encode("senderNote", forKey: .rule)
                try container.encode(senderPath, forKey: .senderPath)
                try container.encode(isTiedToThisBuild, forKey: .isTiedToThisBuild)
            case let .complaint(states):
                try container.encode("complaint", forKey: .rule)
                try container.encode(states.map(StateForm.init), forKey: .states)
            case let .hookStateText(state):
                try container.encode("hookStateText", forKey: .rule)
                try container.encode(StateForm(state), forKey: .state)
            case let .hookActionTitle(state):
                try container.encode("hookActionTitle", forKey: .rule)
                try container.encode(StateForm(state), forKey: .state)
            case let .hookNextStep(state, source, path, folder):
                try container.encode("hookNextStep", forKey: .rule)
                try container.encode(StateForm(state), forKey: .state)
                try container.encode(source.rawValue, forKey: .agent)
                try container.encode(path, forKey: .path)
                try container.encode(folder, forKey: .folder)
            case let .hooksInstalledMessage(source, folder):
                try container.encode("hooksInstalledMessage", forKey: .rule)
                try container.encode(source.rawValue, forKey: .agent)
                try container.encode(folder, forKey: .folder)
            case let .agentInstallationText(path):
                try container.encode("agentInstallationText", forKey: .rule)
                try container.encode(path, forKey: .path)
            case let .setupWidgetToggleText(shortcut):
                try container.encode("setupWidgetToggleText", forKey: .rule)
                try container.encode(shortcut, forKey: .shortcut)
            case let .setupConnectionText(state):
                try container.encode("setupConnectionText", forKey: .rule)
                try container.encode(StateForm(state), forKey: .state)
            }
        }

        /// Keyed by the agent's name, as the core reads it, rather than as Swift encodes a
        /// dictionary with enum keys.
        private func byName<Value>(_ values: [AgentSource: Value]) -> [String: Value] {
            Dictionary(uniqueKeysWithValues: values.map { ($0.key.rawValue, $0.value) })
        }
    }
}
