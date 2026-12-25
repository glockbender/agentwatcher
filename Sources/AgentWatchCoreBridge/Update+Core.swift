import AgentWatchCore
import Foundation

/// The part of the list of changes a person updating has not seen, asked of the core
/// (`changelog`).
public enum ChangelogCore {
    /// The sections after the installed version, up to the offered one, or `nil` with none.
    public static func unseen(in text: String, installed: String, offered: String) -> String? {
        UpdateQuestion.ask(
            UpdateQuestion.Rule(rule: "unseen", text: text, installed: installed, offered: offered),
            answering: String?.self) ?? nil
    }

    /// A line of the update window. Code, emphasis and links inside it are still Markdown.
    public struct NoteLine: Decodable, Equatable, Sendable {
        public enum Kind: String, Decodable, Sendable {
            /// A version with its date.
            case version
            /// A section's name — `Added`, `Fixed`.
            case section
            case bullet
            case text
        }
        public let kind: Kind
        public let text: String

        public init(kind: Kind, text: String) {
            self.kind = kind
            self.text = text
        }
    }

    /// The lines the window sets for `text`; the text as it is, one line, without an answer.
    public static func noteLines(of text: String) -> [NoteLine] {
        UpdateQuestion.ask(UpdateQuestion.Rule(rule: "noteLines", text: text), answering: [NoteLine].self)
            ?? [NoteLine(kind: .text, text: text)]
    }
}

/// The one message a second copy of the app sends the first, asked of the core (`wire::control`).
/// It carries nothing of an agent's and never comes from a hook.
public enum LocalControl {
    /// The request that asks the running copy to show itself.
    public static let revealRequest = UpdateQuestion.require(
        UpdateQuestion.Rule(rule: "reveal"), answering: HookIngressRequest.self)

    /// Whether a request is exactly that one. The core is asked only about a request that names
    /// the same event: every hook of every agent comes through here.
    public static func isReveal(_ request: HookIngressRequest) -> Bool {
        guard request.declaredEvent == revealRequest.declaredEvent else { return false }
        return UpdateQuestion.ask(UpdateQuestion.Rule(rule: "isReveal", request: request), answering: Bool.self)
            ?? false
    }
}

private struct UpdateQuestion: Encodable {
    struct Rule: Encodable {
        let rule: String
        var text: String?
        var installed: String?
        var offered: String?
        var request: HookIngressRequest?
    }

    let op = "updateRule"
    let rule: Rule

    static func ask<Answer: Decodable>(_ rule: Rule, answering: Answer.Type) -> Answer? {
        RustCore.ask(Self(rule: rule), answering: answering)
    }

    static func require<Answer: Decodable>(_ rule: Rule, answering: Answer.Type) -> Answer {
        RustCore.require(Self(rule: rule), answering: answering)
    }
}
