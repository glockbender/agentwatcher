import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The words of the settings window as the bridge brings them from the core. The words
/// `Fixtures/Settings/pages.json` holds are checked by `SettingsWordsFixtureTests`; written out
/// here are the ones it does not: the Edit Theme and Timing pages, the names of the pages and of
/// the kinds of work, the Gap, and the lines written for a number.
final class SettingsWordsRulesTests: XCTestCase {
    private let words = SettingsWords.current

    func testThePagesTheirTitlesAndParents() {
        XCTAssertEqual(
            Dictionary(uniqueKeysWithValues: words.pages.map { ($0.name, [$0.title, $0.parent]) }),
            [
                "widget": ["Widget", "widget"], "rows": ["Rows", "widget"], "order": ["Order", "widget"],
                "appearance": ["Appearance", "appearance"], "theme": ["Edit Theme", "appearance"],
                "timing": ["Timing", "appearance"], "themes": ["Your Themes", "appearance"],
                "menuBar": ["Menu Bar", "menuBar"], "waitingBeacon": ["Waiting Beacon", "waitingBeacon"],
                "resources": ["Resources", "resources"], "general": ["General", "general"],
                "tooling": ["Tooling", "tooling"], "gitProtection": ["Git Protection", "gitProtection"],
                "worktreeDisk": ["Working Copies", "worktreeDisk"], "diagnostics": ["Diagnostics", "diagnostics"],
            ])
        XCTAssertEqual(
            SettingsPage.sidebar,
            [
                .general, .tooling, .gitProtection, .worktreeDisk, .appearance, .menuBar, .waitingBeacon, .widget,
                .resources, .diagnostics,
            ])
    }

    /// Every value this app has finds its word: a lookup that misses draws nothing.
    func testEveryValueHasAWord() {
        XCTAssertEqual(words.pages.count, SettingsPage.allCases.count)
        for page in SettingsPage.allCases {
            let named = words.pages.first { $0.name == page.rawValue }
            XCTAssertEqual(page.title, named?.title, page.rawValue)
            XCTAssertEqual(page.parent.rawValue, named?.parent, page.rawValue)
        }
        XCTAssertEqual(words.sidebar, SettingsPage.sidebar.map(\.rawValue))
        XCTAssertEqual(words.parts.count, RowPart.allCases.count)
        for part in RowPart.allCases {
            XCTAssertFalse(part.settingsName.isEmpty, part.rawValue)
            XCTAssertFalse(part.appearsWhenBriefly.isEmpty, part.rawValue)
            XCTAssertEqual(
                part.settingsHelp, "\(part.settingsName): \(words.parts[part.rawValue]?.appearsWhen ?? "-")")
        }
        XCTAssertEqual(words.orders.count, SessionOrder.allCases.count)
        for order in SessionOrder.allCases {
            XCTAssertFalse(order.settingsTitle.isEmpty, order.rawValue)
            XCTAssertFalse(order.settingsExplanation.isEmpty, order.rawValue)
        }
        XCTAssertEqual(words.blocks.count, SessionBlock.allCases.count)
        for block in SessionBlock.allCases {
            XCTAssertFalse(block.settingsTitle.isEmpty, block.rawValue)
            XCTAssertFalse(block.settingsExplanation.isEmpty, block.rawValue)
        }
        for phase in SessionPhase.allCases {
            XCTAssertFalse(phase.settingsName.isEmpty, phase.rawValue)
            XCTAssertFalse(phase.explanation.isEmpty, phase.rawValue)
        }
        for fault in MonitoringFault.allCases { XCTAssertFalse(fault.summary.isEmpty, fault.rawValue) }
        for kind in ActivityKind.allCases { XCTAssertNotNil(words.activities[kind.rawValue], kind.rawValue) }
        for source in AgentSource.allCases {
            XCTAssertNotNil(words.agents[source.rawValue], source.rawValue)
        }
        XCTAssertEqual(words.iconStyles.map(\.name), MenuBarIconStyle.allCases.map(\.rawValue))
        XCTAssertEqual(SettingsWords.scopeTitle(.allModes), "All modes")
        XCTAssertEqual(SettingsWords.scopeTitle(.fullScreenOnly), "Full screen only")
        XCTAssertEqual(SettingsWords.cornerTitle(onTheRight: true), "Top right")
        XCTAssertEqual(SettingsWords.cornerTitle(onTheRight: false), "Top left")
        XCTAssertEqual(SettingsWords.general.updates, "Updates")
        XCTAssertEqual(SettingsWords.general.checkNow, "Check Now")
        XCTAssertEqual(SettingsWords.general.checkAutomatically, "Check for updates automatically")
    }

