import AgentWatchCore
import Foundation

/// The settings window's words and the Order page's footnote, asked of the core
/// (`settings_pages`, `settings_window`, `theme_editor::corner_title`,
/// `WaitingBeaconScope::title`). A question made only of names both sides hold always has an answer;
/// one that carries a number, a list or a template answers `nil` when the core refuses it.
public enum SettingsWindowCore {
    /// Every word of the window that does not depend on a setting's value. Values are keyed by
    /// the names Swift's enums give them (`rawValue`).
    public struct Words: Decodable, Equatable, Sendable {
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
        /// Each phase as a place that sets it up names it, and when it happens.
        public let phases: [String: Titled]
        /// Each monitoring fault in three words.
        public let faults: [String: String]
        /// One of each kind of work, for the symbol that stands for it.
        public let activities: [String: String]
        public let agents: [String: AgentNames]
        public let iconStyles: [IconStyle]
        public let choices: Choices
        public let yourThemes: YourThemes
        public let shortcut: ShortcutWords
    }

    /// The Your Themes page's words.
    public struct YourThemes: Decodable, Equatable, Sendable {
        public let title: String
        public let noneYet: String
        public let inUse: String
        public let edit: String
        public let duplicate: String
        public let export: String
        public let delete: String
        public let `import`: String
        public let newTheme: String
        public let showFolder: String
    }

    /// The shortcut group's words, but those that name this system's keys.
    public struct ShortcutWords: Decodable, Equatable, Sendable {
        public let title: String
        public let row: String
        public let clear: String
        public let empty: String
        public let recording: String
    }

    /// An agent's full name, and its name in one word.
    public struct AgentNames: Decodable, Equatable, Sendable {
        public let name: String
        public let short: String
    }

    /// A style of the menu bar's icon, in the order they are offered.
    public struct IconStyle: Decodable, Equatable, Sendable {
        public let name: String
        public let title: String
    }

    /// The values the settings offer, in the order their lists show them.
    public struct Choices: Decodable, Equatable, Sendable {
        /// Seconds a closed session stays, `0` until a person dismisses it.
        public let retentions: [Double]
        /// Seconds between reads of a transcript, `nil` for never.
        public let transcriptIntervals: [Double?]
        public let scales: [Double]
        let menuSessionsFrom: Int
        let menuSessionsThrough: Int

        /// How many sessions the menu may list before it scrolls.
        public var menuSessions: ClosedRange<Int> { menuSessionsFrom...menuSessionsThrough }
    }

    public struct Page: Decodable, Equatable, Sendable {
        public let name: String
        public let title: String
        /// The sidebar entry the page sits under.
        public let parent: String
    }

    public struct General: Decodable, Equatable, Sendable {
        public let startAtLogin: String
        public let widget, showWidget, lockPosition, lockPositionHelp, lockSize, lockSizeHelp: String
        public let resetPosition, resetSize, headlessRuns, showHeadlessRuns, headlessRunsFootnote: String
        public let closedSessions, transcripts, readTranscripts: String
        public let updates, version, developmentBuild, checkNow, checkAutomatically, notSaved: String
    }

    public struct Rows: Decodable, Equatable, Sendable {
        public let parts, partsHint, gap, shorten, keepDismissColumn, restoreDefaults: String
    }

    public struct Order: Decodable, Equatable, Sendable {
        public let orderBy, blocks, blocksHint, blocksNote, restoreDefaults: String
    }

    public struct WaitingBeacon: Decodable, Equatable, Sendable {
        public let showWaitingBeacon, showIn, footnote, sizeAndPosition, sizeHint, corner: String
    }

    public struct Widget: Decodable, Equatable, Sendable {
        public let sampleFootnote: String
    }

    public struct MenuBar: Decodable, Equatable, Sendable {
        public let icon, style, iconFootnote, menu, listSessions, menuFootnote, menuDetails: String
        public let accountLimits, agentResources, machineResources: String
        /// What the link to the Resources page says while resources are not watched.
        public let resourcesDetail: String
        /// What the link to the Waiting Beacon page says.
        public let beaconDetail: String
    }

    public struct Appearance: Decodable, Equatable, Sendable {
        public let theme, mode, `import`, export, newTheme, widget, size: String
    }

    /// The Edit Theme page: the name field, the scope picker, its groups and the link to Timing.
    public struct Theme: Decodable, Equatable, Sendable {
        public let name, changesGoInto, timingDetail, timingNote: String
        public let widget, background, material, opacity: String
        public let lamps, lampsHint, lampsNote, restoreLamps, fadeToHelp, cycleHelp: String
        public let lampColumns: [String]
        public let statesHint, followsLamps, ownColour, mostSessions, oneLamp, sourceHelp, statesNote: String
        public let stateColumns, motionColumns: [String]
        public let otherColours: String
    }

    /// The Timing page: its two groups and the button that restores them.
    public struct Timing: Decodable, Equatable, Sendable {
        public let widget, restore, widgetHint, iconHeading, iconHint: String
    }

    /// One row of a page's sample.
    public struct SampleRow: Decodable, Equatable, Sendable {
        public let session: SessionSnapshot
        /// Whether the row offers the `×`: only a finished one does.
        public let offersDismiss: Bool
    }

