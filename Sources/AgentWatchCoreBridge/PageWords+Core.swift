import AgentWatchCore
import Foundation

/// The words of the Resources page, the Usage by profile page and the question before an agent
/// is ended, asked of the core (`resources_page`, `usage_profiles`, `end_agent_question`).
public enum PageWordsCore {
    /// Everything the Resources page says that is not a figure.
    public struct ResourcesWords: Codable, Equatable, Sendable {
        public let watchSwitch: String
        public let watchNote: String
        public let showHeader: String
        public let menuSwitch: String
        public let cardSwitch: String
        public let showNoteOn: String
        public let showNoteOff: String
        public let machineHeader: String
        public let machineNote: String
        /// The lines' titles, in the order they stand.
        public let titles: [String]

        public init(
            watchSwitch: String, watchNote: String, showHeader: String, menuSwitch: String, cardSwitch: String,
            showNoteOn: String, showNoteOff: String, machineHeader: String, machineNote: String, titles: [String]
        ) {
            self.watchSwitch = watchSwitch
            self.watchNote = watchNote
            self.showHeader = showHeader
            self.menuSwitch = menuSwitch
            self.cardSwitch = cardSwitch
            self.showNoteOn = showNoteOn
            self.showNoteOff = showNoteOff
            self.machineHeader = machineHeader
            self.machineNote = machineNote
            self.titles = titles
        }
    }

    /// One line of what the machine reads now.
    public struct Line: Codable, Equatable, Sendable {
        public let title: String
        public let value: String

        public init(title: String, value: String) {
            self.title = title
            self.value = value
        }
    }

    /// Everything the Usage by profile page says that is not a reading.
    public struct UsageWords: Codable, Equatable, Sendable {
        public let title: String
        public let refresh: String
        public let profileNote: String
        public let fiveHours: String
        public let sevenDays: String
        public let renewalUnknown: String
        /// By status: `transcriptsOff`, `reading`, `none`.
        public let codexNotes: [String: String]

        public init(
            title: String, refresh: String, profileNote: String, fiveHours: String, sevenDays: String,
            renewalUnknown: String, codexNotes: [String: String]
        ) {
            self.title = title
            self.refresh = refresh
            self.profileNote = profileNote
            self.fiveHours = fiveHours
            self.sevenDays = sevenDays
            self.renewalUnknown = renewalUnknown
            self.codexNotes = codexNotes
        }
    }

    /// The question before an agent is ended.
    public struct EndAgentWords: Codable, Equatable, Sendable {
        public let heading: String
        public let explanation: String
        public let shortQuestion: String

        public init(heading: String, explanation: String, shortQuestion: String) {
            self.heading = heading
            self.explanation = explanation
            self.shortQuestion = shortQuestion
        }
    }

    public static func resourcesWords() -> ResourcesWords? {
        RustCore.ask(Envelope(rule: Rule(rule: "resourcesWords")), answering: ResourcesWords.self)
    }

    /// The Resources page's lines for `report`. `nil` when the core does not answer, and when the
    /// report was not counted by the core — it then has no `basis` to send.
    public static func resourcesLines(report: ResourceReport?, isOn: Bool, isReading: Bool) -> [Line]? {
        if report != nil, report?.basis == nil {
            return nil
        }
        return RustCore.ask(
            Envelope(rule: Rule(rule: "resourcesLines", basis: report?.basis, isOn: isOn, isReading: isReading)),
            answering: [Line].self)
    }

    public static func usageWords() -> UsageWords? {
        RustCore.ask(Envelope(rule: Rule(rule: "usageWords")), answering: UsageWords.self)
    }

    /// What a Codex folder shows: `transcriptsOff`, `reading`, `found` or `none`.
    public static func codexStatus(readsTranscripts: Bool, hasUsage: Bool, loading: Bool) -> String? {
        RustCore.ask(
            Envelope(
                rule: Rule(
                    rule: "codexStatus", readsTranscripts: readsTranscripts, hasUsage: hasUsage, loading: loading)),
            answering: String.self)
    }

    /// The note a Claude folder shows in place of a reading; the inner `nil` is a folder that
    /// shows its reading.
    public static func claudeNote(isDefaultFolder: Bool, hasReading: Bool) -> String?? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "claudeNote", isDefaultFolder: isDefaultFolder, hasReading: hasReading)),
            answering: String?.self)
    }

    /// `reason` is `closedTerminal` or `headlessRun`.
    public static func endAgent(reason: String, name: String?) -> EndAgentWords? {
        RustCore.ask(Envelope(rule: Rule(rule: "endAgent", reason: reason, name: name)), answering: EndAgentWords.self)
    }

    private struct Envelope: Encodable {
        let op = "pageWordsRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var basis: String?
        var isOn: Bool?
        var isReading: Bool?
        var readsTranscripts: Bool?
        var hasUsage: Bool?
        var loading: Bool?
        var isDefaultFolder: Bool?
        var hasReading: Bool?
        var reason: String?
        var name: String?
    }
}
