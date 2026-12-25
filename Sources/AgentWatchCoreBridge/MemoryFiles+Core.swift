import AgentWatchCore
import Foundation

/// The file the app remembers its sessions in between launches, `sessions-remembered.json`, asked
/// of the Rust core (`native/core/src/memory_bridge.rs`): when it is written again, its text, and
/// what a file read back holds. Reading and writing the bytes stay with the app.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum MemoryFilesCore {
    /// What the session memory was last written with, as the core counts it. The app hands it
    /// back with the next list unread; none on a launch's first list.
    public struct Written: Codable, Equatable, Sendable {
        let lastWriteAt: Int64?
        let identities: [String]
    }

    /// Whether the list goes to disk now: the file's text when it does, none when it waits.
    public struct SessionMemoryWrite: Decodable, Sendable {
        public let file: String?
        public let written: Written
    }

    /// What `sessions-remembered.json` held: empty lists when the bytes are not the file.
    public struct SessionMemory: Decodable, Equatable, Sendable {
        public let sessions: [SessionSnapshot]
        public let agentProcesses: [RememberedAgentProcess]
    }

    public static func sessionMemoryWrite(
        sessions: [SessionSnapshot],
        awaiting: [String: SessionHistory.RememberedWait],
        agentProcesses: [RememberedAgentProcess],
        at moment: Date,
        written: Written?
    ) -> SessionMemoryWrite? {
        ask(
            Rule(
                rule: "sessionMemoryWrite", sessions: sessions, awaiting: awaiting, agentProcesses: agentProcesses,
                moment: moment.timeIntervalSinceReferenceDate, written: written))
    }

    public static func readSessionMemory(_ bytes: Data) -> SessionMemory? {
        RustCore.ask(Reading(op: "readSessionMemory"), about: bytes, answering: SessionMemory.self)
    }

    private static func ask<Answer: Decodable>(_ rule: Rule) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: Answer.self)
    }

    private struct Envelope: Encodable {
        let op = "memoryFilesRule"
        let rule: Rule
    }

    private struct Reading: Encodable {
        let op: String
    }

    private struct Rule: Encodable {
        let rule: String
        var sessions: [SessionSnapshot]?
        var awaiting: [String: SessionHistory.RememberedWait]?
        var agentProcesses: [RememberedAgentProcess]?
        var moment: Double?
        var written: Written?
    }
}
