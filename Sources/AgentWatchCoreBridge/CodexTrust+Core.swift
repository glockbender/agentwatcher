import Foundation

/// Having Codex trust Agent Watch's hooks, asked of the Rust core
/// (`native/core/src/codex_trust.rs`, ADR-0067): what is said to Codex's server, what its answers
/// mean, which of the listed hooks are ours and the words of the question. Starting the server,
/// waiting for its lines and comparing paths stay with the app.
///
/// The words stand in the core alone, so the app does not run without them. Every other call
/// carries what Codex or the disk said, and answers `nil` when it fails; the caller then asks
/// Codex nothing.
public enum CodexTrustCore {
    /// The words around the question, and those Codex is started with.
    public struct Words: Decodable, Sendable {
        public let arguments: [String]
        public let title: String
        public let hint: String
        public let question: String
        public let confirm: String
        public let trusted: String
    }

    /// A hook of ours as Codex lists it, handed back to the core as it came.
    public struct Hook: Codable, Equatable, Sendable {
        public let key: String
        public let hash: String
        public let event: String
        public let command: String
        public let purpose: String
        public let isTrusted: Bool
        public let isEnabled: Bool
    }

    /// Why Codex could not be asked, or did not do as asked, in words for the person.
    public struct Problem: Error, Codable, Equatable, Sendable {
        public let kind: String
        public let text: String
    }

    /// What is asked of the server.
    public enum Ask: Encodable, Sendable {
        case initialize
        /// A notice, which nothing answers.
        case initialized
        case list(folder: String)
        case trust([Hook])

        private enum Keys: String, CodingKey { case kind, folder, hooks }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch self {
            case .initialize: try container.encode("initialize", forKey: .kind)
            case .initialized: try container.encode("initialized", forKey: .kind)
            case let .list(folder):
                try container.encode("list", forKey: .kind)
                try container.encode(folder, forKey: .folder)
            case let .trust(hooks):
                try container.encode("trust", forKey: .kind)
                try container.encode(hooks, forKey: .hooks)
            }
        }
    }

    public static let words = RustCore.require(Envelope(rule: Rule(rule: "words")), answering: Words.self)

    /// The line to write to the server.
    public static func request(_ what: Ask, id: UInt32) -> String? {
        ask(Rule(rule: "request", id: id, ask: what), String.self)
    }

    /// Whether `line` answers the request `id`, or is about something else; `nil` when the core
    /// did not say. Throws what the server refused with.
    public static func answers(_ line: String, id: UInt32) throws(Problem) -> Bool? {
        guard let said = ask(Rule(rule: "answer", id: id, line: line), Said?.self) else { return nil }
        if let problem = said?.problem { throw problem }
        return said?.answered == true
    }

    /// The files the hooks of an answered line stand in.
    public static func listedFiles(in listing: String) -> [String]? {
        ask(Rule(rule: "listedFiles", listing: listing), [String].self)
    }

    /// The hooks of an answered line that this copy of the app writes and that stand in one of
    /// `files`. `gitScript` is the script of Git protection's hook in this copy.
    public static func ourHooks(
        in listing: String, senderPath: String, gitScript: String, files: [String]
    ) -> Result<[Hook], Problem>? {
        ask(
            Rule(rule: "ourHooks", listing: listing, senderPath: senderPath, gitScript: gitScript, files: files),
            Said.self)?.hooksOrProblem
    }

    /// What Codex's first answer comes to, for the row a person pressed.
    public enum Looked: Equatable, Sendable {
        /// These wait for a person's yes: they are shown before anything is trusted.
        case ask([Hook])
        /// Codex trusts and runs all it listed; nothing is asked.
        case trusted
        case failed(Problem)
    }

    /// `listed` holds every hook of ours in the folder; the row speaks only of those for `purpose`.
    public static func looked(_ listed: [Hook], purpose: String) -> Looked {
        guard let answer = ask(Rule(rule: "looked", hooks: listed, purpose: purpose), LookedAnswer.self) else {
            return .failed(problem(.noAnswer))
        }
        if let problem = answer.problem { return .failed(problem) }
        if let hooks = answer.ask { return .ask(hooks) }
        return answer.trusted == true ? .trusted : .failed(problem(.noAnswer))
    }

    private struct LookedAnswer: Decodable {
        let ask: [Hook]?
        let trusted: Bool?
        let problem: Problem?
    }

    /// Those that may be trusted now, given the ones the person was shown.
    public static func stillShown(now: [Hook], shown: [Hook]) -> Result<[Hook], Problem>? {
        ask(Rule(rule: "stillShown", now: now, shown: shown), Said.self)?.hooksOrProblem
    }

    /// What is wrong with a listing in which nothing waits for a person's yes: `.some(nil)` when
    /// Codex trusts them all and runs them.
    public static func problemLeft(in after: [Hook]) -> Problem?? {
        guard let said = ask(Rule(rule: "checkTrusted", after: after), Said?.self) else { return nil }
        return .some(said?.problem)
    }

    public static func questionText(_ hooks: [Hook], senderPath: String, executor: String, file: String) -> String? {
        ask(
            Rule(rule: "questionText", senderPath: senderPath, hooks: hooks, executor: executor, file: file),
            String.self)
    }

    /// What the app itself met.
    public enum Met: Sendable {
        case noProgram
        case noAnswer
        case noneListed
        case didNotStart(String)
    }

    public static func problem(_ met: Met) -> Problem {
        switch met {
        case .noProgram: named("noProgram")
        case .noAnswer: named("noAnswer")
        case .noneListed: named("noneListed")
        case let .didNotStart(error):
            ask(Rule(rule: "problem", kind: "didNotStart", detail: error), Stated.self)?.problem
                ?? Problem(kind: "didNotStart", text: error)
        }
    }

    /// A problem that is only its name.
    private static func named(_ kind: String) -> Problem {
        RustCore.require(
            Envelope(rule: Rule(rule: "problem", kind: kind, detail: "")), answering: Stated.self
        ).problem
    }

    private struct Stated: Decodable {
        let problem: Problem
    }

    private struct Said: Decodable {
        let answered: Bool?
        let hooks: [Hook]?
        let problem: Problem?

        var hooksOrProblem: Result<[Hook], Problem>? {
            if let problem { return .failure(problem) }
            return hooks.map(Result.success)
        }
    }

    private static func ask<Answer: Decodable>(_ rule: Rule, _ answer: Answer.Type) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: answer)
    }

    private struct Envelope: Encodable {
        let op = "codexTrustRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var id: UInt32?
        var ask: Ask?
        var line: String?
        var listing: String?
        var senderPath: String?
        var gitScript: String?
        var files: [String]?
        var hooks: [Hook]?
        var purpose: String?
        var now: [Hook]?
        var shown: [Hook]?
        var after: [Hook]?
        var executor: String?
        var file: String?
        var kind: String?
        var detail: String?
    }
}
