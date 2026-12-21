import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The core's words of the settings window against the ones this app wrote before
/// (`SettingsWords.unanswered`), asked of `SettingsWindowCore` directly: through
/// `SettingsWords` a silent fallback would compare the copies with themselves.
final class SettingsWordsRulesTests: XCTestCase {
    func testTheCoreSaysWhatTheAppSaid() throws {
        let core = try XCTUnwrap(SettingsWindowCore.words())
        let swift = SettingsWords.unanswered
        XCTAssertEqual(core.pages, swift.pages)
        XCTAssertEqual(core.sidebar, swift.sidebar)
        XCTAssertEqual(core.general, swift.general)
        XCTAssertEqual(core.rows, swift.rows)
        XCTAssertEqual(core.order, swift.order)
        XCTAssertEqual(core.waitingBeacon, swift.waitingBeacon)
        XCTAssertEqual(core.widget, swift.widget)
        XCTAssertEqual(core.theme, swift.theme)
        XCTAssertEqual(core.timing, swift.timing)
        XCTAssertEqual(core.menuBar, swift.menuBar)
        XCTAssertEqual(core.appearance, swift.appearance)
        for part in RowPart.allCases {
            XCTAssertEqual(core.parts[part.rawValue], swift.parts[part.rawValue], part.rawValue)
        }
        XCTAssertEqual(core.parts.count, RowPart.allCases.count)
        XCTAssertEqual(core.activityKinds, swift.activityKinds)
        XCTAssertEqual(core.orders, swift.orders)
        XCTAssertEqual(core.blocks, swift.blocks)
        XCTAssertEqual(core.beaconScopes, swift.beaconScopes)
        XCTAssertEqual(core.corners, swift.corners)
        XCTAssertEqual(core, swift, "a key the comparisons above leave out")
    }

    /// Every order with the steps a theme allows, a fraction included: it is dropped, as `Int()`
    /// drops it.
    func testTheCoreWritesTheOrderFootnoteAsTheAppDid() throws {
        for order in SessionOrder.allCases {
            for step in [1, 1.5, 2, 2.999, 4, 6] as [TimeInterval] {
                let core = try XCTUnwrap(SettingsWindowCore.caption(order: order.rawValue, stepSeconds: step))
                XCTAssertEqual(core, SettingsWords.unansweredCaption(for: order, step: step), "\(order) \(step)")
            }
        }
    }

    /// Every count the stepper allows, and a few outside it.
    func testTheCoreWritesTheStepperLineAsTheAppDid() throws {
        for count in [0, 1, 2, 21, 100] + Array(WidgetSettingsStore.menuSessionsBeforeScrollingRange) {
            let core = try XCTUnwrap(SettingsWindowCore.sessionsBeforeScrolling(count: count))
            XCTAssertEqual(core, SettingsWords.unansweredSessionsBeforeScrolling(count), "\(count)")
        }
    }

    /// Every set of states the icon can show, the empty one included, against every state.
    func testTheCoreGreysTheIconSwitchTheAppGreyed() throws {
        let counted = SessionAttention.counted
        var greyed = 0
        for mask in 0..<(1 << counted.count) {
            let shown = Set(counted.indices.filter { mask & (1 << $0) != 0 }.map { counted[$0] })
            for attention in counted {
                let core = try XCTUnwrap(
                    SettingsWindowCore.isLastIconState(attention.rawValue, shown: shown.map(\.rawValue).sorted()))
                let swift = SettingsWords.unansweredIsLastIconState(attention, shown: shown)
                XCTAssertEqual(core, swift, "\(attention) in \(shown)")
                if core { greyed += 1 }
            }
        }
        XCTAssertEqual(greyed, counted.count, "one greyed switch for each one-state set")
    }

    /// Every size on offer, and some between them: a half percent rounds away from zero, as
    /// `rounded()` does.
    func testTheCoreNamesEachSizeAsTheAppDid() throws {
        for scale in WidgetSettingsStore.offeredScales + [0.005, 0.875, 1.004, 1.005, 1.115, 2.5] {
            let core = try XCTUnwrap(SettingsWindowCore.scaleTitle(Double(scale)))
            XCTAssertEqual(core, SettingsWords.unansweredScaleTitle(scale), "\(scale)")
        }
    }

