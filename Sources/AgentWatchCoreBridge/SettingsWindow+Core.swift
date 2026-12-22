import AgentWatchCore
import Foundation

/// The settings window's words and the Order page's footnote, asked of the core
/// (`settings_pages`, `settings_window`, `theme_editor::corner_title`,
/// `WaitingBeaconScope::title`).
public enum SettingsWindowCore {
    /// Every word of the window that does not depend on a setting's value. Values are keyed by
    /// the names Swift's enums give them (`rawValue`).
    public struct Words: Codable, Equatable, Sendable {
        public let pages: [Page]
        /// The sidebar, top to bottom, by page name.
        public let sidebar: [String]
        public let general: General
        public let rows: Rows
        public let order: Order
        public let waitingBeacon: WaitingBeacon
        public let widget: Widget
        public let menuBar: MenuBar
        public let appearance: Appearance
        public let theme: Theme
        public let timing: Timing
        public let parts: [String: Part]
        public let activityKinds: [String: String]
        public let orders: [String: Titled]
        public let blocks: [String: Titled]
        public let beaconScopes: [String: String]
        /// By the corner's side: `left`, `right`.
        public let corners: [String: String]

        public init(
            pages: [Page], sidebar: [String], general: General, rows: Rows, order: Order,
            waitingBeacon: WaitingBeacon, widget: Widget, menuBar: MenuBar, appearance: Appearance,
            theme: Theme, timing: Timing,
            parts: [String: Part],
            activityKinds: [String: String],
            orders: [String: Titled], blocks: [String: Titled], beaconScopes: [String: String],
            corners: [String: String]
        ) {
            self.pages = pages
            self.sidebar = sidebar
            self.general = general
            self.rows = rows
            self.order = order
            self.waitingBeacon = waitingBeacon
            self.widget = widget
            self.menuBar = menuBar
            self.appearance = appearance
            self.theme = theme
            self.timing = timing
            self.parts = parts
            self.activityKinds = activityKinds
            self.orders = orders
            self.blocks = blocks
            self.beaconScopes = beaconScopes
            self.corners = corners
        }
    }

    public struct Page: Codable, Equatable, Sendable {
        public let name: String
        public let title: String
        /// The sidebar entry the page sits under.
        public let parent: String

        public init(name: String, title: String, parent: String) {
            self.name = name
            self.title = title
            self.parent = parent
        }
    }

    public struct General: Codable, Equatable, Sendable {
        public let showWidget, lockPosition, lockPositionHelp, lockSize, lockSizeHelp: String
        public let resetPosition, resetSize, headlessRuns, showHeadlessRuns, headlessRunsFootnote: String
        public let closedSessions, transcripts, readTranscripts: String

        public init(
            showWidget: String, lockPosition: String, lockPositionHelp: String, lockSize: String,
            lockSizeHelp: String, resetPosition: String, resetSize: String, headlessRuns: String,
            showHeadlessRuns: String, headlessRunsFootnote: String, closedSessions: String, transcripts: String,
            readTranscripts: String
        ) {
            self.showWidget = showWidget
            self.lockPosition = lockPosition
            self.lockPositionHelp = lockPositionHelp
            self.lockSize = lockSize
            self.lockSizeHelp = lockSizeHelp
            self.resetPosition = resetPosition
            self.resetSize = resetSize
            self.headlessRuns = headlessRuns
            self.showHeadlessRuns = showHeadlessRuns
            self.headlessRunsFootnote = headlessRunsFootnote
            self.closedSessions = closedSessions
            self.transcripts = transcripts
            self.readTranscripts = readTranscripts
        }
    }

    public struct Rows: Codable, Equatable, Sendable {
        public let parts, partsHint, gap, shorten, keepDismissColumn, restoreDefaults: String

        public init(
            parts: String, partsHint: String, gap: String, shorten: String, keepDismissColumn: String,
            restoreDefaults: String
        ) {
            self.parts = parts
            self.partsHint = partsHint
            self.gap = gap
            self.shorten = shorten
            self.keepDismissColumn = keepDismissColumn
            self.restoreDefaults = restoreDefaults
        }
    }

    public struct Order: Codable, Equatable, Sendable {
        public let orderBy, blocks, blocksHint, blocksNote, restoreDefaults: String

        public init(orderBy: String, blocks: String, blocksHint: String, blocksNote: String, restoreDefaults: String) {
            self.orderBy = orderBy
            self.blocks = blocks
            self.blocksHint = blocksHint
            self.blocksNote = blocksNote
            self.restoreDefaults = restoreDefaults
        }
    }

