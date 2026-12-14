import AgentWatchCore
import CAgentWatchCore
import Foundation

/// Reads facts out of the tail of a session transcript, through the Rust core
/// (`native/core/src/transcript_reader.rs`).
///
/// Pure: bytes in, facts out. The file, the offset and the schedule belong to the caller. Only
/// the records that carry a fact or a signal are looked at; every other line is skipped by its
/// shape, which is what makes the privacy note in `docs/transcript-reader.md` true.
public enum TranscriptReader {
    /// Four megabytes: eighty times the largest increment measured in ordinary use. The core's
    /// `MAXIMUM_INCREMENT_BYTE_COUNT`; the callers size their reads by it.
    public static let maximumIncrementByteCount = 4 * 1_048_576

    /// How many bytes of the opening are worth reading: a Codex opening record carries the whole
    /// system prompt. The core's `OPENING_BYTE_COUNT`.
    public static let openingByteCount = 256 * 1_024

    /// The facts and signals in `increment`, the bytes appended to a transcript since the last
    /// read. A record with no timestamp of its own is dated `observedAt`.
    ///
    /// Throws `TranscriptReadError.incrementTooLarge` when more was appended than a session
    /// writes between two reads, and `RustCore.Failure` when the core could not be asked.
    public static func read(increment: Data, source: AgentSource, observedAt: Date) throws -> TranscriptIncrement {
        let question = ReadTranscript(source: source.rawValue, observedAt: observedAt)
        guard let answer = RustCore.ask(question, about: increment, answering: ReadAnswer.self) else {
            throw RustCore.Failure.unknown(AW_OK)
        }
        if let count = answer.incrementTooLarge {
            throw TranscriptReadError.incrementTooLarge(actualByteCount: count)
        }
        guard let read = answer.increment else { throw RustCore.Failure.unknown(AW_OK) }
        return TranscriptIncrement(
            facts: read.facts,
            consumedByteCount: read.consumedByteCount,
            newestRecordAt: read.newestRecordAt,
            signals: read.signals
        )
    }

    /// What the opening of a Codex transcript says about the session: its branch and whose
    /// thread it is. Empty for Claude, whose branch comes with its hooks, and when the core
    /// could not be asked: a head that cannot be read costs these values and nothing else.
    public static func readOpening(_ head: Data, source: AgentSource) -> TranscriptSignals {
        RustCore.ask(ReadOpening(source: source.rawValue), about: head, answering: TranscriptSignals.self)
            ?? TranscriptSignals()
    }
}

private struct ReadTranscript: Encodable {
    let op = "readTranscript"
    let source: String
    let observedAt: Date
}

private struct ReadOpening: Encodable {
    let op = "readOpening"
    let source: String
}

private struct ReadAnswer: Decodable {
    let increment: Increment?
    let incrementTooLarge: Int?
}

private struct Increment: Decodable {
    let facts: [TranscriptFact]
    let consumedByteCount: Int
    let newestRecordAt: Date?
    let signals: TranscriptSignals
}
