import Foundation

/// How Git is asked about a repository and what it is asked about a branch, by the core
/// (`git_command`, `git_preview`). The app runs each command and hands the answers in.
public enum GitCommandCore {
    /// What every call holds, and what is said when one has no answer.
    public struct Words: Decodable, Sendable {
        /// What stands before the arguments of every call.
        public let firstArguments: [String]
        /// Variables of this prefix are not handed on to Git.
        public let removedPrefix: String
        public let environment: [String: String]
        /// The most output a call reads, in bytes.
        public let outputLimit: Int
        public let cannotRun, cannotRead, timedOut, tooMuchOutput: String
    }

    public static let words = RustCore.require(Asked(rule: Rule(rule: "words")), answering: Words.self)

    /// How Git ended, and what it wrote.
    public struct Answer: Encodable, Sendable {
        let status: Int32
        let output: String

        public init(status: Int32, output: Data) {
            self.status = status
            self.output = String(decoding: output, as: UTF8.self)
        }
    }

    /// One command of a change to the repository's own rule, and the statuses it may end with.
    public struct Change: Decodable, Equatable, Sendable {
        public let arguments: [String]
        public let accepted: [Int32]
    }

    /// What a repository says about a branch, and what makes its own rule for it stand or go.
    public struct Reading: Decodable, Equatable, Sendable {
        public let evidence: GitRulesCore.Evidence
        public let changes: [Change]
    }

    /// Git's arguments for the questions about `branch`, in the order `reading` takes the answers.
    public static func questions(about branch: String) throws(GitRulesCore.Problem) -> [[String]] {
        let form: QuestionsForm = try answered(Rule(rule: "previewQuestions", branch: branch))
        return form.questions
    }

    /// `protected` asks for the changes that make the rule stand or go; `nil` for none.
    public static func reading(
        of branch: String, answers: [Answer], protected: Bool?
    ) throws(GitRulesCore.Problem) -> Reading {
        try answered(Rule(rule: "previewReading", branch: branch, answers: answers, protected: protected))
    }

    /// Without an answer nothing is known of the repository.
    private static func answered<Result: Decodable>(_ rule: Rule) throws(GitRulesCore.Problem) -> Result {
        switch RustCore.ask(Asked(rule: rule), answering: Answered<Result>.self) {
        case .result(let result)?: return result
        case .problem(let text)?: throw GitRulesCore.Problem(text: text)
        case nil: throw GitRulesCore.Problem(text: GitRulesCore.texts.unreadableRepository)
        }
    }

    private enum Answered<Result: Decodable>: Decodable {
        case problem(String)
        case result(Result)

        private enum CodingKeys: String, CodingKey { case problem }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            if let text = try container.decodeIfPresent(String.self, forKey: .problem) {
                self = .problem(text)
            } else {
                self = .result(try Result(from: decoder))
            }
        }
    }

    private struct QuestionsForm: Decodable {
        let questions: [[String]]
    }

    private struct Asked: Encodable {
        let op = "gitCommandRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var branch: String?
        var answers: [Answer]?
        var protected: Bool?
    }
}