    public struct WaitingBeacon: Codable, Equatable, Sendable {
        public let showWaitingBeacon, showIn, footnote, sizeAndPosition, sizeHint, corner: String

        public init(
            showWaitingBeacon: String, showIn: String, footnote: String, sizeAndPosition: String, sizeHint: String,
            corner: String
        ) {
            self.showWaitingBeacon = showWaitingBeacon
            self.showIn = showIn
            self.footnote = footnote
            self.sizeAndPosition = sizeAndPosition
            self.sizeHint = sizeHint
            self.corner = corner
        }
    }

    public struct Widget: Codable, Equatable, Sendable {
        public let sampleFootnote: String

        public init(sampleFootnote: String) {
            self.sampleFootnote = sampleFootnote
        }
    }

    public struct MenuBar: Codable, Equatable, Sendable {
        public let icon, style, iconFootnote, menu, listSessions, menuFootnote, menuDetails: String
        public let accountLimits, agentResources, machineResources: String
        /// What the link to the Resources page says while resources are not watched.
        public let resourcesDetail: String
        /// What the link to the Waiting Beacon page says.
        public let beaconDetail: String

        public init(
            icon: String, style: String, iconFootnote: String, menu: String, listSessions: String,
            menuFootnote: String, menuDetails: String, accountLimits: String, agentResources: String,
            machineResources: String, resourcesDetail: String, beaconDetail: String
        ) {
            self.icon = icon
            self.style = style
            self.iconFootnote = iconFootnote
            self.menu = menu
            self.listSessions = listSessions
            self.menuFootnote = menuFootnote
            self.menuDetails = menuDetails
            self.accountLimits = accountLimits
            self.agentResources = agentResources
            self.machineResources = machineResources
            self.resourcesDetail = resourcesDetail
            self.beaconDetail = beaconDetail
        }
    }

    public struct Appearance: Codable, Equatable, Sendable {
        public let theme, mode, `import`, export, newTheme, widget, size: String

        public init(
            theme: String, mode: String, import: String, export: String, newTheme: String, widget: String,
            size: String
        ) {
            self.theme = theme
            self.mode = mode
            self.import = `import`
            self.export = export
            self.newTheme = newTheme
            self.widget = widget
            self.size = size
        }
    }

    /// The Edit Theme page: the name field, the scope picker, its groups and the link to Timing.
    public struct Theme: Codable, Equatable, Sendable {
        public let name, changesGoInto, timingDetail, timingNote: String
        public let widget, background, material, opacity: String
        public let lamps, lampsHint, lampsNote, restoreLamps, fadeToHelp, cycleHelp: String
        public let lampColumns: [String]
        public let statesHint, followsLamps, ownColour, mostSessions, oneLamp, sourceHelp, statesNote: String
        public let stateColumns, motionColumns: [String]
        public let otherColours: String

        public init(
            name: String, changesGoInto: String, timingDetail: String, timingNote: String, widget: String,
            background: String, material: String, opacity: String, lamps: String, lampsHint: String, lampsNote: String,
            restoreLamps: String, fadeToHelp: String, cycleHelp: String, lampColumns: [String], statesHint: String,
            followsLamps: String, ownColour: String, mostSessions: String, oneLamp: String, sourceHelp: String,
            statesNote: String, stateColumns: [String], motionColumns: [String], otherColours: String
        ) {
            self.name = name
            self.changesGoInto = changesGoInto
            self.timingDetail = timingDetail
            self.timingNote = timingNote
            self.widget = widget
            self.background = background
            self.material = material
            self.opacity = opacity
            self.lamps = lamps
            self.lampsHint = lampsHint
            self.lampsNote = lampsNote
            self.restoreLamps = restoreLamps
            self.fadeToHelp = fadeToHelp
            self.cycleHelp = cycleHelp
            self.lampColumns = lampColumns
            self.statesHint = statesHint
            self.followsLamps = followsLamps
            self.ownColour = ownColour
            self.mostSessions = mostSessions
            self.oneLamp = oneLamp
            self.sourceHelp = sourceHelp
            self.statesNote = statesNote
            self.stateColumns = stateColumns
            self.motionColumns = motionColumns
            self.otherColours = otherColours
        }
    }

    /// The Timing page: its two groups and the button that restores them.
    public struct Timing: Codable, Equatable, Sendable {
        public let widget, restore, widgetHint, iconHeading, iconHint: String

