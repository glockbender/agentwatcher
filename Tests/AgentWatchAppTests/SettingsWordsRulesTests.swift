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

    /// The window reads the core's words, not the copies.
    func testTheWindowTakesTheCoresWords() throws {
        XCTAssertEqual(SettingsWords.current, try XCTUnwrap(SettingsWindowCore.words()))
        XCTAssertEqual(SettingsPage.sidebar, SettingsPage.unansweredSidebar)
        for page in SettingsPage.allCases {
            XCTAssertEqual(page.title, page.unansweredTitle)
            XCTAssertEqual(page.parent, page.unansweredParent)
        }
    }
}
