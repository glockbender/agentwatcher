import AgentWatchCore
import Foundation

/// Which remembered Codex questions are still open after a restart, asked of the Rust core
/// (`native/core/src/codex_recovery_bridge.rs`) one block at a time: the app reads the bytes each
/// step asks for and hands them in with the step's state.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum CodexRecoveryCore {
    /// The read back between two blocks. The app keeps it and hands it back unread.
    public struct State: Codable, Equatable, Sendable {
        let seekingOffset: Bool
        let offset: UInt64
        let cursor: UInt64
        let limit: Int
        let unresolved: [String]
        let open: [String]
    }

    /// What a read back needs next, or what it found.
    public struct Step: Decodable, Equatable, Sendable {
        public let state: State?
        /// The `count` bytes at `start`, while bytes are needed.
        public let read: Read?
        public let done: Done?
    }

    public struct Read: Decodable, Equatable, Sendable {
        public let start: UInt64
        public let count: Int
    }

    public struct Done: Decodable, Equatable, Sendable {
        /// The remembered questions asked and neither answered nor closed since.
        public let open: [String]
        /// Where the first live read starts.
        public let offset: UInt64
    }

    /// A read back from `end`, the file's length, deciding `questions`.
    public static func start(end: UInt64, questions: Set<String>) -> Step? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "start", end: end, questions: questions.sorted())), answering: Step.self)
    }

    /// The bytes `state`'s step asked for.
    public static func take(_ bytes: Data, state: State) -> Step? {
        RustCore.ask(Take(state: state), about: bytes, answering: Step.self)
    }

    private struct Envelope: Encodable {
        let op = "codexRecoveryRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        let end: UInt64
        let questions: [String]
    }

    private struct Take: Encodable {
        let op = "codexRecoveryStep"
        let state: State
    }
}