        public init(widget: String, restore: String, widgetHint: String, iconHeading: String, iconHint: String) {
            self.widget = widget
            self.restore = restore
            self.widgetHint = widgetHint
            self.iconHeading = iconHeading
            self.iconHint = iconHint
        }
    }

    /// One of the Appearance page's sample rows.
    public struct SamplePhase: Decodable, Equatable, Sendable {
        public let session: SessionSnapshot
        /// Whether the row offers the `×`: only a finished one does.
        public let offersDismiss: Bool
    }

    /// How the window talks about one part of a row.
    public struct Part: Codable, Equatable, Sendable {
        public let settingsName: String
        /// When a row has anything to draw here.
        public let appearsWhen: String
        /// The same in a few words, for the column beside the switch.
        public let appearsWhenBriefly: String
        /// What hovering the part's switch says.
        public let help: String
        public let variantTitles: [String]

        public init(
            settingsName: String, appearsWhen: String, appearsWhenBriefly: String, help: String,
            variantTitles: [String]
        ) {
            self.settingsName = settingsName
            self.appearsWhen = appearsWhen
            self.appearsWhenBriefly = appearsWhenBriefly
            self.help = help
            self.variantTitles = variantTitles
        }
    }

    public struct Titled: Codable, Equatable, Sendable {
        public let title: String
        public let explanation: String

        public init(title: String, explanation: String) {
            self.title = title
            self.explanation = explanation
        }
    }

    public static func words() -> Words? {
        RustCore.ask(Envelope(rule: Rule(rule: "words")), answering: Words.self)
    }

