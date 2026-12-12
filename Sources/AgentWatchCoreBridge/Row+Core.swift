import AgentWatchCore
import Foundation

/// What a row and its hover card say and decide, kept by the Rust core
/// (`native/core/src/widget_text.rs`, `presence.rs`, `widget_row.rs`): the text of each part,
/// the counters and their numbers, the context, the timer, what the card says of a session's
/// work and name, whether the row's `×` works and from when, and whether it draws its memory
/// and processor part. Kinds and parts cross as their spellings, the words the settings file
/// uses.
///
/// A call that fails answers `nil`; the debug build stops on it.
public enum RowCore {
    /// What one session's row says under one template, and what it decides at one moment.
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
        /// Whether the row's `×` works at the moment asked, and if not, from when it will.
        public let dismissal: RowDismissal
        /// Whether the row draws its memory and processor part: watching is on, the template
        /// draws it, and a reading can hold the session.
        public let showsResources: Bool
        /// A name for everything the row is drawn from — the session as sent, the template, the
        /// `×` and the memory column — for `listUpdate`. `nil` when the core gave none.
        public let fingerprint: String?
        /// Whether the core read the session. A row it could not read carries its fingerprint
        /// and the answers of `init`'s defaults: no words, no memory column, a working `×`.
        public let isRead: Bool

        public init(
            parts: [String: String], unmarkedName: String?, counters: [Counter], context: String?,
            dismissal: RowDismissal, showsResources: Bool, fingerprint: String? = nil, isRead: Bool = true
        ) {
            self.parts = parts
            self.unmarkedName = unmarkedName
            self.counters = counters
            self.context = context
            self.dismissal = dismissal
            self.showsResources = showsResources
            self.fingerprint = fingerprint
            self.isRead = isRead
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            fingerprint = try container.decodeIfPresent(String.self, forKey: .fingerprint)
            if try container.decodeIfPresent(Bool.self, forKey: .unread) == true {
                (parts, unmarkedName, counters, context) = ([:], nil, [], nil)
                (dismissal, showsResources, isRead) = (.now, false, false)
                return
            }
            isRead = true
            parts = try container.decode([String: String].self, forKey: .parts)
            unmarkedName = try container.decodeIfPresent(String.self, forKey: .unmarkedName)
            counters = try container.decode([Counter].self, forKey: .counters)
            context = try container.decodeIfPresent(String.self, forKey: .context)
            dismissal = try container.decode(Dismissal.self, forKey: .dismissal).value
            showsResources = try container.decode(Bool.self, forKey: .showsResources)
        }

        private enum Keys: String, CodingKey {
            case parts, unmarkedName, counters, context, dismissal, showsResources, fingerprint, unread
        }
    }

    /// A dismissal as the core spells it: `now`, or `notYet` and `notOffered` with their moment
    /// in seconds since 2001.
    private struct Dismissal: Decodable {
        let value: RowDismissal

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            let kind = try container.decode(String.self, forKey: .kind)
            if kind == "now" {
                value = .now
                return
            }
            let at = Date(timeIntervalSinceReferenceDate: try container.decode(Double.self, forKey: .at))
            switch kind {
            case "notYet": value = .notYet(at: at)
            case "notOffered": value = .notOffered(until: at)
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "No dismissal is called \(kind)")
            }
        }

        private enum Keys: String, CodingKey { case kind, at }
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

    /// What each session's row says and decides at `now`, in the order given: one question for
    /// the whole list. A session the core could not read answers in its own place with its
    /// fingerprint alone (`isRead` false); the others keep their answers. `nil` in a place is an
    /// answer this bridge could not read.
    public static func rows(
        of sessions: [SessionSnapshot], template: RowTemplateCore.Spelling, now: Date, watchesResources: Bool
    ) -> [Row?]? {
        guard !sessions.isEmpty else {
            return []
        }
        return RustCore.ask(
            Rows(
                sessions: sessions, template: template, now: now.timeIntervalSinceReferenceDate,
                watchesResources: watchesResources),
            answering: [Row?].self)
    }

    /// What has to happen to the rows on screen so that they show a new list.
    public struct ListUpdate: Decodable, Equatable, Sendable {
        /// Sessions that left the list.
        public let removed: [String]
        /// Sessions still here whose row now draws something different.
        public let rebuilt: [String]
        /// Sessions that were not here before.
        public let inserted: [String]
        /// Every session, in the order the rows must end up in.
        public let order: [String]
        /// Whether the list on screen is already right.
        public let changesNothing: Bool
    }

    /// What has to happen to rows listed as `old` so that they show `new`, compared by session
    /// and fingerprint. A row without a fingerprint differs from every row, itself included.
    public static func listUpdate(
        from old: [(id: String, fingerprint: String?)], to new: [(id: String, fingerprint: String?)]
    ) -> ListUpdate? {
        RustCore.ask(
            Listed(
                old: old.map { Listed.Row(id: $0.id, fingerprint: $0.fingerprint) },
                new: new.map { Listed.Row(id: $0.id, fingerprint: $0.fingerprint) }),
            answering: ListUpdate.self)
    }

    /// Whether each session's row can be dismissed at `now`, and from when, in the order given;
    /// `nil` in the place of a session the core could not read.
    public static func dismissals(of sessions: [SessionSnapshot], now: Date) -> [RowDismissal?]? {
        guard !sessions.isEmpty else {
            return []
        }
        return RustCore.ask(
            Dismissals(sessions: sessions, now: now.timeIntervalSinceReferenceDate), answering: [Dismissal?].self
        )?.map { $0?.value }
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
        let op = "rows"
        let sessions: [SessionSnapshot]
        let template: RowTemplateCore.Spelling
        let now: TimeInterval
        let watchesResources: Bool
    }

    private struct Listed: Encodable {
        let op = "rowListUpdate"
        let old: [Row]
        let new: [Row]

        struct Row: Encodable {
            let id: String
            let fingerprint: String?
        }
    }

    private struct Dismissals: Encodable {
        let op = "dismissals"
        let sessions: [SessionSnapshot]
        let now: TimeInterval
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
