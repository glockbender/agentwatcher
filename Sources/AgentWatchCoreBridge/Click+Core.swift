import AgentWatchCore
import Foundation

/// A click on a session's row, asked of the core (`session_reach::click`, `menu_click`).
///
/// The rule asks the app about processes and asks it to act — mark the row, bring the host
/// forward — as it goes, and a question to the core is answered once. So the app sends the
/// steps it has taken, and the core runs the rule again from the start, answered from them,
/// until it needs a step the app has not taken yet (ADR-0050). Each answer is `nil` when the
/// core refused.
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
            }
        }

        private enum Keys: String, CodingKey {
            case kind, processID, at, state, path, chain, session, raised, tab, gone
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
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A question this version does not know: \(kind)")
            }
        }

        private enum Keys: String, CodingKey { case kind, processID }
    }

    /// How a click ends an agent (`AgentEnding`).
    public enum Ending: Equatable, Sendable {
        case discardOutput(devicePath: String)
        case hangUp(processIDs: [Int32])
        case terminate(processID: Int32)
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
        let session: SessionSnapshot?
        let steps: [Step]

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            try container.encode(op, forKey: .op)
            try container.encode(session, forKey: .session)
            try container.encode(steps, forKey: .steps)
        }

        private enum Keys: String, CodingKey { case op, session, steps }
    }

    private struct TabForm: Encodable {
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
    }

    private struct ClickForm: Decodable {
        let click: Click

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            switch try container.decode(String.self, forKey: .kind) {
            case "raised": click = .raised
            case "nothingRaised": click = .nothingRaised
            case "asksToEndAgent":
                let ending = try container.nestedContainer(keyedBy: Keys.self, forKey: .ending)
                switch try ending.decode(String.self, forKey: .kind) {
                case "discardOutput":
                    click = .asksToEndAgent(
                        .discardOutput(devicePath: try ending.decode(String.self, forKey: .devicePath)))
                case "hangUp":
                    click = .asksToEndAgent(.hangUp(processIDs: try ending.decode([Int32].self, forKey: .processIDs)))
                case "terminate":
                    click = .asksToEndAgent(.terminate(processID: try ending.decode(Int32.self, forKey: .processID)))
                case let other:
                    throw DecodingError.dataCorruptedError(
                        forKey: .kind, in: ending, debugDescription: "An ending this version does not know: \(other)")
                }
            case let other:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A click this version does not know: \(other)")
            }
        }

        private enum Keys: String, CodingKey { case kind, ending, devicePath, processIDs, processID }
    }
}
