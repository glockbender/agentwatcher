import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The settings window's words, asked of the core once and kept (`SettingsWindowCore`). If the
/// core does not answer, a release build keeps the words this app wrote before (`unanswered`,
/// from the `unanswered…` copies beside each type), and a debug build stops, as on any refusal
/// of the bridge; `SettingsWordsRulesTests` holds the two equal.
enum SettingsWords {
    static let current = SettingsWindowCore.words() ?? unanswered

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
        offeredScaleTitles[scale] ?? SettingsWindowCore.scaleTitle(Double(scale)) ?? unansweredScaleTitle(scale)
    }

    private static let offeredScaleTitles = Dictionary(
        WidgetSettingsStore.offeredScales.map {
            ($0, SettingsWindowCore.scaleTitle(Double($0)) ?? unansweredScaleTitle($0))
        },
        uniquingKeysWith: { first, _ in first })

    /// The Menu Bar page's stepper line for `count` sessions.
    static func sessionsBeforeScrolling(_ count: Int) -> String {
        SettingsWindowCore.sessionsBeforeScrolling(count: count) ?? unansweredSessionsBeforeScrolling(count)
    }

    /// Whether the icon's switch for `attention` is greyed, so that the icon never shows none.
    static func isLastIconState(_ attention: SessionAttention, shown: Set<SessionAttention>) -> Bool {
        SettingsWindowCore.isLastIconState(attention.rawValue, shown: shown.map(\.rawValue).sorted())
            ?? unansweredIsLastIconState(attention, shown: shown)
    }

    static func title(of page: SettingsPage, in words: SettingsWindowCore.Words = current) -> String {
        words.pages.first { $0.name == page.rawValue }?.title ?? page.unansweredTitle
    }

    static func parent(of page: SettingsPage, in words: SettingsWindowCore.Words = current) -> SettingsPage {
        words.pages.first { $0.name == page.rawValue }.flatMap { SettingsPage(rawValue: $0.parent) }
            ?? page.unansweredParent
    }

    static var sidebar: [SettingsPage] { sidebar(in: current) }

    /// A sidebar naming a page this app does not have, or one page twice, is not one to draw.
    static func sidebar(in words: SettingsWindowCore.Words) -> [SettingsPage] {
        let pages = words.sidebar.compactMap(SettingsPage.init(rawValue:))
        guard pages.count == words.sidebar.count, !pages.isEmpty, Set(pages).count == pages.count else {
            return SettingsPage.unansweredSidebar
        }
        return pages
    }

    static func part(_ part: RowPart, in words: SettingsWindowCore.Words = current) -> SettingsWindowCore.Part {
        words.parts[part.rawValue] ?? unansweredPart(part)
    }

    static func scopeTitle(_ scope: WaitingBeaconScope, in words: SettingsWindowCore.Words = current) -> String {
        words.beaconScopes[scope.rawValue] ?? unansweredScopeTitle(scope)
    }

    static func cornerTitle(onTheRight: Bool, in words: SettingsWindowCore.Words = current) -> String {
        words.corners[onTheRight ? "right" : "left"]
            ?? unansweredCornerTitle(onTheRight: onTheRight)
    }

    /// The footnote under the made-up list for `order`, which plays one change every `step`.
    static func caption(for order: SessionOrder, step: TimeInterval) -> String {
        SettingsWindowCore.caption(order: order.rawValue, stepSeconds: step)
            ?? unansweredCaption(for: order, step: step)
    }

    // MARK: - Without the core

    static let unanswered = SettingsWindowCore.Words(
        pages: SettingsPage.allCases.map {
            .init(name: $0.rawValue, title: $0.unansweredTitle, parent: $0.unansweredParent.rawValue)
        },
        sidebar: SettingsPage.unansweredSidebar.map(\.rawValue),
        general: .init(
            showWidget: "Show widget",
            lockPosition: "Lock position",
            lockPositionHelp: "Stops an accidental drag from moving the widget",
            lockSize: "Lock size",
            lockSizeHelp: "Stops an accidental drag on an edge from resizing the widget",
            resetPosition: "Reset Position",
            resetSize: "Reset Size",
            headlessRuns: "Headless runs",
            showHeadlessRuns: "Show headless runs",
            headlessRunsFootnote: "claude -p, Agent SDK runs and codex exec: a program starts them, and they have no "
                + "window. Shown, a click on one offers to end it.",
            closedSessions: "Closed sessions",
            transcripts: "Transcripts",
            readTranscripts: "Read transcripts"),
        rows: .init(
            parts: "Parts",
            partsHint: "Drag a row to reorder. Hover a part to read more about when it appears.",
            gap: "Gap — parts below it sit at the right end",
            shorten: "When the widget is narrow, shorten",
            keepDismissColumn: "Keep the × column on every row",
            restoreDefaults: "Restore Defaults"),
        order: .init(
            orderBy: "Order rows by",
            blocks: "Blocks",
            blocksHint: "Used by “By blocks”. Drag a row to reorder.",
            blocksNote: "Every block is always there, so no session drops out of the widget.",
            restoreDefaults: "Restore Defaults"),
        waitingBeacon: .init(
            showWaitingBeacon: "Show waiting beacon",
            showIn: "Show in",
            footnote: "The orange ring appears when chats need a reply. Click it to open those chats.",
            sizeAndPosition: "Size and position",
            sizeHint: "Saved with the current theme.",
            corner: "Corner"),
        widget: .init(sampleFootnote: "The same session at work and finished. Only a finished row has a ×."),
        menuBar: .init(
            icon: "Icon",
            style: "Style",
            iconFootnote: "At least one state stays in the icon.",
            menu: "Menu",
            listSessions: "List sessions in the menu",
            menuFootnote: "Listed sessions appear under the summary line; clicking one brings its window forward. "
                + "Past the number above, the list scrolls. Arrow keys skip the list, "
                + "so a session is chosen with the pointer.",
            menuDetails: "Menu details",
            accountLimits: "Account limits",
            agentResources: "Agents’ memory and CPU",
            machineResources: "Mac memory and CPU",
            resourcesDetail: "Turn on resource monitoring",
            beaconDetail: "When and where to show it"),
        appearance: .init(
            theme: "Theme", mode: "Mode", import: "Import…", export: "Export…", newTheme: "New Theme",
            widget: "Widget", size: "Size"),
        theme: .init(
            name: "Name", changesGoInto: "Changes go into", timingDetail: "Widget, menu bar, waiting beacon",
            timingNote: "How long things take and how far they fade. The same in light and dark.",
            widget: "Widget", background: "Background", material: "Material", opacity: "Opacity",
            lamps: "Lamps",
            lampsHint: "The dot at the start of each row in the widget. Hover a state's name to see when it happens.",
            lampsNote: "Dim changes brightness. Two-color fade changes color. Full cycle sets the time out and back.",
            restoreLamps: "Restore Default Lamps", fadeToHelp: "The second color. Used only by Two-color fade.",
            cycleHelp: "Seconds for one complete animation, out and back.",
            lampColumns: ["State", "Color", "Motion", "To color", "Full cycle"],
            statesHint:
                "The four states the menu bar icon counts. Motion is the Counts icon's, and the menu's if asked.",
            followsLamps: "Match the menu bar and the menu to the lamps", ownColour: "Its own",
            mostSessions: "Most sessions", oneLamp: "One lamp",
            sourceHelp: "Most sessions: the lamp of the phase most of this state's sessions are in right now.",
            statesNote:
                "A state can take the colour of one of its own lamps: Needs You from Waiting for you, Failed or "
                + "Terminal closed, and so on. Lamp colours were chosen for the widget's background, so check "
                + "them on a light menu bar too.",
            stateColumns: ["State", "Color from", "Color"],
            motionColumns: ["State", "Motion", "To color", "Full cycle"],
            otherColours: "Other colours"),
        timing: .init(
            widget: "Widget", restore: "Restore Default Timing",
            widgetHint: "The outline, the row card, the rows' moves, the lamps' dimming.",
            iconHeading: "Menu bar", iconHint: "The Counts icon's empty marks, and how far its marks dim."),
        parts: Dictionary(uniqueKeysWithValues: RowPart.allCases.map { ($0.rawValue, unansweredPart($0)) }),
        activityKinds: Dictionary(
            uniqueKeysWithValues: ActivityKind.allCases.map { ($0.rawValue, $0.unansweredSettingsName) }),
        orders: Dictionary(
            uniqueKeysWithValues: SessionOrder.allCases.map {
                ($0.rawValue, .init(title: $0.unansweredSettingsTitle, explanation: $0.unansweredSettingsExplanation))
            }),
        blocks: Dictionary(
            uniqueKeysWithValues: SessionBlock.allCases.map {
                ($0.rawValue, .init(title: $0.unansweredSettingsTitle, explanation: $0.unansweredSettingsExplanation))
            }),
        beaconScopes: Dictionary(
            uniqueKeysWithValues: [WaitingBeaconScope.fullScreenOnly, .allModes].map {
                ($0.rawValue, unansweredScopeTitle($0))
            }),
        corners: Dictionary(
            uniqueKeysWithValues: [false, true].map {
                ($0 ? "right" : "left", unansweredCornerTitle(onTheRight: $0))
            }))

    static func unansweredPart(_ part: RowPart) -> SettingsWindowCore.Part {
        .init(
            settingsName: part.unansweredSettingsName, appearsWhen: part.unansweredAppearsWhen,
            appearsWhenBriefly: part.unansweredAppearsWhenBriefly,
            help: "\(part.unansweredSettingsName): \(part.unansweredAppearsWhen)",
            variantTitles: part.unansweredVariantTitles)
    }

    static func unansweredScaleTitle(_ scale: CGFloat) -> String {
        "\(Int((scale * 100).rounded()))%"
    }

    static func unansweredSessionsBeforeScrolling(_ count: Int) -> String {
        "Sessions before scrolling: \(count)"
    }

    static func unansweredIsLastIconState(_ attention: SessionAttention, shown: Set<SessionAttention>) -> Bool {
        shown.contains(attention) && shown.count == 1
    }

    static func unansweredScopeTitle(_ scope: WaitingBeaconScope) -> String {
        switch scope {
        case .fullScreenOnly: "Full screen only"
        case .allModes: "All modes"
        }
    }

    static func unansweredCornerTitle(onTheRight: Bool) -> String {
        onTheRight ? "Top right" : "Top left"
    }

    static func unansweredCaption(for order: SessionOrder, step: TimeInterval) -> String {
        let held = "Rows hold their places while the pointer is over the widget."
        switch order {
        case .arrival: return "A made-up list. A session keeps its place until it closes. \(held)"
        case .recentActivity, .attention:
            return "A made-up list, one change every \(Int(step)) seconds. \(held)"
        case .blocks: return "A made-up list, grouped by the blocks below. \(held)"
        }
    }
}

extension RowPart {
    var settingsName: String { SettingsWords.part(self).settingsName }
    var appearsWhenBriefly: String { SettingsWords.part(self).appearsWhenBriefly }
    /// What hovering the part's switch says: its name, and when it appears.
    var settingsHelp: String { SettingsWords.part(self).help }
    var variantTitles: [String] { SettingsWords.part(self).variantTitles }
}

extension ActivityKind {
    var settingsName: String { SettingsWords.current.activityKinds[rawValue] ?? unansweredSettingsName }
}

extension SessionOrder {
    var settingsTitle: String { SettingsWords.current.orders[rawValue]?.title ?? unansweredSettingsTitle }
    var settingsExplanation: String {
        SettingsWords.current.orders[rawValue]?.explanation ?? unansweredSettingsExplanation
    }
}

extension SessionBlock {
    var settingsTitle: String { SettingsWords.current.blocks[rawValue]?.title ?? unansweredSettingsTitle }
    var settingsExplanation: String {
        SettingsWords.current.blocks[rawValue]?.explanation ?? unansweredSettingsExplanation
    }
}
