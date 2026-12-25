import AgentWatchCore
import Foundation

/// Git protection's rules, asked of the core (`git_rules`): the page, each change to the file and
/// every word about them. The app holds the file's bytes and sends them with each question.
public enum GitRulesCore {
    public enum Operation: String, Codable, CaseIterable, Identifiable, Sendable {
        case push, forcePush, delete

        public var id: Self { self }
        public var words: OperationWords {
            guard let words = GitRulesCore.operationWords[self] else {
                preconditionFailure("The core has no words for \(rawValue)")
            }
            return words
        }
    }

    /// How a Git operation is checked. Which is stricter is the core's to say.
    public enum Level: String, Codable, Hashable, Sendable { case none, click, name, forbid }
    public enum DefaultRule: String, Codable, Sendable { case unmatched, protected }
    /// What a repository says about a branch before the remote is asked for its default one.
    public enum Evidence: String, Codable, Sendable { case builtIn, projectRule, includedRule, dependsOnRemote }

    /// Whose rules a question is about.
    public enum Scope: Equatable, Sendable {
        case all
        /// One repository, by the key its rules are written under; `nil` before one is chosen.
        case repository(String?)

        fileprivate var key: String? { if case .repository(let key) = self { key } else { nil } }
        fileprivate var isOne: Bool { self != .all }
    }

    public struct OperationWords: Decodable, Sendable {
        let operation: Operation
        public let title: String
        public let addRule: String
        public let previewPrompt: String
    }

    /// Everything the page says that does not depend on the rules.
    public struct Texts: Decodable, Sendable {
        public let switchTitle, switchFootnote: String
        public let disableQuestion, disableMessage, disableButton: String
        public let profilesHeading, rulesHeading, previewButton: String
        public let ruleScope, allRepositories, oneRepository, repository, chooseFolder: String
        public let previewHeading, branch, branchPrompt, protectionOff, protectionOffHint: String
        public let removeProjectRule, projectRuleQuestion, projectRuleMessage: String
        public let couldNotRead, couldNotChange, couldNotSaveRule: String
        public let notARepository, invalidBranch, unreadableRepository, projectRuleNotSaved: String
        public let removeHookQuestion, removeHook: String
        public let removeRule, removeRuleAsk, removeRuleQuestion: String
        public let patternLabel, patternPrompt, patternNote, actionLabel: String
        public let moveEarlier, moveLater, saveDefault, originalDefault, changeRule, edit, cancel: String
    }

    public struct Page: Decodable, Equatable, Sendable {
        public struct Default: Decodable, Equatable, Sendable {
            public let rule: DefaultRule
            public let title: String
            public let rowTitle: String
            public let hint: String
            public let level: Level
            public let levelTitle: String
        }

        public struct Rule: Decodable, Equatable, Sendable {
            /// As the editor's field holds them.
            public let patterns: String
            public let level: Level
            public let levelTitle: String
            public let canMoveEarlier: Bool
            public let canMoveLater: Bool
        }

        public let enabled: Bool
        public let switchHint: String
        public let footnote: String
        public let canAddRule: Bool
        public let defaults: [Default]
        /// In the order they are tried: the first that matches decides.
        public let rules: [Rule]
    }

    public struct Preview: Decodable, Equatable, Sendable {
        public let title: String
        public let reason: String
    }

    public struct Choice: Decodable, Hashable, Sendable {
        public let level: Level
        public let title: String
    }

    /// A rule's editor as it opens.
    public struct Editor: Decodable, Sendable {
        public let title: String
        public let place: String
        public let levels: [Choice]
        public let level: Level
        public let save: String
    }

    public struct DefaultEditor: Decodable, Sendable {
        public let title: String
        public let place: String
        public let levels: [Choice]
        /// The level nobody changed.
        public let original: Level
    }

    public struct DefaultQuestion: Decodable, Sendable {
        public let question: String
        public let message: String
        /// Whether the change checks less than before.
        public let weakens: Bool
    }

    /// What a profile's row says of its Git hook.
    public struct Profile: Decodable, Sendable {
        public let client: String
        public let status: String
        public let button: String?
        public let note: String?
        public let removeMessage: String
    }

    public enum Change: Sendable {
        case enabled(Bool)
        case `default`(DefaultRule, Operation, Level)
        /// `index` is the rule edited, `nil` for a new one.
        case save(Operation, Scope, index: Int?, patterns: String, Level)
        case move(Operation, Scope, index: Int, earlier: Bool)
        case remove(Operation, Scope, index: Int)
    }

    /// Why the core gave no page, preview or file: the sentence the page shows.
    public struct Problem: LocalizedError, Equatable {
        public let text: String
        public var errorDescription: String? { text }

        static let unanswered = Self(text: "Agent Watch could not work with this file.")
    }

    public static let texts = words.texts
    public static let fileName = words.fileName
    public static let maxBytes = words.maxBytes
    /// The configuration key in which a repository names the branches it protects.
    public static let protectedBranchKey = words.protectedBranchKey
    /// What a missing file says: the rules nobody changed.
    public static let original = Data(
        RustCore.require(Asked(rule: Rule(rule: "original")), answering: Document.self).document.utf8)

    public static func page(in document: Data, _ operation: Operation, _ scope: Scope) throws(Problem) -> Page {
        try about(
            document,
            Reading(kind: "page", operation: operation, oneRepository: scope.isOne, repository: scope.key))
    }

    /// The check a branch would get, and why. `repository` is the key of the branch's repository.
    public static func preview(
        in document: Data, _ operation: Operation, branch: String, repository: String?, evidence: Evidence
    ) throws(Problem) -> Preview {
        try about(
            document,
            Reading(
                kind: "preview", operation: operation, repository: repository, branch: branch, evidence: evidence))
    }

