import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The event log's text rules: the line about an event, an entry once stamped and bounded, and
/// what a file read back at launch holds. The core answers (`event_log`); the app's own rules
/// answer when it refuses — a log line is never worth losing an event over — and while
/// `usesSwiftRules` is set.
enum EventLogRules {
    /// Set while the app's own rules are to answer instead of the core: what the event log's
    /// fixtures record and what the core is compared with.
    @TaskLocal static var usesSwiftRules = false

    static func line(for event: EventEnvelope) -> String {
        usesSwiftRules ? Swift.line(for: event) : EventLogCore.line(for: event) ?? Swift.line(for: event)
    }

    static func entry(time: String, message: String) -> String {
        if usesSwiftRules { return Swift.entry(time: time, message: message) }
        return EventLogCore.entry(time: time, message: message) ?? Swift.entry(time: time, message: message)
    }

    static func bounded(_ entry: String) -> String {
        bounded([entry]).first ?? Swift.bounded(entry)
    }

    static func bounded(_ entries: [String]) -> [String] {
        // An answer of another length would silently drop or invent lines in the window.
        guard !usesSwiftRules, let bounded = EventLogCore.bounded(entries), bounded.count == entries.count else {
            return entries.map(Swift.bounded)
        }
        return bounded
    }

    /// The lines in the bytes read from the file's tail, and whether the file should be
    /// written again; `cut` when reading did not start at the file's first byte.
    static func stored(tail: Data, cut: Bool) -> (entries: [String], needsRewrite: Bool) {
        if usesSwiftRules { return Swift.stored(tail: tail, cut: cut) }
        return EventLogCore.stored(tail: tail, cut: cut) ?? Swift.stored(tail: tail, cut: cut)
    }

    /// The core's answers alone, `nil` where it refused: for a test that proves the core
    /// answered rather than the app's rules standing in for it.
    enum Core {
        static func line(for event: EventEnvelope) -> String? { EventLogCore.line(for: event) }
        static func entry(time: String, message: String) -> String? {
            EventLogCore.entry(time: time, message: message)
        }
        static func bounded(_ entries: [String]) -> [String]? { EventLogCore.bounded(entries) }
        static func stored(tail: Data, cut: Bool) -> (entries: [String], needsRewrite: Bool)? {
            EventLogCore.stored(tail: tail, cut: cut)
        }
    }

    /// The rules as the app had them before they moved to the core.
    enum Swift {
        /// One line per accepted event, naming the session it belongs to.
        ///
        /// Without the identifier the log answers "what happened" but never "to which session",
        /// which is exactly the question when the list shows a row more than expected. Both
        /// identifiers here are the hashed labels that crossed the wire, not raw ones — the
        /// sender replaced them before sending, and this log is on disk.
        static func line(for event: EventEnvelope) -> String {
            var parts = [event.source.rawValue.capitalized, event.sessionID, event.kind.rawValue]
            if let activityKind = event.activityKind {
                parts[2] += " \(activityKind.rawValue)"
            }
            if let activityID = event.activityID {
                parts.append(activityID)
            }
            // Which subagent it came from, when it came from one. A session running several at
            // once produces one dialog and a stream of unrelated calls around it, and this is
            // what says which of them belong together.
            if let agentID = event.agentID {
                parts.append("from \(agentID)")
            }
            return parts.joined(separator: " · ")
        }

        static func entry(time: String, message: String) -> String {
            bounded("\(time)  \(bounded(message))")
        }

        /// Limit bytes before decoding, so one large event cannot grow either the file or hidden UI.
        static func bounded(_ entry: String) -> String {
            var bytes = Array(entry.utf8.prefix(EventDebugLog.maximumEntryByteCount + 1))
            let shortened = bytes.count > EventDebugLog.maximumEntryByteCount
            if shortened {
                bytes = Array(bytes.prefix(EventDebugLog.maximumEntryByteCount - "…".utf8.count))
                while String(bytes: bytes, encoding: .utf8) == nil { bytes.removeLast() }
            }
            let text = String(decoding: bytes, as: UTF8.self)
                .replacingOccurrences(of: "\r", with: " ")
                .replacingOccurrences(of: "\n", with: " ")
            return text + (shortened ? "…" : "")
        }

        static func stored(tail: Data, cut: Bool) -> (entries: [String], needsRewrite: Bool) {
            var data = tail
            if cut {
                // The tail may start midway through a record or UTF-8 character.
                data = data.firstIndex(of: 10).map { Data(data.suffix(from: data.index(after: $0))) } ?? Data()
            }
            let raw = String(decoding: data, as: UTF8.self).split(separator: "\n").map(String.init)
            let entries = raw.map(bounded)
            return (entries, cut || raw.count > EventDebugLog.maximumLinesOnDisk || raw != entries)
        }
    }
}