    /// The footnote under the made-up list for `order` (its `rawValue`), which plays one change
    /// every `stepSeconds`.
    public static func caption(order: String, stepSeconds: Double) -> String? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "caption", order: order, stepSeconds: stepSeconds)), answering: String.self)
    }

    /// The Appearance page's sample rows, top to bottom.
    public static func samplePhases() -> [SamplePhase]? {
        ask(Rule(rule: "samplePhases"))
    }

    /// A size on offer as the Appearance page's list names it.
    public static func scaleTitle(_ scale: Double) -> String? {
        ask(Rule(rule: "scaleTitle", scale: scale))
    }

    /// The Menu Bar page's stepper line for `count` sessions.
    public static func sessionsBeforeScrolling(count: Int) -> String? {
        RustCore.ask(Envelope(rule: Rule(rule: "sessionsBeforeScrolling", count: count)), answering: String.self)
    }

    /// Whether the icon's switch for `attention` is greyed: the one state the icon still shows.
    /// States by their `rawValue`.
    public static func isLastIconState(_ attention: String, shown: [String]) -> Bool? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "lastIconState", shown: shown, attention: attention)), answering: Bool.self)
    }

    // MARK: - The Rows page and the window's history

    /// What the Rows page decides for one template.
    public struct RowsPage: Codable, Equatable, Sendable {
        public let parts: [String: PartSwitch]
        public let counterKindsTitle: String
        /// The parts the row may shorten when the widget is narrow, in the row's order.
        public let shortenable: [String]
        /// What the Widget page's link to Rows says after its title.
        public let rowsDetail: String

        public init(parts: [String: PartSwitch], counterKindsTitle: String, shortenable: [String], rowsDetail: String) {
            self.parts = parts
            self.counterKindsTitle = counterKindsTitle
            self.shortenable = shortenable
            self.rowsDetail = rowsDetail
        }
    }

    public struct PartSwitch: Codable, Equatable, Sendable {
        /// The last part a row draws, which cannot be switched off.
        public let isLast: Bool
        /// What is said beside the part's switch while resources are watched.
        public let note: String
        /// The same while they are not.
        public let noteUnwatched: String
        /// Which of the part's variants the template has chosen.
        public let variantIndex: Int

        public init(isLast: Bool, note: String, noteUnwatched: String, variantIndex: Int) {
            self.isLast = isLast
            self.note = note
            self.noteUnwatched = noteUnwatched
            self.variantIndex = variantIndex
        }
    }

    /// The window's history by page name; back and forward each nearest last.
    public struct History: Codable, Equatable, Sendable {
        public var page: String
        public var back: [String]
        public var forward: [String]

        public init(page: String, back: [String], forward: [String]) {
            self.page = page
            self.back = back
            self.forward = forward
        }
    }

    public static func rowsPage(_ template: RowTemplateCore.Spelling) -> RowsPage? {
        ask(Rule(rule: "rowsPage", template: template))
    }

    /// The page's list kept, or read again from the row when the two disagree; an empty list is
    /// every part, the row's own first.
    public static func syncedList(_ template: RowTemplateCore.Spelling, listed: [String]) -> [String]? {
        ask(Rule(rule: "syncedList", template: template, listed: listed))
    }

    /// The row's parts in the list's order, with `switching` turned on or off when it is named.
    public static func rowParts(
        _ template: RowTemplateCore.Spelling, listed: [String], switching: (part: String, on: Bool)? = nil
    ) -> [String]? {
        ask(
            Rule(
                rule: "rowParts", template: template, listed: listed,
                switching: switching.map { Switch(part: $0.part, on: $0.on) }))
    }

    public static func counting(_ template: RowTemplateCore.Spelling, kind: String, counted: Bool)
        -> RowTemplateCore.Spelling?
    {
        ask(Rule(rule: "counting", template: template, kind: kind, counted: counted))
    }

    public static func choosingVariant(_ template: RowTemplateCore.Spelling, part: String, index: Int)
        -> RowTemplateCore.Spelling?
    {
        ask(Rule(rule: "choosingVariant", template: template, part: part, index: index))
    }

    /// A list of `count` items with the one at `from` dragged to `to`: each item's place before
    /// the drag, in the new order.
    public static func moving(count: Int, from: Int, to: Int) -> [Int]? {
        ask(Rule(rule: "moving", count: count, from: from, at: to))
    }

    /// The history after one step: `go` to `to`, or `back` or `forward`.
    public static func history(_ history: History, step: String, to page: String? = nil) -> History? {
        ask(Rule(rule: "history", history: history, step: step, to: page))
    }

    // MARK: - The Order page's made-up list and the sample rows

    /// The made-up list as the app keeps it: its sessions, its clock in seconds since 2001, and
    /// how many steps it has played. `exact` is the core's own count of the clock and of each
    /// session's moment, in nanoseconds since 1970, handed back unread: a double read back and
    /// written again on every step would round the clock a little earlier each time.
    public struct Demo: Codable, Equatable, Sendable {
        public let sessions: [SessionSnapshot]
        public let now: Double
        public let step: Int
        public let exact: Exact

        public struct Exact: Codable, Equatable, Sendable {
            public let now: Int64
            public let heard: [Int64]

            public init(now: Int64, heard: [Int64]) {
                self.now = now
                self.heard = heard
            }
        }

        public init(sessions: [SessionSnapshot], now: Double, step: Int, exact: Exact) {
            self.sessions = sessions
            self.now = now
            self.step = step
            self.exact = exact
        }
    }

    /// What Restore Defaults on the Order page sets, by name.
    public struct OrderDefaults: Codable, Equatable, Sendable {
        public let order: String
        public let blocks: [String]
    }

    public static func orderDemoStart(now: Date) -> Demo? {
        ask(Rule(rule: "orderDemoStart", now: now.timeIntervalSinceReferenceDate))
    }

    /// The list one step on, the step `step` long.
    public static func orderDemoAdvance(_ demo: Demo, step: TimeInterval) -> Demo? {
        ask(Rule(rule: "orderDemoAdvance", stepSeconds: step, demo: demo))
    }

    /// Whether the window plays the made-up list for `order` (its `rawValue`).
    public static func orderDemoPlays(order: String) -> Bool? {
        ask(Rule(rule: "orderDemoPlays", order: order))
    }

    public static func orderDefaults() -> OrderDefaults? {
        ask(Rule(rule: "orderDefaults"))
    }

    /// The session the sample rows show, in `phase` (its `rawValue`), under `id`.
    public static func sampleSession(id: String, phase: String) -> SessionSnapshot? {
        ask(Rule(rule: "sampleSession", id: id, phase: phase))
    }

    private static func ask<Answer: Decodable>(_ rule: Rule) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: Answer.self)
    }

    private struct Envelope: Encodable {
        let op = "settingsWindowRule"
        let rule: Rule
    }

    private struct Switch: Encodable {
        let part: String
        let on: Bool
    }

    private struct Rule: Encodable {
        let rule: String
        var order: String?
        var stepSeconds: Double?
        var template: RowTemplateCore.Spelling?
        var listed: [String]?
        var switching: Switch?
        var kind: String?
        var counted: Bool?
        var part: String?
        var index: Int?
        var history: History?
        var step: String?
        var to: String?
        var now: Double?
        var count: Int?
        var from: Int?
        var at: Int?
        var demo: Demo?
        var id: String?
        var phase: String?
        var shown: [String]?
        var attention: String?
        var scale: Double?
    }
}
