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
        public let parts: [String: Part]
        public let activityKinds: [String: String]
        public let orders: [String: Titled]
        public let blocks: [String: Titled]
        public let beaconScopes: [String: String]
        /// By the corner's side: `left`, `right`.
        public let corners: [String: String]

        public init(
            pages: [Page], sidebar: [String], general: General, rows: Rows, order: Order,
            waitingBeacon: WaitingBeacon, widget: Widget, parts: [String: Part], activityKinds: [String: String],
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

    /// The history after one step: `go` to `to`, or `back` or `forward`.
    public static func history(_ history: History, step: String, to page: String? = nil) -> History? {
        ask(Rule(rule: "history", history: history, step: step, to: page))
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
    }
}
