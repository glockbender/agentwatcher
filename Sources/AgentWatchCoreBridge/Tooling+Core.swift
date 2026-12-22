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
        case trustCodexHooks(folder: String)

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
            case "trustCodexHooks":
                self = .trustCodexHooks(folder: try container.decode(String.self, forKey: .folder))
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
    /// `codexTrust` says what Codex's folders offer about its trust in our hooks (ADR-0067):
    /// `ask`, `asking`, `trusted` or `unavailable`, by folder.
    public static func agentSections(
        defaultFolders: [AgentSource: DefaultFolder],
        folders: [AgentSource: [FolderReading]],
        home: String?,
        codexTrust: [String: String] = [:]
    ) -> [Section]? {
        ask(
            .agentSections(defaultFolders: defaultFolders, folders: folders, home: home, codexTrust: codexTrust),
            [Section].self)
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

    /// One move of the setup guide, or a question about it.
    public enum GuideAction: Equatable, Sendable {
        /// The page came on screen; the reading sent is the fresh one.
        case pageOpened
        /// The disk was read again; the reading sent is the fresh one.
        case reread
        case wantsReadingAfterEvents(Set<AgentSource>)
        case startSetup
        case choose(AgentSource)
        case back
        case finishSetup
        case connect
        case canContinue
        case continueToVerification
    }

    /// Where the guide stands after a move, and what the move asked.
    public struct Guide: Decodable, Equatable, Sendable {
        public let journey: SetupJourney?
        public let press: Press?
        public let canContinue: Bool?
        public let wantsReading: Bool?

        private enum Keys: String, CodingKey { case journey, press, canContinue, wantsReading, step, agent }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if try container.decodeNil(forKey: .journey) {
                journey = nil
            } else {
                let form = try container.nestedContainer(keyedBy: Keys.self, forKey: .journey)
                let named = try form.decode(String.self, forKey: .step)
                guard let step = SetupJourney.Step.allCases.first(where: { "\($0)" == named }) else {
                    throw DecodingError.dataCorruptedError(
                        forKey: .step, in: form, debugDescription: "no step \(named)")
                }
                journey = SetupJourney(step: step, source: try form.decodeIfPresent(AgentSource.self, forKey: .agent))
            }
            press = try container.decodeIfPresent(Press.self, forKey: .press)
            canContinue = try container.decodeIfPresent(Bool.self, forKey: .canContinue)
            wantsReading = try container.decodeIfPresent(Bool.self, forKey: .wantsReading)
        }
    }

    /// `hookStates`: the default folder's state of every agent; the reading is the guide's own,
    /// or the fresh one for `pageOpened` and `reread`.
    public static func guide(
        _ journey: SetupJourney?, hookStates: [AgentSource: ToolingInstallationState],
        receivedSources: Set<AgentSource>, action: GuideAction
    ) -> Guide? {
        ask(
            .guide(journey: journey, hookStates: hookStates, receivedSources: receivedSources, action: action),
            Guide.self)
    }

    /// `agents-heard.json` in the form the app holds: seconds since 1970 by key, and the keys of
    /// folders the app installed into itself.
    public struct HeardDocument: Codable, Equatable, Sendable {
        public var heard: [String: Double]
        public var installed: [String]

        public init(heard: [String: Double], installed: [String]) {
            self.heard = heard
            self.installed = installed
        }
    }

    /// The form to hold after a change, whether the change is worth a write, and the bytes.
    public struct HeardChange: Decodable, Equatable, Sendable {
        public let document: HeardDocument
        public let write: Bool
        public let file: String
    }

    /// A folder of an agent: `label` names a listed one, `nil` the default one.
    public enum HeardEdit: Equatable, Sendable {
        case recordInstall(AgentSource, label: String?)
        case forgetInstall(AgentSource, label: String?)
        case record(AgentSource, label: String?, at: Date)
    }

    /// What the file's bytes say, empty when they are not the file.
    public static func readAgentsHeard(_ bytes: Data) -> HeardDocument? {
        RustCore.ask(ReadHeard(), about: bytes, answering: HeardDocument.self)
    }

    public static func changeAgentsHeard(_ document: HeardDocument, _ edit: HeardEdit) -> HeardChange? {
        RustCore.ask(HeardQuestion(document: document, change: .edit(edit)), answering: HeardChange.self)
    }

    public static func delivery(_ document: HeardDocument, source: AgentSource, label: String?) -> HookDelivery? {
        guard
            let named = RustCore.ask(
                HeardQuestion(document: document, change: .delivery(source, label: label)), answering: String.self)
        else { return nil }
        switch named {
        case "arrived": return .arrived
        case "nothingSinceInstall": return .nothingSinceInstall
        case "unknown": return .unknown
        default:
            assertionFailure("The core named no delivery \(named)")
            return nil
        }
    }

    public static func hasHeard(_ document: HeardDocument, from source: AgentSource) -> Bool? {
        RustCore.ask(HeardQuestion(document: document, change: .hasHeard(source)), answering: Bool.self)
    }

    private struct ReadHeard: Encodable {
        let op = "readAgentsHeard"
    }

    struct HeardQuestion: Encodable {
        let op = "agentsHeard"
        let document: HeardDocument
        let change: Change

        enum Change: Encodable {
            case edit(HeardEdit)
            case delivery(AgentSource, label: String?)
            case hasHeard(AgentSource)

            private enum Keys: String, CodingKey { case kind, agent, label, at }

            func encode(to encoder: any Encoder) throws {
                var container = encoder.container(keyedBy: Keys.self)
                switch self {
                case let .edit(.recordInstall(source, label)):
                    try container.encode("recordInstall", forKey: .kind)
                    try container.encode(source.rawValue, forKey: .agent)
                    try container.encode(label, forKey: .label)
                case let .edit(.forgetInstall(source, label)):
                    try container.encode("forgetInstall", forKey: .kind)
                    try container.encode(source.rawValue, forKey: .agent)
                    try container.encode(label, forKey: .label)
                case let .edit(.record(source, label, at)):
                    try container.encode("record", forKey: .kind)
                    try container.encode(source.rawValue, forKey: .agent)
                    try container.encode(label, forKey: .label)
                    try container.encode(at.timeIntervalSinceReferenceDate, forKey: .at)
                case let .delivery(source, label):
                    try container.encode("delivery", forKey: .kind)
                    try container.encode(source.rawValue, forKey: .agent)
                    try container.encode(label, forKey: .label)
                case let .hasHeard(source):
                    try container.encode("hasHeard", forKey: .kind)
                    try container.encode(source.rawValue, forKey: .agent)
                }
            }
        }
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
            defaultFolders: [AgentSource: DefaultFolder], folders: [AgentSource: [FolderReading]], home: String?,
            codexTrust: [String: String])
        case senderNote(senderPath: String, isTiedToThisBuild: Bool)
        case complaint(states: [ToolingInstallationState])
        case hookStateText(state: ToolingInstallationState)
        case hookActionTitle(state: ToolingInstallationState)
        case hookNextStep(state: ToolingInstallationState, source: AgentSource, path: String, folder: String?)
        case hooksInstalledMessage(source: AgentSource, folder: String?)
        case agentInstallationText(path: String?)
        case setupWidgetToggleText(shortcut: String?)
        case setupConnectionText(state: ToolingInstallationState)
        case guide(
            journey: SetupJourney?, hookStates: [AgentSource: ToolingInstallationState],
            receivedSources: Set<AgentSource>, action: GuideAction)

        private enum Keys: String, CodingKey {
            case rule, defaultFolders, folders, home, codexTrust, senderPath, isTiedToThisBuild, states, state, agent
            case path, folder, shortcut, journey, hookStates, receivedSources, action, step, kind, sources
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .agentSections(defaultFolders, folders, home, codexTrust):
                try container.encode("agentSections", forKey: .rule)
                try container.encode(byName(defaultFolders), forKey: .defaultFolders)
                try container.encode(byName(folders), forKey: .folders)
                try container.encode(home, forKey: .home)
                if !codexTrust.isEmpty { try container.encode(codexTrust, forKey: .codexTrust) }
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
            case let .guide(journey, hookStates, receivedSources, action):
                try container.encode("guide", forKey: .rule)
                if let journey {
                    var form = container.nestedContainer(keyedBy: Keys.self, forKey: .journey)
                    try form.encode("\(journey.step)", forKey: .step)
                    try form.encode(journey.source?.rawValue, forKey: .agent)
                } else {
                    try container.encodeNil(forKey: .journey)
                }
                try container.encode(byName(hookStates.mapValues(StateForm.init)), forKey: .hookStates)
                try container.encode(receivedSources.map(\.rawValue).sorted(), forKey: .receivedSources)
                var move = container.nestedContainer(keyedBy: Keys.self, forKey: .action)
                switch action {
                case .pageOpened: try move.encode("pageOpened", forKey: .kind)
                case .reread: try move.encode("reread", forKey: .kind)
                case let .wantsReadingAfterEvents(sources):
                    try move.encode("wantsReadingAfterEvents", forKey: .kind)
                    try move.encode(sources.map(\.rawValue).sorted(), forKey: .sources)
                case .startSetup: try move.encode("startSetup", forKey: .kind)
                case let .choose(source):
                    try move.encode("choose", forKey: .kind)
                    try move.encode(source.rawValue, forKey: .agent)
                case .back: try move.encode("back", forKey: .kind)
                case .finishSetup: try move.encode("finishSetup", forKey: .kind)
                case .connect: try move.encode("connect", forKey: .kind)
                case .canContinue: try move.encode("canContinue", forKey: .kind)
                case .continueToVerification: try move.encode("continueToVerification", forKey: .kind)
                }
            }
        }

        /// Keyed by the agent's name, as the core reads it, rather than as Swift encodes a
        /// dictionary with enum keys.
        private func byName<Value>(_ values: [AgentSource: Value]) -> [String: Value] {
            Dictionary(uniqueKeysWithValues: values.map { ($0.key.rawValue, $0.value) })
        }
    }
}
