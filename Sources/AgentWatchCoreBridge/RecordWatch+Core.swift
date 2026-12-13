import AgentWatchCore
import Foundation

/// When Claude Code's record of a process is read, asked of the Rust core
/// (`native/core/src/record_watch_bridge.rs`): what a session list asks of the timer, and which
/// readings are news. The app keeps the watch and hands it in with every question; the timer,
/// finding the record and reading it stay with the app.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum RecordWatchCore {
    /// One watched row: its process, and the reading last announced for it.
    public struct Watched: Codable, Equatable, Sendable {
        public let id: String
        public let processID: Int32
        public let announced: ClaudeSessionStatus?

        public init(id: String, processID: Int32, announced: ClaudeSessionStatus?) {
            self.id = id
            self.processID = processID
            self.announced = announced
        }
    }

    /// What a session list asks of the timer.
    public enum Change: String, Codable, Sendable {
        /// Nothing is left to read: the timer stops, or stays stopped.
        case stop
        /// The timer runs on.
        case keep
        /// The timer starts, and every watched record is read straight away.
        case startAndReadNow
    }

    public struct Updated: Codable, Equatable, Sendable {
        public let change: Change
        public let watched: [Watched]

        public init(change: Change, watched: [Watched]) {
            self.change = change
            self.watched = watched
        }
    }

    public struct Read: Codable, Equatable, Sendable {
        public let news: Bool
        public let watched: [Watched]

        public init(news: Bool, watched: [Watched]) {
            self.news = news
            self.watched = watched
        }
    }

    /// A new session list, with whether the app's timer runs.
    public static func update(sessions: [SessionSnapshot], watched: [Watched], running: Bool) -> Updated? {
        ask(Rule(rule: "update", sessions: sessions, watched: watched, running: running))
    }

    /// Whether `status`, read from the record of process `processID` for the row `id`, is news.
    public static func reading(
        _ status: ClaudeSessionStatus, of id: String, processID: Int32, watched: [Watched]
    ) -> Read? {
        ask(Rule(rule: "reading", watched: watched, sessionId: id, processID: processID, status: status))
    }

    private static func ask<Answer: Decodable>(_ rule: Rule) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: Answer.self)
    }

    private struct Envelope: Encodable {
        let op = "recordWatchRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var sessions: [SessionSnapshot]?
        var watched: [Watched]
        var running: Bool?
        var sessionId: String?
        var processID: Int32?
        var status: ClaudeSessionStatus?
    }
}
