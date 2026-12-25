import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The event log's text rules, asked of the core (`event_log`): the line about an event, an entry
/// once stamped and bounded, and what a file read back at launch holds. Without an answer the
/// line is dropped.
enum EventLogRules {
    /// One line per accepted event, naming the session it belongs to.
    ///
    /// Without the identifier the log answers "what happened" but never "to which session", which
    /// is exactly the question when the list shows a row more than expected. The identifiers are
    /// the hashed labels that crossed the wire, not raw ones — the sender replaced them before
    /// sending, and this log is on disk.
    static func line(for event: EventEnvelope) -> String? {
        EventLogCore.line(for: event)
    }

    static func entry(time: String, message: String) -> String? {
        EventLogCore.entry(time: time, message: message)
    }

    static func bounded(_ entry: String) -> String? {
        EventLogCore.bounded([entry])?.first
    }

    /// How many entries the window keeps.
    static var maximumEntryCount: Int { EventLogCore.words.maximumEntryCount }

    /// For the window: a list it already has is shown as it is when nothing answers.
    static func bounded(_ entries: [String]) -> [String] {
        EventLogCore.bounded(entries) ?? entries
    }

    /// The lines in the bytes read from the file's tail, and whether the file should be
    /// written again; `cut` when reading did not start at the file's first byte.
    static func stored(tail: Data, cut: Bool) -> (entries: [String], needsRewrite: Bool)? {
        EventLogCore.stored(tail: tail, cut: cut)
    }
}