    func testTheKindsOfWork() {
        XCTAssertEqual(
            Dictionary(uniqueKeysWithValues: ActivityKind.allCases.map { ($0, $0.settingsName) }),
            [
                .shell: "Shell commands", .subagent: "Subagents", .backgroundTask: "Background tasks",
                .compaction: "Compacting context", .advisor: "Asking the advisor",
                .elicitation: "MCP server questions", .tool: "Tool calls",
            ])
        XCTAssertEqual(words.activityKinds.count, ActivityKind.allCases.count)
    }

    func testTheGap() {
        XCTAssertEqual(RowPart.gap.settingsName, "Gap")
        XCTAssertEqual(
            words.parts["gap"]?.appearsWhen,
            "In every row. Everything after it sits at the right edge, and a row has exactly one.")
        XCTAssertEqual(RowPart.gap.appearsWhenBriefly, "always")
        XCTAssertEqual(RowPart.gap.variantTitles, [])
    }

    func testTheEditThemePage() {
        let theme = words.theme
        XCTAssertEqual(theme.name, "Name")
        XCTAssertEqual(theme.changesGoInto, "Changes go into")
        XCTAssertEqual(theme.timingDetail, "Widget, menu bar, waiting beacon")
        XCTAssertEqual(
            theme.timingNote, "How long things take and how far they fade. The same in light and dark.")
        XCTAssertEqual(theme.widget, "Widget")
        XCTAssertEqual(theme.background, "Background")
        XCTAssertEqual(theme.material, "Material")
        XCTAssertEqual(theme.opacity, "Opacity")
        XCTAssertEqual(theme.lamps, "Lamps")
        XCTAssertEqual(
            theme.lampsHint,
            "The dot at the start of each row in the widget. Hover a state's name to see when it happens.")
        XCTAssertEqual(
            theme.lampsNote,
            "Dim changes brightness. Two-color fade changes color. Full cycle sets the time out and back.")
        XCTAssertEqual(theme.restoreLamps, "Restore Default Lamps")
        XCTAssertEqual(theme.fadeToHelp, "The second color. Used only by Two-color fade.")
        XCTAssertEqual(theme.cycleHelp, "Seconds for one complete animation, out and back.")
        XCTAssertEqual(theme.lampColumns, ["State", "Color", "Motion", "To color", "Full cycle"])
        XCTAssertEqual(
            theme.statesHint,
            "The four states the menu bar icon counts. Motion is the Counts icon's, and the menu's if asked.")
        XCTAssertEqual(theme.followsLamps, "Match the menu bar and the menu to the lamps")
        XCTAssertEqual(theme.ownColour, "Its own")
        XCTAssertEqual(theme.mostSessions, "Most sessions")
        XCTAssertEqual(theme.oneLamp, "One lamp")
        XCTAssertEqual(
            theme.sourceHelp,
            "Most sessions: the lamp of the phase most of this state's sessions are in right now.")
        XCTAssertEqual(
            theme.statesNote,
            "A state can take the colour of one of its own lamps: Needs You from Waiting for you, Failed or "
                + "Terminal closed, and so on. Lamp colours were chosen for the widget's background, so check "
                + "them on a light menu bar too.")
        XCTAssertEqual(theme.stateColumns, ["State", "Color from", "Color"])
        XCTAssertEqual(theme.motionColumns, ["State", "Motion", "To color", "Full cycle"])
        XCTAssertEqual(theme.otherColours, "Other colours")
    }

