import AgentWatchCore
import Foundation

/// The hover card and the line of limits, asked of the core (`hoverCard`, `usageLines`,
/// `shortUsageChange`).
///
/// What only this app can know is handed in ready: where a click on the row leads and how the
/// system spells ending the agent by hand, and the latest reading of memory and processor. The
/// clocks in the line of limits come back unwritten, for the app to write in the person's own
/// language and time zone.
public enum CardCore {
    /// Where a click on the row leads (`SessionReach`).
    public enum Reach: Equatable, Sendable {
        case anApplication
        case nowhere
        case closedTerminal(Ending?)
        case headlessRun(Ending?)
    }

    /// How a click ends the agent (`AgentEnding`), and the same from a terminal.
    public struct Ending: Equatable, Sendable {
        public enum Way: Equatable, Sendable {
            case discardOutput(devicePath: String)
            case hangUp(processIDs: [Int32])
            case terminate(processID: Int32)
        }

        public let way: Way
        /// The command the card prints, because the card cannot be selected.
        public let byHand: String

        public init(way: Way, byHand: String) {
            self.way = way
            self.byHand = byHand
        }
    }

    /// What the card says of memory and processor (`CardResources`).
    public enum Resources: Equatable, Sendable {
        /// Watching is on and the session can be measured, but no reading has named it yet.
        case notRead
        /// `application` is the whole app a Codex thread runs in, with all its chats; `nil` for any
        /// other session.
        case measured(SessionResources, source: AgentSource, application: ResourceFigure? = nil)
    }

    /// What the app holds of memory and processor: whether watching and the card's switch are
    /// on, whether a reading has been taken since watching began, the session's part of it, and
    /// what Codex's desktop application uses whole, of which only the card of a thread in that
    /// application speaks.
    public struct Reading: Equatable, Sendable {
        public let isWatching: Bool
        public let showsInCard: Bool
        public let hasReport: Bool
        public let held: SessionResources?
        public let application: ResourceFigure?

        public init(
            isWatching: Bool, showsInCard: Bool, hasReport: Bool, held: SessionResources?, application: ResourceFigure?
        ) {
            self.isWatching = isWatching
            self.showsInCard = showsInCard
            self.hasReport = hasReport
            self.held = held
            self.application = application
        }
    }

    /// What the card over `snapshot` says of memory and processor: `.some(nil)` for nothing,
    /// `nil` when the core cannot read the session.
    public static func resources(of snapshot: SessionSnapshot, reading: Reading) -> Resources?? {
        RustCore.ask(
            Decide(
                session: snapshot, isWatching: reading.isWatching, showsInCard: reading.showsInCard,
                hasReport: reading.hasReport, held: reading.held.map(SessionCostForm.init),
                application: reading.application.map(FigureForm.init)),
            answering: ResourcesForm?.self
        ).map { $0?.resources }
    }

    /// The card over `snapshot`'s row at `now`, or `nil` when the core cannot read the session.
    /// `resources` is what `resources(of:reading:)` decided; `nil` says nothing of memory.
    public static func hoverCard(
        of snapshot: SessionSnapshot, template: RowTemplateCore.Spelling, now: Date, reach: Reach?,
        resources: Resources?
    ) -> String? {
        RustCore.ask(
            Card(
                session: snapshot, template: template, now: now.timeIntervalSinceReferenceDate,
                reach: reach.map(ReachForm.init), resources: resources.map(ResourcesForm.init)),
            answering: String.self)
    }

    /// A piece of a line of limits: its own text, or a clock for the app to write.
    public enum Piece: Equatable, Sendable {
        case text(String)
        case clock(Date, ClockStyle)
    }

    /// How a clock is written: a time of day, or, more than a day after the figure was taken,
    /// a weekday.
    public enum ClockStyle: String, Equatable, Sendable {
        case timeOfDay
        case weekday
    }

    /// Each account's line, in the order given: the widget's full form, or with `compactAt` the
    /// menu's short form for that moment. `nil` in the place of limits the core cannot read.
    public static func usageLines(_ limits: [AgentUsageLimits], compactAt: Date? = nil) -> [[Piece]?]? {
        guard !limits.isEmpty else {
            return []
        }
        return RustCore.ask(
            Usage(limits: limits, compactAt: compactAt?.timeIntervalSinceReferenceDate),
            answering: [[PieceForm]?].self
        )?.map { $0?.map(\.piece) }
    }

    /// The menu's line for every account's limits, in the order the core lists them.
    public struct MenuLine: Equatable, Sendable {
        /// The short forms, for the line itself.
        public let title: [Piece]
        /// The full forms, one under another.
        public let tooltip: [Piece]
    }

    /// `nil` when there is no line to show.
    public static func menuUsageLine(_ limits: [AgentUsageLimits], now: Date) -> MenuLine? {
        guard !limits.isEmpty,
            let form =
                RustCore.ask(
                    MenuUsage(limits: limits, now: now.timeIntervalSinceReferenceDate),
                    answering: MenuLineForm?.self) ?? nil
        else { return nil }
        return MenuLine(title: form.title.map(\.piece), tooltip: form.tooltip.map(\.piece))
    }

    /// When the short form of any of these lines next says something else with no new figure:
    /// a window starts again, or its figure grows as old as the window is long. `nil` when none
    /// ever will.
    public static func shortUsageChange(_ limits: [AgentUsageLimits], after now: Date) -> Date? {
        guard !limits.isEmpty else {
            return nil
        }
        return RustCore.ask(
            Change(limits: limits, now: now.timeIntervalSinceReferenceDate), answering: ChangeForm.self
        )?.at.map(Date.init(timeIntervalSinceReferenceDate:))
    }

