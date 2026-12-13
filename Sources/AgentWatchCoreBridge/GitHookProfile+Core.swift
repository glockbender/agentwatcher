import AgentWatchCore
import Foundation

/// Git protection's hook in an agent's profile, asked of the core (`git_hook_profile`). Which
/// command is the app's names where the bundle is installed, which only the app knows, so it
/// asks twice over the same bytes: the commands the profile holds, then the edit, with those it
/// took for its own. Reading the file, the lock and the write stay with the app.
public enum GitHookProfileCore {
    public enum Action: String, Encodable, Sendable { case status, install, remove }
    public enum State: String, Decodable, Sendable { case absent, registered, needsRepair }
    public enum Refusal: String, Decodable, Sendable { case invalid, customized }

    public enum Answer: Equatable, Sendable {
        /// Write nothing; the hook stands as `State` says.
        case leave(State)
        /// Write these bytes; afterwards the hook stands as `State` says.
        case write(Data, State)
        case refused(Refusal)
        /// The core does not take this file as Foundation does — bytes it does not parse, or a
        /// whole number it would write with other digits. The app edits it itself.
        case notRead
    }

    /// Every command under `PreToolUse` that an entry of type `command` names. `nil` is no
    /// answer.
    public static func commands(in data: Data?) -> [String]? {
        RustCore.ask(Reading(reading: .commands), about: data ?? Data(), answering: [String].self)
    }

    /// What to do with the profile; `data` is `nil` when there is no file. `nil` is no answer.
    public static func edit(
        _ data: Data?, action: Action, source: AgentSource, command: String, ours: [String]
    ) -> Answer? {
        let question = Reading(
            reading: .edit(exists: data != nil, action: action, source: source, command: command, ours: ours))
        guard let answer = RustCore.ask(question, about: data ?? Data(), answering: EditAnswer.self) else {
            return nil
        }
        if answer.notRead == true { return .notRead }
        if let refusal = answer.refusal { return .refused(refusal) }
        if let state = answer.leave { return .leave(state) }
        if let text = answer.write, let state = answer.state { return .write(Data(text.utf8), state) }
        return nil
    }

    private struct EditAnswer: Decodable {
        let leave: State?
        let write: String?
        let state: State?
        let refusal: Refusal?
        let notRead: Bool?
    }

    private struct Reading: Encodable {
        let op = "gitHookProfile"
        let reading: Question

        private enum CodingKeys: String, CodingKey { case op, reading }
    }

    private enum Question: Encodable {
        case commands
        case edit(exists: Bool, action: Action, source: AgentSource, command: String, ours: [String])

        private enum CodingKeys: String, CodingKey { case rule, exists, action, source, command, ours }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case .commands:
                try container.encode("commands", forKey: .rule)
            case .edit(let exists, let action, let source, let command, let ours):
                try container.encode("edit", forKey: .rule)
                try container.encode(exists, forKey: .exists)
                try container.encode(action, forKey: .action)
                try container.encode(source, forKey: .source)
                try container.encode(command, forKey: .command)
                try container.encode(ours, forKey: .ours)
            }
        }
    }
}
