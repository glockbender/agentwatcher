import AgentWatchCore
import Foundation

/// A click on a session's row, asked of the core (`session_reach::click`, `menu_click`).
///
/// The rule asks the app about processes and asks it to act — mark the row, bring the host
/// forward — as it goes, and a question to the core is answered once. So the app sends the
/// steps it has taken, and the core runs the rule again from the start, answered from them,
/// until it needs a step the app has not taken yet (ADR-0050). Each answer is `nil` when the
/// core refused.
///
/// The rules that ask the same questions go the same way: what a click would do (`reach`),
/// whether the question to end an agent still holds, and the yes to it (`endAgent`), whose
/// ending the app then carries out.
public enum ClickCore {
    /// What the system says about an agent's terminal (`TerminalState`).
    public enum TerminalState: String, Sendable {
        case attached, lost, neverHad
    }

    /// One step the app took: a question it answered, or something it did and how that went.
    public enum Step: Encodable, Equatable, Sendable {
        case startedAt(processID: Int32, at: Date?)
        case terminalState(processID: Int32, state: TerminalState?)
        case terminalDevicePath(processID: Int32, path: String?)
        case terminalProcessChain(processID: Int32, chain: [Int32])
        /// The row as it is once marked, or `nil` when marking changed nothing.
        case markTerminalClosed(session: SessionSnapshot?)
        case focusHost(raised: Bool, tab: TabFocusAttempt)
        case tabIsGoneWithTerminalKept(gone: Bool)
        /// Whether an application holds the session, for `reach`.
        case hasApplication(has: Bool)

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case let .startedAt(processID, at):
                try container.encode("startedAt", forKey: .kind)
                try container.encode(processID, forKey: .processID)
                try container.encode(at?.timeIntervalSinceReferenceDate, forKey: .at)
            case let .terminalState(processID, state):
                try container.encode("terminalState", forKey: .kind)
                try container.encode(processID, forKey: .processID)
                try container.encode(state?.rawValue, forKey: .state)
            case let .terminalDevicePath(processID, path):
                try container.encode("terminalDevicePath", forKey: .kind)
                try container.encode(processID, forKey: .processID)
                try container.encode(path, forKey: .path)
            case let .terminalProcessChain(processID, chain):
                try container.encode("terminalProcessChain", forKey: .kind)
                try container.encode(processID, forKey: .processID)
                try container.encode(chain, forKey: .chain)
            case let .markTerminalClosed(session):
                try container.encode("markTerminalClosed", forKey: .kind)
                try container.encode(session, forKey: .session)
            case let .focusHost(raised, tab):
                try container.encode("focusHost", forKey: .kind)
                try container.encode(raised, forKey: .raised)
                try container.encode(TabForm(tab), forKey: .tab)
            case let .tabIsGoneWithTerminalKept(gone):
                try container.encode("tabIsGoneWithTerminalKept", forKey: .kind)
                try container.encode(gone, forKey: .gone)
            case let .hasApplication(has):
                try container.encode("hasApplication", forKey: .kind)
                try container.encode(has, forKey: .has)
            }
        }

        private enum Keys: String, CodingKey {
            case kind, processID, at, state, path, chain, session, raised, tab, gone, has
        }
    }

    /// The next step the rule needs, which the app takes and sends back with the rest.
    public enum Question: Decodable, Equatable, Sendable {
        case startedAt(processID: Int32)
        case terminalState(processID: Int32)
        case terminalDevicePath(processID: Int32)
        case terminalProcessChain(processID: Int32)
        case markTerminalClosed
        case focusHost
        case tabIsGoneWithTerminalKept
        case hasApplication

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            let kind = try container.decode(String.self, forKey: .kind)
            let processID = { try container.decode(Int32.self, forKey: .processID) }
            switch kind {
            case "startedAt": self = .startedAt(processID: try processID())
            case "terminalState": self = .terminalState(processID: try processID())
            case "terminalDevicePath": self = .terminalDevicePath(processID: try processID())
            case "terminalProcessChain": self = .terminalProcessChain(processID: try processID())
            case "markTerminalClosed": self = .markTerminalClosed
            case "focusHost": self = .focusHost
            case "tabIsGoneWithTerminalKept": self = .tabIsGoneWithTerminalKept
            case "hasApplication": self = .hasApplication
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A question this version does not know: \(kind)")
            }
        }

        private enum Keys: String, CodingKey { case kind, processID }
    }

    /// How a click ends an agent (`AgentEnding`).
    public enum Ending: Decodable, Equatable, Sendable {
        case discardOutput(devicePath: String)
        case hangUp(processIDs: [Int32])
        case terminate(processID: Int32)

        public init(from decoder: any Decoder) throws {
            let ending = try decoder.container(keyedBy: Keys.self)
            switch try ending.decode(String.self, forKey: .kind) {
            case "discardOutput": self = .discardOutput(devicePath: try ending.decode(String.self, forKey: .devicePath))
            case "hangUp": self = .hangUp(processIDs: try ending.decode([Int32].self, forKey: .processIDs))
            case "terminate": self = .terminate(processID: try ending.decode(Int32.self, forKey: .processID))
            case let other:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: ending, debugDescription: "An ending this version does not know: \(other)")
            }
        }

        private enum Keys: String, CodingKey { case kind, devicePath, processIDs, processID }
    }

    /// What a click on the row would do (`SessionReach`).
    public enum Reach: Decodable, Equatable, Sendable {
        case anApplication
        case nowhere
        case closedTerminal(Ending?)
        case headlessRun(Ending?)

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            switch try container.decode(String.self, forKey: .kind) {
            case "anApplication": self = .anApplication
            case "nowhere": self = .nowhere
            case "closedTerminal": self = .closedTerminal(try container.decode(Ending?.self, forKey: .ending))
            case "headlessRun": self = .headlessRun(try container.decode(Ending?.self, forKey: .ending))
            case let other:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A reach this version does not know: \(other)")
            }
        }

        private enum Keys: String, CodingKey { case kind, ending }
    }

    /// An answer of a rule that asks as it goes: the step it needs next, or what it came to under
    /// `Result.key`, with the lines for the log.
    public enum Reply<Result: Replied>: Decodable, Equatable, Sendable {
        case needs(Question)
        case done(Result, notes: [String])

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Key.self)
            if let question = try container.decodeIfPresent(Question.self, forKey: Key("ask")) {
                self = .needs(question)
                return
            }
            self = .done(
                try container.decode(Result.self, forKey: Key(Result.key)),
                notes: try container.decode([String].self, forKey: Key("notes")))
        }

        private struct Key: CodingKey {
            let stringValue: String
            init(_ name: String) { stringValue = name }
            init?(stringValue: String) { self.stringValue = stringValue }
            var intValue: Int? { nil }
            init?(intValue: Int) { nil }
        }
    }

    /// What one of those rules comes to, and the key it comes under.
    public protocol Replied: Decodable, Equatable, Sendable {
        static var key: String { get }
    }

    public struct ReachResult: Replied {
        public static let key = "reach"
        public let reach: Reach
        public init(from decoder: any Decoder) throws { reach = try Reach(from: decoder) }
    }

    public struct HoldsResult: Replied {
        public static let key = "holds"
        public let holds: Bool
        public init(from decoder: any Decoder) throws { holds = try decoder.singleValueContainer().decode(Bool.self) }
    }

    /// The way to end the agent, `nil` when nothing is to be done.
    public struct EndingResult: Replied {
        public static let key = "ending"
        public let ending: Ending?
        public init(from decoder: any Decoder) throws {
            let container = try decoder.singleValueContainer()
            ending = container.decodeNil() ? nil : try container.decode(Ending.self)
        }
    }

    /// What a click on `session`'s row would do, after `steps`.
    public static func reach(_ session: SessionSnapshot, after steps: [Step]) -> Reply<ReachResult>? {
        RustCore.ask(Ask(op: "reach", session: session, steps: steps), answering: Reply<ReachResult>.self)
    }

    /// Whether the question to end the agent still holds for `session`, `nil` when it has gone.
    public static func endAgentQuestionHolds(_ session: SessionSnapshot?, after steps: [Step]) -> Reply<HoldsResult>? {
        RustCore.ask(
            Ask(op: "endAgentQuestionHolds", session: session, steps: steps), answering: Reply<HoldsResult>.self)
    }

    /// The yes to that question for the session `id`, from `session` as it is now: `nil` when it
    /// has gone.
    public static func endAgent(id: String, _ session: SessionSnapshot?, after steps: [Step]) -> Reply<EndingResult>? {
        RustCore.ask(
            Ask(op: "endAgent", id: id, session: session, steps: steps), answering: Reply<EndingResult>.self)
    }

    /// What the click came to (`SessionClick`).
    public enum Click: Equatable, Sendable {
        case raised
        case nothingRaised
        case asksToEndAgent(Ending)
    }

    /// The core's answer: the step it needs next, or the click with the lines for the log.
    public enum Answer: Decodable, Equatable, Sendable {
        case needs(Question)
        case done(Click, notes: [String])

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if let question = try container.decodeIfPresent(Question.self, forKey: .ask) {
                self = .needs(question)
                return
            }
            let click = try container.decode(ClickForm.self, forKey: .click)
            self = .done(click.click, notes: try container.decode([String].self, forKey: .notes))
        }

        private enum Keys: String, CodingKey { case ask, click, notes }
    }

    /// A click on `session`'s row, after `steps`.
    public static func click(_ session: SessionSnapshot, after steps: [Step]) -> Answer? {
        RustCore.ask(Ask(op: "click", session: session, steps: steps), answering: Answer.self)
    }

    /// A click on a menu line, answered from its session as it is now: `nil` when it has gone.
    public static func menuClick(_ session: SessionSnapshot?, after steps: [Step]) -> Answer? {
        RustCore.ask(Ask(op: "menuClick", session: session, steps: steps), answering: Answer.self)
    }

    private struct Ask: Encodable {
        let op: String
        var id: String?
        let session: SessionSnapshot?
        let steps: [Step]

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(op, forKey: .op)
            try container.encodeIfPresent(id, forKey: .id)
            try container.encode(session, forKey: .session)
            try container.encode(steps, forKey: .steps)
        }

        private enum Keys: String, CodingKey { case op, id, session, steps }
    }

    private struct ClickForm: Decodable {
        let click: Click

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            switch try container.decode(String.self, forKey: .kind) {
            case "raised": click = .raised
            case "nothingRaised": click = .nothingRaised
            case "asksToEndAgent":
                click = .asksToEndAgent(try container.decode(Ending.self, forKey: .ending))
            case let other:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A click this version does not know: \(other)")
            }
        }

        private enum Keys: String, CodingKey { case kind, ending }
    }
}

/// `TabFocusAttempt`, under the labels the core reads and writes.
struct TabForm: Codable {
    let kind: String
    let words: String?

    init(_ tab: TabFocusAttempt) {
        switch tab {
        case .asked: (kind, words) = ("asked", nil)
        case .unaddressable: (kind, words) = ("unaddressable", nil)
        case .missing(let reason): (kind, words) = ("missing", reason)
        case .gone(let evidence): (kind, words) = ("gone", evidence)
        }
    }

    func attempt() throws -> TabFocusAttempt {
        switch (kind, words) {
        case ("asked", _): return .asked
        case ("unaddressable", _): return .unaddressable
        case ("missing", let reason?): return .missing(reason)
        case ("gone", let evidence?): return .gone(evidence)
        default:
            throw DecodingError.dataCorrupted(
                .init(codingPath: [], debugDescription: "A tab this version does not know: \(kind)"))
        }
    }
}
