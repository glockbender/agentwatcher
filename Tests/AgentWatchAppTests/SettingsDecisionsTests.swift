import AgentWatchCore
import AgentWatchCoreBridge
import XCTest

@testable import AgentWatchApp

/// The core's decisions of the settings window against the Swift rules they replaced, asked of
/// `SettingsWindowCore` directly: through the app's wrappers a silent fallback would compare the
/// Swift rules with themselves.
final class SettingsDecisionsTests: XCTestCase {
    /// Templates with one part, with the gap alone beside a part, with every part, in reverse,
    /// with each style chosen and with some kinds of work counted.
    private static var layouts: [RowLayout] {
        var layouts: [RowLayout] = [
            .standard, RowLayout(parts: [.lamp, .gap]), RowLayout(parts: [.gap, .name]),
            RowLayout(parts: RowPart.allCases), RowLayout(parts: RowPart.allCases.reversed()),
            RowLayout(parts: [.resources, .context, .gap], counterKinds: []),
        ]
        layouts.append(
            RowLayout(
                parts: RowPart.allCases, nameStyle: .title, modelStyle: .effort, contextStyle: .tokens,
                resourceStyle: .processor))
        layouts.append(RowLayout.standard.changing(contextStyle: .both, resourceStyle: .both))
        layouts.append(RowLayout.standard.changing(counterKinds: [.shell, .tool]))
        return layouts
    }

    func testTheRowsPageDecidesAsTheAppDid() throws {
        for layout in Self.layouts {
            for watches in [false, true] {
                let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling, watchesResources: watches))
                for part in RowPart.allCases {
                    let label = "\(part) in \(layout.parts) watching \(watches)"
                    let decided = try XCTUnwrap(page.parts[part.rawValue], label)
                    XCTAssertEqual(decided.isLast, RowPartList.Swift.isLast(part, in: layout), label)
                    XCTAssertEqual(
                        decided.note,
                        RowPartList.Swift.note(for: part, in: layout, watchesResources: watches), label)
                    XCTAssertEqual(decided.variantIndex, RowPartText.Swift.variantIndex(of: part, in: layout), label)
                }
                XCTAssertEqual(page.parts.count, RowPart.allCases.count)
                XCTAssertEqual(page.counterKindsTitle, RowPartText.Swift.counterKindsTitle(layout.counterKinds))
                XCTAssertEqual(page.shortenable, layout.parts.filter(\.canGiveWay).map(\.rawValue))
                XCTAssertEqual(page.rowsDetail, RowPartText.Swift.rowsDetail(of: layout))
            }
        }
    }

    /// Every set of kinds of work counted, the menu's title for each.
    func testTheCounterMenuTitleForEverySetOfKinds() throws {
        let kinds = ActivityKind.allCases
        for mask in 0..<(1 << kinds.count) {
            let counted = Set(kinds.indices.filter { mask & (1 << $0) != 0 }.map { kinds[$0] })
            let layout = RowLayout.standard.changing(counterKinds: counted)
            let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling, watchesResources: true))
            XCTAssertEqual(page.counterKindsTitle, RowPartText.Swift.counterKindsTitle(layout.counterKinds))
        }
    }

    /// The list read again or kept, and the row's parts from it, with each part switched on and
    /// off — from the list as the page builds it, reversed, and one that disagrees with the row.
    func testTheListAndItsSwitchesAsTheAppDid() throws {
        for layout in Self.layouts {
            let listed = RowPartList.Swift.listed(for: layout)
            let lists = [[], listed, listed.reversed(), RowPart.allCases, [RowPart.gap]]
            for list in lists {
                let names = list.map(\.rawValue)
                let label = "\(list) in \(layout.parts)"
                XCTAssertEqual(
                    try XCTUnwrap(SettingsWindowCore.syncedList(layout.spelling, listed: names), label),
                    RowPartList.Swift.synced(list, in: layout).map(\.rawValue), label)
                XCTAssertEqual(
                    try XCTUnwrap(SettingsWindowCore.rowParts(layout.spelling, listed: names), label),
                    RowPartList.Swift.parts(from: list, in: layout).map(\.rawValue), label)
                for part in RowPart.allCases {
                    for on in [false, true] {
                        XCTAssertEqual(
                            try XCTUnwrap(
                                SettingsWindowCore.rowParts(
                                    layout.spelling, listed: names, switching: (part.rawValue, on)), label),
                            RowPartList.Swift.parts(from: list, in: layout, switching: part, on: on).map(\.rawValue),
                            "\(part) \(on) \(label)")
                    }
                }
            }
        }
    }

    /// Each part's variants, indexes past either end included, and each kind counted or not.
    func testAVariantAndACountedKindChangeTheTemplateAsTheAppDid() throws {
        for layout in Self.layouts {
            for part in RowPart.allCases {
                for index in -2...4 {
                    let core = try XCTUnwrap(
                        SettingsWindowCore.choosingVariant(layout.spelling, part: part.rawValue, index: index))
                    XCTAssertEqual(
                        core, RowPartText.Swift.layout(layout, choosing: index, for: part).spelling,
                        "\(part) \(index) in \(layout.parts)")
                }
            }
            for kind in ActivityKind.allCases {
                for counted in [false, true] {
                    let core = try XCTUnwrap(
                        SettingsWindowCore.counting(layout.spelling, kind: kind.rawValue, counted: counted))
                    XCTAssertEqual(core, RowPartText.Swift.layout(layout, counting: kind, counted).spelling)
                }
            }
        }
    }

    /// Walks through every page, back past the start, forward past the end, and to the page
    /// already shown, each step against the Swift walk.
    func testTheHistoryWalksAsTheAppWalkedIt() throws {
        var history = SettingsModel.History(page: SettingsPage.unansweredSidebar[0], back: [], forward: [])
        var steps: [(String, SettingsPage?)] = SettingsPage.allCases.map { ("go", $0) }
        steps += Array(repeating: ("back", nil), count: 17) + Array(repeating: ("forward", nil), count: 5)
        steps += [("go", .rows), ("go", .rows), ("back", nil), ("go", .general), ("forward", nil)]
        for (step, target) in steps {
            let core = try XCTUnwrap(
                SettingsModel.walked(history, step: step, to: target), "\(step) \(String(describing: target))")
            XCTAssertEqual(core, SettingsModel.swiftWalked(history, step: step, to: target), "\(step) from \(history)")
            history = core
        }
    }

    /// The app's own rules take the core's answers: a list kept from the core's sync, the page's
    /// switches from its decisions.
    func testTheWindowTakesTheCoresDecisions() throws {
        let layout = RowLayout(parts: [.lamp, .gap])
        let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling, watchesResources: true))
        XCTAssertEqual(RowsPageDecisions.of(layout), page)
        XCTAssertEqual(RowPartList.isLast(.lamp, in: layout), page.parts["lamp"]?.isLast)
    }
}