    private struct Card: Encodable {
        let op = "hoverCard"
        let session: SessionSnapshot
        let template: RowTemplateCore.Spelling
        let now: TimeInterval
        let reach: ReachForm?
        let resources: ResourcesForm?
    }

    private struct Decide: Encodable {
        let op = "cardResources"
        let session: SessionSnapshot
        let isWatching: Bool
        let showsInCard: Bool
        let hasReport: Bool
        let held: SessionCostForm?
        let application: FigureForm?
    }

    private struct FigureForm: Codable {
        let footprint: UInt64
        let cpuLoad: Double?

        init(_ figure: ResourceFigure) {
            footprint = figure.footprint
            cpuLoad = figure.cpuLoad
        }

        var figure: ResourceFigure { ResourceFigure(footprint: footprint, cpuLoad: cpuLoad) }
    }

    private struct ReachForm: Encodable {
        let kind: String
        let ending: EndingForm?

        init(_ reach: Reach) {
            switch reach {
            case .anApplication: (kind, ending) = ("anApplication", nil)
            case .nowhere: (kind, ending) = ("nowhere", nil)
            case let .closedTerminal(way): (kind, ending) = ("closedTerminal", way.map(EndingForm.init))
            case let .headlessRun(way): (kind, ending) = ("headlessRun", way.map(EndingForm.init))
            }
        }
    }

    private struct EndingForm: Encodable {
        let kind: String
        let devicePath: String?
        let processIDs: [Int32]?
        let processID: Int32?
        let byHand: String

        init(_ ending: Ending) {
            byHand = ending.byHand
            switch ending.way {
            case let .discardOutput(path): (kind, devicePath, processIDs, processID) = ("discardOutput", path, nil, nil)
            case let .hangUp(ids): (kind, devicePath, processIDs, processID) = ("hangUp", nil, ids, nil)
            case let .terminate(id): (kind, devicePath, processIDs, processID) = ("terminate", nil, nil, id)
            }
        }
    }

    private struct ResourcesForm: Codable {
        let resources: Resources

        init(_ resources: Resources) {
            self.resources = resources
        }

        private enum Keys: String, CodingKey {
            case kind, session, source, application
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: Keys.self)
            switch resources {
            case .notRead:
                try container.encode("notRead", forKey: .kind)
            case let .measured(session, source, application):
                try container.encode("measured", forKey: .kind)
                try container.encode(SessionCostForm(session), forKey: .session)
                try container.encode(source, forKey: .source)
                try container.encodeIfPresent(application.map(FigureForm.init), forKey: .application)
            }
        }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            let kind = try container.decode(String.self, forKey: .kind)
            switch kind {
            case "notRead":
                resources = .notRead
            case "measured":
                resources = .measured(
                    try container.decode(SessionForm.self, forKey: .session).resources,
                    source: try container.decode(AgentSource.self, forKey: .source),
                    application: try container.decodeIfPresent(FigureForm.self, forKey: .application)?.figure)
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .kind, in: container, debugDescription: "A card this version does not know: \(kind)")
            }
        }
    }

    /// `SessionResources` as the core's report writes it, its parts a list.
    private struct SessionCostForm: Encodable {
        let sessionID: String
        let parts: [Share]
        let total: UsageForm
        let cpuLoad: Double?
        let inSharedServer: Bool

        struct Share: Encodable {
            let part: PartForm
            let usage: UsageForm
        }

        struct PartForm: Encodable {
            let kind: String
            let name: String?
        }

        init(_ resources: SessionResources) {
            sessionID = resources.sessionID
            inSharedServer = resources.inSharedServer
            parts = resources.parts.map { part, usage in
                let form =
                    switch part {
                    case .agent: PartForm(kind: "agent", name: nil)
                    case let .helper(name): PartForm(kind: "helper", name: name)
                    case .commands: PartForm(kind: "commands", name: nil)
                    case .finishedCommands: PartForm(kind: "finishedCommands", name: nil)
                    case .orphans: PartForm(kind: "orphans", name: nil)
                    }
                return Share(part: form, usage: UsageForm(usage))
            }
            total = UsageForm(resources.total)
            cpuLoad = resources.cpuLoad
        }
    }

    private struct Usage: Encodable {
        let op = "usageLines"
        let limits: [AgentUsageLimits]
        let compactAt: TimeInterval?
    }

    private struct MenuUsage: Encodable {
        let op = "menuUsageLine"
        let limits: [AgentUsageLimits]
        let now: TimeInterval
    }

    private struct MenuLineForm: Decodable {
        let title: [PieceForm]
        let tooltip: [PieceForm]
    }

    private struct Change: Encodable {
        let op = "shortUsageChange"
        let limits: [AgentUsageLimits]
        let now: TimeInterval
    }

    private struct ChangeForm: Decodable {
        let at: TimeInterval?
    }

    private struct PieceForm: Decodable {
        let piece: Piece

        private enum Keys: String, CodingKey {
            case text, clock, style
        }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            if let text = try container.decodeIfPresent(String.self, forKey: .text) {
                piece = .text(text)
                return
            }
            let seconds = try container.decode(TimeInterval.self, forKey: .clock)
            let style = try container.decode(String.self, forKey: .style)
            guard let clockStyle = ClockStyle(rawValue: style) else {
                throw DecodingError.dataCorruptedError(
                    forKey: .style, in: container,
                    debugDescription: "A clock style this version does not know: \(style)")
            }
            piece = .clock(Date(timeIntervalSinceReferenceDate: seconds), clockStyle)
        }
    }
}
