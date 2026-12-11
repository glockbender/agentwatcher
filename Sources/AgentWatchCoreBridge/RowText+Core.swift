import AgentWatchCore
import Foundation

/// What a row and its hover card say in words, kept by the Rust core
/// (`native/core/src/widget_text.rs`): the text of each part, the counters and their numbers,
/// the context, the timer, and what the card says of a session's work and name. Kinds and
/// parts cross as their spellings, the words the settings file uses.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum RowTextCore {
    /// What one session's row says under one template.
    public struct Row: Decodable, Equatable, Sendable {
        /// The text of each part that is a word, by the part's spelling, whether or not the
        /// template draws it — except the name, which only a template with a name part has. A
        /// part with nothing to say is absent.
        public let parts: [String: String]
        /// The session's own name, unmarked, for a screen reader; `nil` when it has none.
        public let unmarkedName: String?
        /// The counters the template asks for, in the order the row draws them.
        public let counters: [Counter]
        /// The context in the template's style, or `nil` when the session reported none.
        public let context: String?

        public init(parts: [String: String], unmarkedName: String?, counters: [Counter], context: String?) {
            self.parts = parts
            self.unmarkedName = unmarkedName
            self.counters = counters
            self.context = context
        }
    }

    /// One kind of work, how many of it run, and the number the counter draws.
    public struct Counter: Decodable, Equatable, Sendable {
        public let kind: String
        public let count: Int
        /// `nil` for a counter that draws its icon alone.
        public let text: String?

        public init(kind: String, count: Int, text: String?) {
            self.kind = kind
            self.count = count
            self.text = text
        }
    }

    /// What the hover card says of one session's work and name.
    public struct Session: Decodable, Equatable, Sendable {
        /// Every kind of work that runs, not only the ones a template counts.
        public let activityCounts: [Counter]
        public let activities: String
        public let backgroundWork: String
        public let thread: String?
        public let noName: String
    }

    /// What each session's row says, in the order given: one question for the whole list.
    /// A session the core could not read is `nil` in its own place; the others keep their words.
    public static func rows(of sessions: [SessionSnapshot], template: RowTemplateCore.Spelling) -> [Row?]? {
        guard !sessions.isEmpty else {
            return []
        }
        return RustCore.ask(Rows(sessions: sessions, template: template), answering: [Row?].self)
    }

    /// What the hover card says of this session's work and name.
    public static func session(_ snapshot: SessionSnapshot) -> Session? {
        RustCore.ask(OneSession(session: snapshot), answering: Session.self)
    }

    /// The number beside each counter, `nil` for one that draws its icon alone. Rows carry their
    /// own; this answers counts no session holds, for the tests that check the words.
    public static func counterTexts(_ counts: [(kind: String, count: Int)]) -> [String?]? {
        RustCore.ask(
            Counts(counts: counts.map { Counts.Counted(kind: $0.kind, count: $0.count) }), answering: [String?].self)
    }

    /// Each timer, from the seconds since its session last spoke: one question a tick for the
    /// whole list.
    public static func elapsed(_ seconds: [TimeInterval]) -> [String]? {
        guard !seconds.isEmpty else {
            return []
        }
        return RustCore.ask(Elapsed(seconds: seconds), answering: [String].self)
    }

    // MARK: - Commands, under the labels the core reads

    private struct Rows: Encodable {
        let op = "rowTexts"
        let sessions: [SessionSnapshot]
        let template: RowTemplateCore.Spelling
    }

    private struct OneSession: Encodable {
        let op = "sessionTexts"
        let session: SessionSnapshot
    }

    private struct Counts: Encodable {
        let op = "counterTexts"
        let counts: [Counted]

        struct Counted: Encodable {
            let kind: String
            let count: Int
        }
    }

    private struct Elapsed: Encodable {
        let op = "elapsedTexts"
        let seconds: [TimeInterval]
    }
}
