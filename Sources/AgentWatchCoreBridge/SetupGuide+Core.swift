import AgentWatchCore

/// What the guide that connects an agent says, by the core (`setup_guide`). Where the guide goes is
/// `ToolingCore.guide`'s.
public enum SetupGuideCore {
    /// The words that stand whatever the Mac says.
    public struct Words: Decodable, Sendable {
        public let overviewTitle, overviewButton, overviewFootnote: String
        public let heading, title, text: String
        public let stepTitles: [String]
        public let back, continueTitle, hooksExplained, readTheWidget: String
        /// The empty widget's button that opens the guide, and how it is read out.
        public let connectAgent, connectAgentSpoken: String
        private let stepIndexes: [String: Int]
        private let finish, choose: [String: String]

        /// Which of `stepTitles` is the current one.
        public func stepIndex(_ step: SetupJourney.Step) -> Int { stepIndexes["\(step)"] ?? 0 }
        /// The button that leaves the guide.
        public func finishTitle(_ step: SetupJourney.Step) -> String { finish["\(step)"] ?? "" }
        /// The button that chooses an agent.
        public func chooseTitle(_ source: AgentSource) -> String { choose[source.rawValue] ?? "" }
    }

    /// The second step: connecting the chosen agent.
    public struct Connecting: Decodable, Equatable, Sendable {
        public let heading: String
        /// Where the connection stands.
        public let connection: String
        /// Which file the button writes.
        public let writes: String
        /// The button that connects or repairs; `nil` when there is nothing to write.
        public let button: String?
        /// What a person does about a file the app cannot read.
        public let nextStep: String?
    }

    /// The last step: trying the agent.
    public struct Trying: Decodable, Equatable, Sendable {
        public let heading: String
        /// Whether having Codex trust the hooks is offered here, and whether it can be pressed.
        public let trustButton: Bool?
        public let whatToDo: String
        public let signal: String
        /// Said when the hooks are gone or broken by now.
        public let problem: String?
        /// How to read the widget.
        public let widget: String
    }

    public static let words = RustCore.require(Question(rule: Rule(rule: "words")), answering: Words.self)

    /// `path` is the file the agent's hooks go into.
    public static func connecting(
        _ source: AgentSource, state: ToolingInstallationState, path: String
    ) -> Connecting? {
        ask(Rule(rule: "connecting", agent: source.rawValue, state: .init(state), path: path), Connecting.self)
    }

    /// `ready`: the agent has been heard from. `trust` is what Codex's default folder offers;
    /// `shortcut` is there only while it works.
    public static func trying(
        _ source: AgentSource, state: ToolingInstallationState, ready: Bool, trust: String?, shortcut: String?
    ) -> Trying? {
        ask(
            Rule(
                rule: "trying", agent: source.rawValue, state: .init(state), ready: ready, trust: trust,
                shortcut: shortcut),
            Trying.self)
    }

    private static func ask<Answer: Decodable>(_ rule: Rule, _ answer: Answer.Type) -> Answer? {
        RustCore.ask(Question(rule: rule), answering: answer)
    }

    private struct Question: Encodable {
        let op = "setupGuideRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var agent: String?
        var state: ToolingCore.StateForm?
        var path: String?
        var ready: Bool?
        var trust: String?
        var shortcut: String?
    }
}