    /// How the window talks about one part of a row.
    public struct Part: Decodable, Equatable, Sendable {
        public let settingsName: String
        /// When a row has anything to draw here.
        public let appearsWhen: String
        /// The same in a few words, for the column beside the switch.
        public let appearsWhenBriefly: String
        /// What hovering the part's switch says.
        public let help: String
        public let variantTitles: [String]
    }

    public struct Titled: Decodable, Equatable, Sendable {
        public let title: String
        public let explanation: String
    }

    public static func words() -> Words {
        RustCore.require(Envelope(rule: Rule(rule: "words")), answering: Words.self)
    }

    /// The footnote under the made-up list for `order` (its `rawValue`), which plays one change
    /// every `stepSeconds`.
    public static func caption(order: String, stepSeconds: Double) -> String? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "caption", order: order, stepSeconds: stepSeconds)), answering: String.self)
    }

    /// The Appearance page's sample rows, top to bottom.
    public static func samplePhases() -> [SampleRow] {
        require(Rule(rule: "samplePhases"))
    }

    /// The Widget and Rows pages' sample rows: a session at work, and it finished.
    public static func samplePair() -> [SampleRow] {
        require(Rule(rule: "samplePair"))
    }

    /// A size on offer as the Appearance page's list names it.
    public static func scaleTitle(_ scale: Double) -> String? {
        ask(Rule(rule: "scaleTitle", scale: scale))
    }

    /// What happens to a closed session, as the General page's list names it; `0` keeps it.
    public static func retentionTitle(seconds: Double) -> String? {
        ask(Rule(rule: "retentionTitle", seconds: seconds))
    }

    /// How often transcripts may be read, as the General page's list names it; `nil` is never.
    public static func transcriptIntervalTitle(_ interval: Double?) -> String? {
        ask(Rule(rule: "transcriptIntervalTitle", interval: interval))
    }

    /// The General page's line about whether reading is happening at all.
    public static func transcriptSummary(interval: Double?, isReading: Bool, faulted: Int) -> String? {
        ask(Rule(rule: "transcriptSummary", interval: interval, isReading: isReading, faulted: max(0, faulted)))
    }

    /// The Menu Bar page's stepper line for `count` sessions.
    public static func sessionsBeforeScrolling(count: Int) -> String? {
        RustCore.ask(Envelope(rule: Rule(rule: "sessionsBeforeScrolling", count: count)), answering: String.self)
    }

    /// Whether the icon's switch for `attention` is greyed: the one state the icon still shows.
    /// States by their `rawValue`.
    public static func isLastIconState(_ attention: String, shown: [String]) -> Bool {
        require(Rule(rule: "lastIconState", shown: shown, attention: attention))
    }

    // MARK: - The Rows page and the window's history

    /// What the Rows page decides for one template.
    public struct RowsPage: Decodable, Equatable, Sendable {
        public let parts: [String: PartSwitch]
        public let counterKindsTitle: String
        /// The parts the row may shorten when the widget is narrow, in the row's order.
        public let shortenable: [String]
        /// What the Widget page's link to Rows says after its title.
        public let rowsDetail: String
    }

    public struct PartSwitch: Decodable, Equatable, Sendable {
        /// The last part a row draws, which cannot be switched off.
        public let isLast: Bool
        /// What is said beside the part's switch while resources are watched.
        public let note: String
        /// The same while they are not.
        public let noteUnwatched: String
        /// Which of the part's variants the template has chosen.
        public let variantIndex: Int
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
        }
    }

    /// What Restore Defaults on the Order page sets, by name.
    public struct OrderDefaults: Decodable, Equatable, Sendable {
        public let order: String
        public let blocks: [String]
    }

    /// The list before its first step. `now` is the app's own fixed moment, not the clock.
    public static func orderDemoStart(now: Date) -> Demo {
        require(Rule(rule: "orderDemoStart", now: now.timeIntervalSinceReferenceDate))
    }

    /// The list one step on, the step `step` long.
    public static func orderDemoAdvance(_ demo: Demo, step: TimeInterval) -> Demo? {
        ask(Rule(rule: "orderDemoAdvance", stepSeconds: step, demo: demo))
    }

    /// Whether the window plays the made-up list for `order` (its `rawValue`).
    public static func orderDemoPlays(order: String) -> Bool {
        require(Rule(rule: "orderDemoPlays", order: order))
    }

    public static func orderDefaults() -> OrderDefaults {
        require(Rule(rule: "orderDefaults"))
    }

    /// The session the sample rows show, in `phase` (its `rawValue`), under `id`, which the app
    /// makes up.
    public static func sampleSession(id: String, phase: String) -> SessionSnapshot {
        require(Rule(rule: "sampleSession", id: id, phase: phase))
    }

    private static func ask<Answer: Decodable>(_ rule: Rule) -> Answer? {
        RustCore.ask(Envelope(rule: rule), answering: Answer.self)
    }

    private static func require<Answer: Decodable>(_ rule: Rule) -> Answer {
        RustCore.require(Envelope(rule: rule), answering: Answer.self)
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
        var seconds: Double?
        var interval: Double?
        var isReading: Bool?
        var faulted: Int?
    }
}
