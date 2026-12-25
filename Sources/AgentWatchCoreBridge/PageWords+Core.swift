import AgentWatchCore
import Foundation

/// The words of the Resources page, the Usage by profile page and the question before an agent
/// is ended, asked of the core (`resources_page`, `usage_profiles`, `end_agent_question`). A question
/// made only of names and switches always has an answer; one that carries a report or a session's
/// name answers `nil` when the core refuses it.
public enum PageWordsCore {
    /// Everything the Resources page says that is not a figure.
    public struct ResourcesWords: Decodable, Equatable, Sendable {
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
    }

    /// One line of what the machine reads now.
    public struct Line: Decodable, Equatable, Sendable {
        public let title: String
        public let value: String
    }

    /// Everything the Usage by profile page says that is not a reading.
    public struct UsageWords: Decodable, Equatable, Sendable {
        public let title: String
        public let refresh: String
        public let profileNote: String
        /// By status: `transcriptsOff`, `reading`, `none`.
        public let codexNotes: [String: String]
    }

    /// The question before an agent is ended.
    public struct EndAgentWords: Decodable, Equatable, Sendable {
        public let heading: String
        public let explanation: String
        public let shortQuestion: String
        /// The two buttons.
        public let cancel: String
        public let end: String
    }

    public static func resourcesWords() -> ResourcesWords {
        RustCore.require(Envelope(rule: Rule(rule: "resourcesWords")), answering: ResourcesWords.self)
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

    public static func usageWords() -> UsageWords {
        RustCore.require(Envelope(rule: Rule(rule: "usageWords")), answering: UsageWords.self)
    }

    /// What a Codex folder shows: `transcriptsOff`, `reading`, `found` or `none`.
    public static func codexStatus(readsTranscripts: Bool, hasUsage: Bool, loading: Bool) -> String {
        RustCore.require(
            Envelope(
                rule: Rule(
                    rule: "codexStatus", readsTranscripts: readsTranscripts, hasUsage: hasUsage, loading: loading)),
            answering: String.self)
    }

    /// The note a Claude folder shows in place of a reading, or `nil` when it shows one.
    public static func claudeNote(isDefaultFolder: Bool, hasReading: Bool) -> String? {
        RustCore.require(
            Envelope(rule: Rule(rule: "claudeNote", isDefaultFolder: isDefaultFolder, hasReading: hasReading)),
            answering: String?.self)
    }

    /// A folder's reading in words.
    public struct UsageReading: Decodable, Equatable, Sendable {
        public let observed: String
        /// Each window's name, what is left of it and when it starts afresh.
        public let windows: [[String]]
    }

    /// `limits` in words, with dates as `date` writes them.
    public static func usageReading(of limits: AgentUsageLimits, date: (Date) -> String) -> UsageReading? {
        func window(_ window: UsageWindow?) -> ReadingRule.Window? {
            window.map { .init(usedPercentage: $0.usedPercentage, renewal: $0.resetsAt.map(date)) }
        }
        return RustCore.ask(
            ReadingQuestion(
                rule: ReadingRule(
                    observed: date(limits.observedAt), fiveHours: window(limits.fiveHour),
                    sevenDays: window(limits.sevenDay))),
            answering: UsageReading.self)
    }

    /// A Codex chat's own total beside its name.
    public static func tokens(inChat title: String?, count: Int) -> String? {
        RustCore.ask(Envelope(rule: Rule(rule: "tokensInChat", title: title, count: count)), answering: String.self)
    }

    private struct ReadingQuestion: Encodable {
        let op = "pageWordsRule"
        let rule: ReadingRule
    }

    private struct ReadingRule: Encodable {
        struct Window: Encodable {
            let usedPercentage: Double
            let renewal: String?
        }
        let rule = "usageReading"
        let observed: String
        let fiveHours: Window?
        let sevenDays: Window?
    }

    /// The question naming the session. `reason` is `closedTerminal` or `headlessRun`.
    public static func endAgent(reason: String, name: String) -> EndAgentWords? {
        RustCore.ask(Envelope(rule: Rule(rule: "endAgent", reason: reason, name: name)), answering: EndAgentWords.self)
    }

    /// The question that names no session.
    public static func endAgent(reason: String) -> EndAgentWords {
        RustCore.require(Envelope(rule: Rule(rule: "endAgent", reason: reason)), answering: EndAgentWords.self)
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
        var title: String?
        var count: Int?
    }
}
