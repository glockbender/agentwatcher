import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The settings window's words, asked of the core once and kept (`SettingsWindowCore`).
/// `SettingsWordsRulesTests` holds a word for every value this app has, so an empty one is never
/// drawn.
enum SettingsWords {
    static let current = SettingsWindowCore.words()

    static var general: SettingsWindowCore.General { current.general }
    static var rows: SettingsWindowCore.Rows { current.rows }
    static var order: SettingsWindowCore.Order { current.order }
    static var waitingBeacon: SettingsWindowCore.WaitingBeacon { current.waitingBeacon }
    static var widget: SettingsWindowCore.Widget { current.widget }
    static var menuBar: SettingsWindowCore.MenuBar { current.menuBar }
    static var appearance: SettingsWindowCore.Appearance { current.appearance }
    static var theme: SettingsWindowCore.Theme { current.theme }
    static var timing: SettingsWindowCore.Timing { current.timing }

    /// A size on offer as the Appearance page's list names it. The sizes on offer never change,
    /// so their names are asked once.
    static func scaleTitle(_ scale: CGFloat) -> String {
        offeredScaleTitles[scale] ?? ""
    }

    private static let offeredScaleTitles = Dictionary(
        WidgetSettingsStore.offeredScales.map { ($0, SettingsWindowCore.scaleTitle(Double($0)) ?? "") },
        uniquingKeysWith: { first, _ in first })

    static func retentionTitle(_ retention: ClosedSessionRetention) -> String {
        SettingsWindowCore.retentionTitle(seconds: retention.seconds) ?? ""
    }

    static func transcriptIntervalTitle(_ interval: TimeInterval?) -> String {
        SettingsWindowCore.transcriptIntervalTitle(interval) ?? ""
    }

    /// The Menu Bar page's stepper line for `count` sessions.
    static func sessionsBeforeScrolling(_ count: Int) -> String {
        SettingsWindowCore.sessionsBeforeScrolling(count: count) ?? ""
    }

    /// Whether the icon's switch for `attention` is greyed, so that the icon never shows none.
    static func isLastIconState(_ attention: SessionAttention, shown: Set<SessionAttention>) -> Bool {
        SettingsWindowCore.isLastIconState(attention.rawValue, shown: shown.map(\.rawValue).sorted())
    }

    static func title(of page: SettingsPage) -> String {
        current.pages.first { $0.name == page.rawValue }?.title ?? ""
    }

    static func parent(of page: SettingsPage) -> SettingsPage {
        current.pages.first { $0.name == page.rawValue }.flatMap { SettingsPage(rawValue: $0.parent) } ?? page
    }

    static var sidebar: [SettingsPage] { current.sidebar.compactMap(SettingsPage.init(rawValue:)) }

    static func scopeTitle(_ scope: WaitingBeaconScope) -> String {
        current.beaconScopes[scope.rawValue] ?? ""
    }

    static func cornerTitle(onTheRight: Bool) -> String {
        current.corners[onTheRight ? "right" : "left"] ?? ""
    }

    /// The footnote under the made-up list for `order`, which plays one change every `step`.
    static func caption(for order: SessionOrder, step: TimeInterval) -> String {
        SettingsWindowCore.caption(order: order.rawValue, stepSeconds: step) ?? ""
    }
}

extension RowPart {
    private var words: SettingsWindowCore.Part? { SettingsWords.current.parts[rawValue] }

    var settingsName: String { words?.settingsName ?? "" }
    var appearsWhenBriefly: String { words?.appearsWhenBriefly ?? "" }
    /// What hovering the part's switch says: its name, and when it appears.
    var settingsHelp: String { words?.help ?? "" }
    /// What this part can be asked to show, and what each choice is called. Empty where there is
    /// nothing to choose — the counter block has a list of its own, in `ActivityKind.settingsName`.
    var variantTitles: [String] { words?.variantTitles ?? [] }
}

extension ActivityKind {
    /// How the settings window names one kind of work the counter block counts.
    var settingsName: String { SettingsWords.current.activityKinds[rawValue] ?? "" }
}

extension SessionOrder {
    var settingsTitle: String { SettingsWords.current.orders[rawValue]?.title ?? "" }
    /// What the order does, said beside its button rather than in a tooltip: the four are
    /// chosen between by reading them.
    var settingsExplanation: String { SettingsWords.current.orders[rawValue]?.explanation ?? "" }
}

extension SessionBlock {
    var settingsTitle: String { SettingsWords.current.blocks[rawValue]?.title ?? "" }
    var settingsExplanation: String { SettingsWords.current.blocks[rawValue]?.explanation ?? "" }
}

/// How a place that sets a phase up talks about it. Neither is the row's own wording: a row says
/// `approval needed` or `choice needed` by what the session waits for, while the window has one line
/// for the phase itself.
extension SessionPhase {
    private var words: SettingsWindowCore.Titled? { SettingsWords.current.phases[rawValue] }

    var settingsName: String { words?.title ?? "" }
    /// When the phase happens and what it means.
    var explanation: String { words?.explanation ?? "" }
}

extension MonitoringFault {
    /// The fault in three words, for the picture that stands for it.
    var summary: String { SettingsWords.current.faults[rawValue] ?? "" }
}

extension AgentSource {
    /// The agent's name in one word.
    var shortName: String { SettingsWords.current.agents[rawValue]?.short ?? "" }
}