    /// The file's bytes after a change.
    public static func changed(_ document: Data, _ change: Change) throws(Problem) -> Data {
        let answer: Document = try about(document, Reading(kind: "change", change: ChangeForm(change)))
        return Data(answer.document.utf8)
    }

    /// `level` is the rule's own, `nil` for a new rule; `repository` is the chosen one's name.
    public static func editor(_ operation: Operation, _ scope: Scope, repository: String?, level: Level?) -> Editor? {
        RustCore.ask(
            Asked(
                rule: Rule(
                    rule: "editor", operation: operation, oneRepository: scope.isOne, repository: repository,
                    level: level)),
            answering: Editor.self)
    }

    /// Whether the editor's field holds a pattern to save.
    public static func hasPatterns(_ text: String) -> Bool {
        RustCore.ask(Asked(rule: Rule(rule: "hasPatterns", text: text)), answering: Bool.self) ?? false
    }

    public static func defaultEditor(_ rule: DefaultRule, _ operation: Operation) -> DefaultEditor {
        RustCore.require(
            Asked(rule: Rule(rule: "defaultEditor", operation: operation, defaultRule: rule)),
            answering: DefaultEditor.self)
    }

    public static func defaultQuestion(
        _ rule: DefaultRule, _ operation: Operation, from current: Level, to level: Level
    ) -> DefaultQuestion {
        RustCore.require(
            Asked(
                rule: Rule(
                    rule: "defaultQuestion", operation: operation, level: level, defaultRule: rule, current: current)),
            answering: DefaultQuestion.self)
    }

    /// Whether a typed name is worth asking Git about.
    public static func canNameABranch(_ typed: String) -> Bool {
        RustCore.ask(Asked(rule: Rule(rule: "canNameABranch", typed: typed)), answering: Bool.self) ?? false
    }

    /// What a repository says about a branch: `own` are the values of its protected-branch key,
    /// `included` those with the files its configuration includes.
    public static func evidence(branch: String, own: [String], included: [String]) -> Evidence? {
        RustCore.ask(
            Asked(rule: Rule(rule: "evidence", branch: branch, own: own, included: included)),
            answering: Evidence.self)
    }

    /// Which of the key's values name the branch, each spelling once.
    public static func protectedSpellings(of branch: String, in values: [String]) -> [String]? {
        RustCore.ask(
            Asked(rule: Rule(rule: "protectedSpellings", branch: branch, values: values)), answering: [String].self)
    }

    /// `hook` is `registered`, `needsRepair`, `absent`, `checking` or `unavailable`.
    public static func profile(_ source: AgentSource, hook: String) -> Profile {
        RustCore.require(Asked(rule: Rule(rule: "profile", agent: source, hook: hook)), answering: Profile.self)
    }

    private static let words = RustCore.require(Asked(rule: Rule(rule: "words")), answering: Words.self)
    private static let operationWords = Dictionary(uniqueKeysWithValues: words.operations.map { ($0.operation, $0) })

    private struct Words: Decodable {
        let fileName: String
        let maxBytes: Int
        let protectedBranchKey: String
        let operations: [OperationWords]
        let texts: Texts
    }

    private struct Document: Decodable {
        let document: String
    }

    private enum Answered<Result: Decodable>: Decodable {
        case problem(String)
        case result(Result)

        private enum CodingKeys: String, CodingKey { case problem }

        init(from decoder: any Decoder) throws {
            if let text = try decoder.container(keyedBy: CodingKeys.self).decodeIfPresent(String.self, forKey: .problem)
            {
                self = .problem(text)
            } else {
                self = .result(try Result(from: decoder))
            }
        }
    }

    private static func about<Result: Decodable>(_ document: Data, _ reading: Reading) throws(Problem) -> Result {
        switch RustCore.ask(AskedAbout(reading: reading), about: document, answering: Answered<Result>.self) {
        case .result(let result)?: return result
        case .problem(let text)?: throw Problem(text: text)
        case nil: throw .unanswered
        }
    }

    private struct Asked: Encodable {
        let op = "gitRulesRule"
        let rule: Rule
    }

    private struct AskedAbout: Encodable {
        let op = "gitRules"
        let reading: Reading
    }

    private struct Rule: Encodable {
        let rule: String
        var operation: Operation?
        var oneRepository: Bool?
        var repository: String?
        var level: Level?
        var defaultRule: DefaultRule?
        var current: Level?
        var text: String?
        var typed: String?
        var branch: String?
        var own: [String]?
        var included: [String]?
        var values: [String]?
        var agent: AgentSource?
        var hook: String?
    }

    private struct Reading: Encodable {
        let kind: String
        var operation: Operation?
        var oneRepository: Bool?
        var repository: String?
        var branch: String?
        var evidence: Evidence?
        var change: ChangeForm?
    }

    private struct ChangeForm: Encodable {
        let kind: String
        var on: Bool?
        var rule: DefaultRule?
        var operation: Operation?
        var repository: String?
        var index: Int?
        var patterns: String?
        var level: Level?
        var earlier: Bool?

        init(_ change: Change) {
            switch change {
            case .enabled(let on):
                kind = "enabled"
                self.on = on
            case .default(let rule, let operation, let level):
                kind = "default"
                self.rule = rule
                self.operation = operation
                self.level = level
            case .save(let operation, let scope, let index, let patterns, let level):
                kind = "save"
                self.operation = operation
                repository = scope.key
                self.index = index
                self.patterns = patterns
                self.level = level
            case .move(let operation, let scope, let index, let earlier):
                kind = "move"
                self.operation = operation
                repository = scope.key
                self.index = index
                self.earlier = earlier
            case .remove(let operation, let scope, let index):
                kind = "remove"
                self.operation = operation
                repository = scope.key
                self.index = index
            }
        }
    }
}
