import AgentWatchCore
import Foundation

/// The event log's rules, asked of the core (`event_log`): its words, its lines and what its file
/// needs. The app keeps the entries and the file; an answer about either is `nil` when the core
/// refused.
public enum EventLogCore {
    /// Everything the log says, and its limits.
    public struct Words: Decodable, Sendable {
        public let maximumEntryCount: Int
        public let maximumFileByteCount: Int
        public let listenerUnavailable, listening, rejectedMalformed, rejectedUnsupported: String
        public let rowTitle, show, hide, rowFootnote, windowTitle: String
    }

    public static let words = RustCore.require(Envelope(rule: Rule(rule: "words")), answering: Words.self)

    /// What the core remembers about the log's file between two entries.
    public struct FileCount: Codable, Equatable, Sendable {
        public let linesOnDisk: Int
        let entriesBeforeRetry: Int?
    }

    public enum FileStep: String, Decodable, Sendable {
        /// A rewrite failed, and the file waits.
        case nothing
        case append
        case rewrite
    }

    /// A file of `lines` lines was read back.
    public static func opened(lines: Int) -> FileCount? {
        RustCore.ask(Envelope(rule: Rule(rule: "opened", lines: lines)), answering: FileCount.self)
    }

    /// What the file needs for an entry of `bytes`, its line feed included. `size` is the file's
    /// own, `nil` for one that cannot be opened.
    public static func next(_ file: FileCount, size: UInt64?, bytes: Int) -> (step: FileStep, file: FileCount)? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "next", file: file, size: size, bytes: bytes)), answering: Next.self
        ).map { ($0.step, $0.file) }
    }

    /// The entry reached the end of the file.
    public static func appended(_ file: FileCount) -> FileCount? {
        RustCore.ask(Envelope(rule: Rule(rule: "appended", file: file)), answering: FileCount.self)
    }

    /// A rewrite with `entries` lines went through or did not.
    public static func rewritten(_ file: FileCount, succeeded: Bool, entries: Int) -> FileCount? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "rewritten", file: file, succeeded: succeeded, entries: entries)),
            answering: FileCount.self)
    }

    private struct Envelope: Encodable {
        let op = "eventLogRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var lines: Int?
        var file: FileCount?
        var size: UInt64?
        var bytes: Int?
        var succeeded: Bool?
        var entries: Int?
    }

    private struct Next: Decodable {
        let step: FileStep
        let file: FileCount
    }

    /// The line about an accepted event.
    public static func line(for event: EventEnvelope) -> String? {
        RustCore.ask(EventLine(event: event), answering: String.self)
    }

    /// `message` stamped with `time` as the app formatted it, and bounded.
    public static func entry(time: String, message: String) -> String? {
        RustCore.ask(LogEntry(time: time, message: message), answering: String.self)
    }

    /// Each entry bounded, in order: one call for a whole backlog.
    public static func bounded(_ entries: [String]) -> [String]? {
        RustCore.ask(BoundedEntries(entries: entries), answering: [String].self)
    }

    /// What the file holds, from the bytes read at its tail; `cut` when reading did not start
    /// at the file's first byte.
    public static func stored(tail: Data, cut: Bool) -> (entries: [String], needsRewrite: Bool)? {
        RustCore.ask(StoredEntries(cut: cut), about: tail, answering: Stored.self)
            .map { ($0.entries, $0.needsRewrite) }
    }

    private struct EventLine: Encodable {
        let op = "eventLine"
        let event: EventEnvelope
    }

    private struct LogEntry: Encodable {
        let op = "logEntry"
        let time: String
        let message: String
    }

    private struct BoundedEntries: Encodable {
        let op = "boundedEntries"
        let entries: [String]
    }

    private struct StoredEntries: Encodable {
        let op = "storedEntries"
        let cut: Bool
    }

    private struct Stored: Decodable {
        let entries: [String]
        let needsRewrite: Bool
    }
}