    func testTheTimingPage() {
        let timing = words.timing
        XCTAssertEqual(timing.widget, "Widget")
        XCTAssertEqual(timing.restore, "Restore Default Timing")
        XCTAssertEqual(timing.widgetHint, "The outline, the row card, the rows' moves, the lamps' dimming.")
        XCTAssertEqual(timing.iconHeading, "Menu bar")
        XCTAssertEqual(timing.iconHint, "The Counts icon's empty marks, and how far its marks dim.")
    }

    /// Every order's footnote. A fraction of a second is dropped.
    func testTheOrderFootnote() {
        let held = "Rows hold their places while the pointer is over the widget."
        let steps: [(TimeInterval, String)] = [(1, "1"), (1.5, "1"), (2, "2"), (2.999, "2"), (4, "4"), (6, "6")]
        for (step, seconds) in steps {
            let change = "A made-up list, one change every \(seconds) seconds. \(held)"
            XCTAssertEqual(SettingsWords.caption(for: .recentActivity, step: step), change)
            XCTAssertEqual(SettingsWords.caption(for: .attention, step: step), change)
            XCTAssertEqual(
                SettingsWords.caption(for: .arrival, step: step),
                "A made-up list. A session keeps its place until it closes. \(held)")
            XCTAssertEqual(
                SettingsWords.caption(for: .blocks, step: step),
                "A made-up list, grouped by the blocks below. \(held)")
        }
    }

    /// Every count the stepper allows, and a few outside it.
    func testTheStepperLine() {
        for count in [0, 1, 2, 21, 100] + Array(WidgetSettingsStore.menuSessionsBeforeScrollingRange) {
            XCTAssertEqual(SettingsWords.sessionsBeforeScrolling(count), "Sessions before scrolling: \(count)")
        }
    }

    /// Every set of states the icon can show, the empty one included, against every state: only
    /// the one state still shown is greyed.
    func testTheIconSwitchOfTheLastStateIsGreyed() {
        let counted = SessionAttention.counted
        for mask in 0..<(1 << counted.count) {
            let shown = Set(counted.indices.filter { mask & (1 << $0) != 0 }.map { counted[$0] })
            for attention in counted {
                XCTAssertEqual(
                    SettingsWords.isLastIconState(attention, shown: shown), shown == [attention],
                    "\(attention) in \(shown)")
            }
        }
    }

    /// Sizes off the list too: a half percent rounds away from zero.
    func testTheNameOfASize() {
        let names: [(Double, String)] = [
            (0.5, "50%"), (0.55, "55%"), (1, "100%"), (1.15, "115%"), (2, "200%"), (0.005, "1%"), (0.875, "88%"),
            (1.004, "100%"), (1.005, "100%"), (1.115, "112%"), (2.5, "250%"),
        ]
        for (scale, name) in names {
            XCTAssertEqual(SettingsWindowCore.scaleTitle(scale), name, "\(scale)")
        }
        XCTAssertEqual(
            WidgetSettingsStore.offeredScales.map(SettingsWords.scaleTitle),
            stride(from: 50, through: 200, by: 5).map { "\($0)%" })
    }

    /// The Appearance page's samples: a lamp of each kind a person meets most, the `×` on the
    /// finished one.
    @MainActor
    func testTheAppearanceSamples() {
        let core = SettingsWindowCore.samplePhases()
        XCTAssertEqual(
            core.map(\.session),
            [
                SettingsWindowCore.sampleSession(id: "theme:waitingForUser", phase: "waitingForUser"),
                SettingsWindowCore.sampleSession(id: "theme:executing", phase: "executing"),
                SettingsWindowCore.sampleSession(id: "theme:completed", phase: "completed"),
            ])
        XCTAssertEqual(core.map(\.offersDismiss), [false, false, true])
        XCTAssertEqual(SampleRowsPreview.phases.map(\.session), core.map(\.session))
        XCTAssertEqual(
            SampleRowsPreview.phases.map(\.dismissal),
            [.notOffered(until: .distantFuture), .notOffered(until: .distantFuture), .now])
    }
}
