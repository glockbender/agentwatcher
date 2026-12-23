import AgentWatchCore
import CAgentWatchCore
import Foundation

/// Where a watched transcript is read from and what one read found, asked of the Rust core
/// (`native/core/src/transcript_watch_bridge.rs`). Opening the file, learning its end and
/// reading the bytes stay with the app.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum TranscriptWatchCore {
    /// What one read found.
    public struct Read: Decodable, Equatable, Sendable {
        /// Where the next read starts.
        public let offset: UInt64
        public let facts: [TranscriptFact]
        /// When the newest line read was written, or `nil` when nothing new was read.
        public let newestRecordAt: Date?
        public let signals: TranscriptSignals
        /// The bytes handed in that were read as complete lines; a Codex quota is read from
        /// these.
        public let parsedFrom: Int
        public let parsedTo: Int

        public init(
            offset: UInt64, facts: [TranscriptFact], newestRecordAt: Date?, signals: TranscriptSignals,
            parsedFrom: Int, parsedTo: Int
        ) {
            self.offset = offset
            self.facts = facts
            self.newestRecordAt = newestRecordAt
            self.signals = signals
            self.parsedFrom = parsedFrom
            self.parsedTo = parsedTo
        }
    }

    /// The answer to one read: what it found, or that the bytes were past the reader's limit.
    public struct Found: Decodable, Sendable {
        let read: Read?
        let incrementTooLarge: Int?

        /// What the read found, or the error the reader throws for the same bytes.
        public func found() throws -> Read {
            if let incrementTooLarge {
                throw TranscriptReadError.incrementTooLarge(actualByteCount: incrementTooLarge)
            }
            guard let read else { throw RustCore.Failure.unknown(AW_OK) }
            return read
        }
    }

    /// Whether the saved offset no longer means anything for a file that ends at `end`.
    public static func resynchronizes(offset: UInt64, end: UInt64) -> Bool? {
        RustCore.ask(Envelope(rule: Rule(rule: "resynchronizes", offset: offset, end: end)), answering: Bool.self)
    }

    /// Where the first live read of a file that ends at `end` starts.
    public static func firstReadStart(end: UInt64) -> UInt64? {
        RustCore.ask(Envelope(rule: Rule(rule: "firstReadStart", end: end)), answering: UInt64.self)
    }

    /// Whether each of these sessions needs recurring reads, in its own place: one with an open
    /// Codex question, and one whose quiet might end without a hook and has not been silent
    /// long enough to offer its `×`. `nil` in a place the core cannot read the session, as one
    /// with a moment before 1677.
    public static func watchable(_ sessions: [SessionSnapshot], now: Date) -> [Bool?]? {
        RustCore.ask(Envelope(rule: Rule(rule: "watchable", sessions: sessions, now: now)), answering: [Bool?].self)
    }

    /// The bytes from `offset` to the end of the file, read at `observedAt`.
    public static func ordinary(_ bytes: Data, offset: UInt64, source: AgentSource, observedAt: Date) -> Found? {
        RustCore.ask(
            Watch(source: source.rawValue, read: Kind(kind: "ordinary", offset: offset, observedAt: observedAt)),
            about: bytes, answering: Found.self)
    }

    /// The bytes from `start` to the end of the file, read for what happened after `boundary`.
    public static func firstRead(_ bytes: Data, start: UInt64, source: AgentSource, boundary: Date) -> Found? {
        RustCore.ask(
            Watch(source: source.rawValue, read: Kind(kind: "first", start: start, boundary: boundary)),
            about: bytes, answering: Found.self)
    }

    /// What a tail read while catching up says about a wait on `dialogs`: `.some(nil)` when the
    /// tail cannot be read, `nil` when the core did not answer.
    public static func tailWaitEvidence(
        _ tail: Data, source: AgentSource, dialogs: [AwaitedDialog]
    ) -> SessionHistory.RememberedWaitEvidence?? {
        RustCore.ask(
            Evidence(source: source.rawValue, dialogs: dialogs), about: tail,
            answering: SessionHistory.RememberedWaitEvidence?.self)
    }

    /// What the tail of an asking Codex subagent's own file says: that its work is over, or
    /// `.some(nil)` while its turn goes on; `nil` when the core did not answer.
    public static func subagentEnd(_ tail: Data, label: String) -> TranscriptFact?? {
        RustCore.ask(SubagentTail(label: label), about: tail, answering: TranscriptFact?.self)
    }

    private struct Envelope: Encodable {
        let op = "transcriptWatchRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var offset: UInt64?
        var end: UInt64?
        var sessions: [SessionSnapshot]?
        var now: Date?
    }

    private struct Watch: Encodable {
        let op = "watchTranscript"
        let source: String
        let read: Kind
    }

    private struct Kind: Encodable {
        let kind: String
        var offset: UInt64?
        var observedAt: Date?
        var start: UInt64?
        var boundary: Date?
    }

    private struct Evidence: Encodable {
        let op = "tailWaitEvidence"
        let source: String
        let dialogs: [AwaitedDialog]
    }

    private struct SubagentTail: Encodable {
        let op = "subagentEnd"
        let label: String
    }
}
