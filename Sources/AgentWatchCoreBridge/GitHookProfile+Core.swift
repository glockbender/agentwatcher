import AgentWatchCore
import Foundation

/// Git protection's hook in an agent's profile, asked of the core (`git_hook_profile`,
/// `git_hook_macos`): the command, which commands are the app's own, and the edit of the file.
/// Reading the file, the lock and the write stay with the app, which without an answer writes
/// nothing (ADR-0071).
public enum GitHookProfileCore {
    public enum Action: String, Encodable, Sendable { case status, install, remove }
    public enum State: String, Decodable, Sendable { case absent, registered, needsRepair }

    public enum Answer: Equatable, Sendable {
        /// Write nothing; the hook stands as `State` says.
        case leave(State)
        /// Write these bytes; afterwards the hook stands as `State` says.
        case write(Data, State)
        /// Why the file is not edited, in words that name it.
        case refused(String)
    }

    public struct Words: Decodable, Sendable {
        /// Where the hook's script is inside the app's bundle, with a slash before it.
        public let script: String
        private let files: [String: String]

        /// The file of an agent's profile the hook stands in.
        public func file(of source: AgentSource) -> String { files[source.rawValue] ?? "" }
    }

    public static let words = RustCore.require(WordsQuestion(), answering: Words.self)

    /// What to do with the profile at `file` for the hook at `script`; `data` is `nil` when there
    /// is no file. `nil` is no answer.
    public static func edit(
        _ data: Data?, action: Action, source: AgentSource, script: String, file: String
    ) -> Answer? {
        let question = Question(
            reading: Reading(
                rule: "edit", exists: data != nil, action: action, source: source, script: script, file: file))
        guard let answer = RustCore.ask(question, about: data ?? Data(), answering: EditAnswer.self) else {
            return nil
        }
        if let refusal = answer.refusal { return .refused(refusal) }
        if let state = answer.leave { return .leave(state) }
        if let text = answer.write, let state = answer.state { return .write(Data(text.utf8), state) }
        return nil
    }

    /// Whether a profile that cannot be edited may still hold the hook. Without an answer it may.
    public static func mayHoldTheHook(_ data: Data) -> Bool {
        RustCore.ask(Question(reading: Reading(rule: "mayHoldTheHook")), about: data, answering: Bool.self) ?? true
    }

    private struct EditAnswer: Decodable {
        let leave: State?
        let write: String?
        let state: State?
        let refusal: String?
    }

    private struct WordsQuestion: Encodable {
        let op = "gitHookRule"
        let rule = ["rule": "words"]
    }

    private struct Question: Encodable {
        let op = "gitHookProfile"
        let reading: Reading
    }

    private struct Reading: Encodable {
        let rule: String
        var exists: Bool?
        var action: Action?
        var source: AgentSource?
        var script: String?
        var file: String?
    }
}
