import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import Foundation

/// Reads backwards after a restart: the newest question or reply for a saved ID decides it.
/// Only unresolved IDs survive between batches. Older conversation content is never retained.
struct CodexQuestionRecovery {
    let open: Set<String>
    let offset: UInt64

    static func read(at url: URL, through end: UInt64, questions: Set<String>) throws -> Self {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        // A file that comes back short is not what it was: the read fails before either side
        // sees the bytes.
        let bytes = { (start: UInt64, count: Int) throws -> Data in
            try file.seek(toOffset: start)
            let data = try file.read(upToCount: count) ?? Data()
            guard data.count == count else { throw CocoaError(.fileReadCorruptFile) }
            return data
        }
        return try read(through: end, questions: questions, bytes: bytes)
    }

    /// The read back of a file whose `count` bytes at `start` `bytes` gives: driven through the
    /// core, block by block, and by the Swift copy when the core is silent.
    static func read(
        through end: UInt64, questions: Set<String>, bytes: (UInt64, Int) throws -> Data
    ) throws -> Self {
        try asked(through: end, questions: questions, bytes: bytes)
            ?? unanswered(through: end, questions: questions, bytes: bytes)
    }

    /// The core's read back, or `nil` when a step of it went unanswered.
    static func asked(
        through end: UInt64, questions: Set<String>, bytes: (UInt64, Int) throws -> Data
    ) throws -> Self? {
        guard var step = CodexRecoveryCore.start(end: end, questions: questions) else { return nil }
        while let read = step.read, let state = step.state {
            let data = try bytes(read.start, read.count)
            // The core refuses bytes not as many as asked for; the file is not what it was.
            guard data.count == read.count else { throw CocoaError(.fileReadCorruptFile) }
            guard let next = CodexRecoveryCore.take(data, state: state) else {
                return nil
            }
            step = next
        }
        guard let done = step.done else { return nil }
        return Self(open: Set(done.open), offset: done.offset)
    }

    /// The read back as Swift had it, for when the core is silent; `CodexRecoveryRulesTests`
    /// holds it equal to the core's.
    static func unanswered(
        through end: UInt64, questions: Set<String>, bytes read: (UInt64, Int) throws -> Data
    ) throws -> Self {
        let blockSize = SessionDescriptionResolver.transcriptTailByteCount
        let maximum = TranscriptReader.maximumIncrementByteCount

        func bytes(before cursor: UInt64, limit: Int) throws -> (start: UInt64, data: Data) {
            let count = Int(min(cursor, UInt64(limit)))
            let start = cursor - UInt64(count)
            // Counted from zero whatever `read` returns: the offsets below are byte positions.
            let data = Data(try read(start, count))
            guard data.count == count else { throw CocoaError(.fileReadCorruptFile) }
            return (start, data)
        }
        // Leave a trailing fragment for the first live poll, even when the file grows during recovery.
        var offset = end
        while offset > 0 {
            let block = try bytes(before: offset, limit: blockSize)
            if let newline = block.data.lastIndex(of: 0x0A) {
                offset = block.start + UInt64(newline + 1)
                break
            }
            offset = block.start
        }

        var cursor = offset
        var limit = blockSize
        var unresolved = questions
        var open: Set<String> = []
        while cursor > 0, !unresolved.isEmpty {
            let block = try bytes(before: cursor, limit: limit)
            let begin: Int
            if block.start == 0, block.data.count <= maximum {
                begin = 0
            } else if let newline = block.data.dropLast().firstIndex(of: 0x0A) {
                begin = newline + 1
            } else {
                // Grow only for a single long record. If it exceeds the live reader's limit,
                // it might contain a reply; an older opening cannot confirm the remaining IDs.
                guard limit < maximum + 1 else { break }
                limit = min(limit * 2, maximum + 1)
                continue
            }
            let increment = try TranscriptReader.read(
                increment: Data(block.data[begin...]), source: .codex, observedAt: .distantPast)
            for fact in increment.facts.reversed() {
                switch fact {
                case let .codexQuestionAsked(id, _):
                    if unresolved.remove(id) != nil { open.insert(id) }
                case let .codexQuestionAnswered(id, _):
                    unresolved.remove(id)
                case .turnInterrupted, .turnFailed, .codexTextSubmitted:
                    unresolved.removeAll()
                default: break
                }
            }
            cursor = block.start + UInt64(begin)
            limit = blockSize
        }
        return Self(open: open, offset: offset)
    }
}
