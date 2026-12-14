import AgentWatchCore
import Foundation

/// The event log's text rules, asked of the core (`event_log`). The app keeps the file and
/// decides when to write it; each answer is `nil` when the core refused, and the caller then
/// keeps its own rule, so that an event is still taken and logged.
public enum EventLogCore {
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