    /// The Appearance page's samples: the same sessions in the same order, and the `×` on the
    /// same rows.
    @MainActor
    func testTheCoreShowsTheSamplesTheAppShowed() throws {
        let core = try XCTUnwrap(SettingsWindowCore.samplePhases())
        let swift = SampleRowsPreview.unansweredPhases
        XCTAssertEqual(core.map(\.session), swift.map(\.session))
        XCTAssertEqual(core.map(\.offersDismiss), swift.map { $0.dismissal == .now })
        XCTAssertEqual(core.filter(\.offersDismiss).map(\.session.phase), [.completed])
        XCTAssertEqual(SampleRowsPreview.phases.map(\.session), core.map(\.session))
        XCTAssertEqual(SampleRowsPreview.phases.map(\.dismissal), swift.map(\.dismissal))
        for scale in WidgetSettingsStore.offeredScales {
            XCTAssertEqual(SettingsWords.scaleTitle(scale), SettingsWords.unansweredScaleTitle(scale), "\(scale)")
        }
    }

    /// The window reads the core's words, not the copies.
    func testTheWindowKeepsTheCoresWords() throws {
        XCTAssertEqual(SettingsWords.current, try XCTUnwrap(SettingsWindowCore.words()))
    }

    /// Each lookup finds its word under the key the core gives it: words unlike the copies come
    /// back as given, so a lookup that missed and fell back would show.
    func testEachWordIsFoundUnderItsKey() {
        let copies = SettingsWords.unanswered
        let marked = Self.words(
            copies,
            pages: copies.pages.map { .init(name: $0.name, title: "§" + $0.title, parent: "general") },
            sidebar: copies.sidebar.reversed(),
            parts: copies.parts.mapValues {
                .init(
                    settingsName: "§" + $0.settingsName, appearsWhen: $0.appearsWhen,
                    appearsWhenBriefly: $0.appearsWhenBriefly, help: "§" + $0.help, variantTitles: ["§"])
            },
            beaconScopes: copies.beaconScopes.mapValues { "§" + $0 }, corners: copies.corners.mapValues { "§" + $0 })
        for page in SettingsPage.allCases {
            XCTAssertEqual(SettingsWords.title(of: page, in: marked), "§" + page.unansweredTitle)
            XCTAssertEqual(SettingsWords.parent(of: page, in: marked), .general)
        }
        XCTAssertEqual(SettingsWords.sidebar(in: marked), SettingsPage.unansweredSidebar.reversed())
        for part in RowPart.allCases {
            XCTAssertEqual(SettingsWords.part(part, in: marked).settingsName, "§" + part.unansweredSettingsName)
            XCTAssertEqual(SettingsWords.part(part, in: marked).variantTitles, ["§"])
        }
        XCTAssertEqual(SettingsWords.scopeTitle(.allModes, in: marked), "§All modes")
        XCTAssertEqual(SettingsWords.scopeTitle(.fullScreenOnly, in: marked), "§Full screen only")
        XCTAssertEqual(SettingsWords.cornerTitle(onTheRight: true, in: marked), "§Top right")
        XCTAssertEqual(SettingsWords.cornerTitle(onTheRight: false, in: marked), "§Top left")
    }

    /// A sidebar the app cannot draw falls back whole.
    func testASidebarWithAnUnknownOrRepeatedPageFallsBack() {
        for sidebar in [[], ["general", "general"], ["general", "sideways"]] {
            let words = Self.words(SettingsWords.unanswered, sidebar: sidebar)
            XCTAssertEqual(SettingsWords.sidebar(in: words), SettingsPage.unansweredSidebar, "\(sidebar)")
        }
    }

    private static func words(
        _ base: SettingsWindowCore.Words, pages: [SettingsWindowCore.Page]? = nil, sidebar: [String]? = nil,
        parts: [String: SettingsWindowCore.Part]? = nil, beaconScopes: [String: String]? = nil,
        corners: [String: String]? = nil
    ) -> SettingsWindowCore.Words {
        SettingsWindowCore.Words(
            pages: pages ?? base.pages, sidebar: sidebar ?? base.sidebar, general: base.general, rows: base.rows,
            order: base.order, waitingBeacon: base.waitingBeacon, widget: base.widget, menuBar: base.menuBar,
            appearance: base.appearance, theme: base.theme, timing: base.timing,
            parts: parts ?? base.parts,
            activityKinds: base.activityKinds, orders: base.orders, blocks: base.blocks,
            beaconScopes: beaconScopes ?? base.beaconScopes, corners: corners ?? base.corners)
    }
}
