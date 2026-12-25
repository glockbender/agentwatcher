import AgentWatchCoreBridge
import Foundation

/// Reads backwards after a restart: the newest question or reply for a saved ID decides it.
/// Only unresolved IDs survive between batches. Older conversation content is never retained.
struct CodexQuestionRecovery {
    let open: Set<String>
    let offset: UInt64

    static func read(at url: URL, through end: UInt64, questions: Set<String>) throws -> Self? {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        // A file that comes back short is not what it was: the read fails before the core
        // sees the bytes.
        let bytes = { (start: UInt64, count: Int) throws -> Data in
            try file.seek(toOffset: start)
            let data = try file.read(upToCount: count) ?? Data()
            guard data.count == count else { throw CocoaError(.fileReadCorruptFile) }
            return data
        }
        return try read(through: end, questions: questions, bytes: bytes)
    }

    /// The read back of a file whose `count` bytes at `start` `bytes` gives, driven through the
    /// core block by block; `nil` when a step of it went unanswered.
    static func read(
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
}
