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
        /// The template's parts the row draws, in order, the one that gives way included, by
        /// their spelling (`widget_row_parts::drawn_parts`). `nil` when the core gave none.
        public let drawn: [String]?
        /// Where the part that gives way goes among `drawn`, counted in parts.
        public let flexibleIndex: Int?
        /// What stands where the `×` goes; `nil` when the core gave none.
        public let dismissColumn: DismissColumn?
        /// What assistive technology hears the row called; `nil` when the core gave none.
        public let accessibleName: String?
        /// When the timer changes tone; `nil` when the core gave none.
        public let timer: TimerMoments?

        public init(
            parts: [String: String], unmarkedName: String?, counters: [Counter], context: String?,
            dismissal: RowDismissal, showsResources: Bool, fingerprint: String? = nil, isRead: Bool = true,
            drawn: [String]? = nil, flexibleIndex: Int? = nil, dismissColumn: DismissColumn? = nil,
            accessibleName: String? = nil, timer: TimerMoments? = nil
        ) {
            self.drawn = drawn
            self.flexibleIndex = flexibleIndex
            self.dismissColumn = dismissColumn
            self.accessibleName = accessibleName
            self.timer = timer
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
                (drawn, flexibleIndex, dismissColumn, accessibleName, timer) = (nil, nil, nil, nil, nil)
                return
            }
            drawn = try container.decodeIfPresent([String].self, forKey: .drawn)
            flexibleIndex = try container.decodeIfPresent(Int.self, forKey: .flexibleIndex)
            // A column or timer this app cannot read leaves that one decision without an answer,
            // not the whole list.
            dismissColumn = (try? container.decodeIfPresent(Column.self, forKey: .dismissColumn))?.value
            accessibleName = try container.decodeIfPresent(String.self, forKey: .accessibleName)
            timer = (try? container.decodeIfPresent(Timer.self, forKey: .timer))?.value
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
            case drawn, flexibleIndex, dismissColumn, accessibleName, timer
        }
    }

    /// What stands at the row's end, where the `×` goes (`widget_row_parts::DismissColumn`).
    public enum DismissColumn: Equatable, Sendable {
        /// Nothing: the session is at work or waiting, and the template gives the column up.
        case none
        /// An empty box the button's size, so that what rows end with stands in one place.
        case heldOpen
        /// The button, greyed until the row may go.
        case button(enabled: Bool)
    }

    /// The column of a row whose `×` is offered as `dismissal` says, asked by itself.
    public static func dismissColumn(for dismissal: RowDismissal, reservesColumn: Bool) -> DismissColumn {
        let offered =
            switch dismissal {
            case .now: "now"
            case .notYet: "notYet"
            case .notOffered: "notOffered"
            }
        return RustCore.require(
            ColumnQuestion(dismissal: offered, reservesColumn: reservesColumn), answering: Column.self
        ).value
    }

    private struct ColumnQuestion: Encodable {
        let op = "dismissColumn"
        let dismissal: String
        let reservesColumn: Bool
    }

    /// When a row's timer changes tone, so that a tick colours it without asking the core.
    public enum TimerMoments: Equatable, Sendable {
        /// `no signal`, in the lamp's colour, whatever the moment.
        case noSignal
        /// Plain whatever the moment: the phase explains its own quiet.
        case never
        /// Plain before `quiet`, quiet from it, stale from `stale`.
        case at(quiet: Date, stale: Date)
    }

    private struct Column: Decodable {
        let value: DismissColumn

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            value =
                switch try container.decode(String.self, forKey: .kind) {
                case "none": .none
                case "heldOpen": .heldOpen
                case "button": .button(enabled: try container.decode(Bool.self, forKey: .enabled))
                case let kind:
                    throw DecodingError.dataCorruptedError(
                        forKey: .kind, in: container, debugDescription: "No dismiss column \(kind)")
                }
        }

        private enum Keys: String, CodingKey { case kind, enabled }
    }

    private struct Timer: Decodable {
        let value: TimerMoments

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if try container.decodeIfPresent(Bool.self, forKey: .noSignal) == true {
                value = .noSignal
            } else if let quiet = try container.decodeIfPresent(Double.self, forKey: .quietAt),
                let stale = try container.decodeIfPresent(Double.self, forKey: .staleAt)
            {
                value = .at(
                    quiet: Date(timeIntervalSinceReferenceDate: quiet),
                    stale: Date(timeIntervalSinceReferenceDate: stale))
            } else {
                value = .never
            }
        }

        private enum Keys: String, CodingKey { case noSignal, quietAt, staleAt }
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

    /// What each row's resources part reads, memory before processor, under the template's
    /// resource style (`memory`, `processor`, `both`): one question for the whole list.
    public static func resourceTexts(style: String, figures: [ResourceFigure?]) -> [[String]]? {
        guard !figures.isEmpty else {
            return []
        }
        return RustCore.ask(ResourceTexts(style: style, figures: figures), answering: [[String]].self)
    }

    /// The widest memory and load a row keeps room for on a machine of `cores` cores.
    public static func widestFigures(cores: Int) -> (memory: [String], load: String)? {
        RustCore.ask(WidestFigures(cores: cores), answering: Widest.self).map { ($0.memory, $0.load) }
    }

    /// One thing a row draws, as the app measured it. The counters are a piece each.
    public struct Piece: Encodable, Equatable, Sendable {
        /// The template's part it belongs to, by its spelling.
        public let part: String
        /// What a counter counts.
        public let counts: String?
        public let width: Double
        /// How wide its symbol is without the number, for a counter that has both.
        public let bare: Double?
        /// Whether that number is one: the symbol alone then says the same.
        public let isSingle: Bool

        public init(part: String, counts: String? = nil, width: Double, bare: Double? = nil, isSingle: Bool = false) {
            self.part = part
            self.counts = counts
            self.width = width
            self.bare = bare
            self.isSingle = isSingle
        }
    }

    /// A row's pieces in their order, and the room from the first to the last.
    public struct MeasuredRow: Encodable, Equatable, Sendable {
        public let pieces: [Piece]
        /// The part the template lets be cut.
        public let givesWay: String?
        public let width: Double

        public init(pieces: [Piece], givesWay: String?, width: Double) {
            self.pieces = pieces
            self.givesWay = givesWay
            self.width = width
        }
    }

    /// What becomes of one piece (`widget_fit::PieceFit`).
    public enum PieceFit: Decodable, Equatable, Sendable {
        case whole
        /// The symbol without its number.
        case bare
        /// Words cut to this width.
        case cut(Double)
        case leftOut

        public init(from decoder: any Decoder) throws {
            let container = try decoder.singleValueContainer()
            if let width = try? container.decode(Double.self) {
                self = .cut(width)
                return
            }
            switch try container.decode(String.self) {
            case "whole": self = .whole
            case "bare": self = .bare
            case "leftOut": self = .leftOut
            case let fit:
                throw DecodingError.dataCorruptedError(in: container, debugDescription: "No piece is \(fit)")
            }
        }
    }

    /// What each row gives up in the room it has (`widget_fit`, ADR-0065): one question for the
    /// whole list. The words that give way keep `comfortable` before other words go, and `least`
    /// before a counter or a figure does. `nil` in the place of a row the core could not read.
    public static func fits(
        _ rows: [MeasuredRow], spacing: Double, comfortable: Double, least: Double
    ) -> [[PieceFit]?]? {
        guard !rows.isEmpty else {
            return []
        }
        return RustCore.ask(
            Fits(rows: rows, spacing: spacing, comfortable: comfortable, least: least), answering: [[PieceFit]?].self)
    }

    private struct Fits: Encodable {
        let op = "rowFits"
        let rows: [MeasuredRow]
        let spacing: Double
        let comfortable: Double
        let least: Double

        private enum CodingKeys: String, CodingKey { case op, rows, spacing, comfortable, least }
    }

    private struct ResourceTexts: Encodable {
        let op = "rowResourceTexts"
        let style: String
        let figures: [ResourceFigure?]

        private enum CodingKeys: String, CodingKey { case op, style, figures }
    }

    private struct WidestFigures: Encodable {
        let op = "rowWidestFigures"
        let cores: Int
    }

    private struct Widest: Decodable {
        let memory: [String]
        let load: String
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
