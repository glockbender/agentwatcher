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
        layouts.append(RowLayout.standard.changing(counterKinds: [.shell]))
        return layouts
    }

    func testTheRowsPageDecidesAsTheAppDid() throws {
        for layout in Self.layouts {
            let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling))
            for part in RowPart.allCases {
                let label = "\(part) in \(layout.parts)"
                let decided = try XCTUnwrap(page.parts[part.rawValue], label)
                XCTAssertEqual(decided.isLast, RowPartList.Swift.isLast(part, in: layout), label)
                XCTAssertEqual(
                    decided.note, RowPartList.Swift.note(for: part, in: layout, watchesResources: true), label)
                XCTAssertEqual(
                    decided.noteUnwatched, RowPartList.Swift.note(for: part, in: layout, watchesResources: false), label
                )
                XCTAssertEqual(decided.variantIndex, RowPartText.Swift.variantIndex(of: part, in: layout), label)
            }
            XCTAssertEqual(page.parts.count, RowPart.allCases.count)
            XCTAssertEqual(page.counterKindsTitle, RowPartText.Swift.counterKindsTitle(layout.counterKinds))
            XCTAssertEqual(page.shortenable, layout.parts.filter(\.canGiveWay).map(\.rawValue))
            XCTAssertEqual(page.rowsDetail, RowPartText.Swift.rowsDetail(of: layout))
        }
    }

    /// Every set of kinds of work counted, the menu's title for each.
    func testTheCounterMenuTitleForEverySetOfKinds() throws {
        let kinds = ActivityKind.allCases
        for mask in 0..<(1 << kinds.count) {
            let counted = Set(kinds.indices.filter { mask & (1 << $0) != 0 }.map { kinds[$0] })
            let layout = RowLayout.standard.changing(counterKinds: counted)
            let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling))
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

    /// The page keeps the core's answer for its template, and its notes read the watching
    /// from that one answer, whichever way it is asked first.
    func testThePageKeepsTheCoresAnswerAndReadsTheWatchingFromIt() throws {
        let layout = RowLayout.standard.changing(parts: RowLayout.standard.parts + [.resources])
        let page = try XCTUnwrap(SettingsWindowCore.rowsPage(layout.spelling))
        XCTAssertEqual(RowsPageDecisions.of(layout), page)
        for watches in [false, true, false] {
            XCTAssertEqual(
                RowPartList.note(for: .resources, in: layout, watchesResources: watches),
                watches ? page.parts["resources"]?.note : page.parts["resources"]?.noteUnwatched)
        }
        XCTAssertEqual(RowPartList.shortenable(in: layout).map(\.rawValue), page.shortenable)
        XCTAssertEqual(RowPartText.rowsDetail(of: layout), page.rowsDetail)
        XCTAssertEqual(RowPartText.counterKindsTitle(of: layout), page.counterKindsTitle)
    }

    /// The made-up list started at three moments and played for twenty steps of lengths a
    /// theme allows, the length changed between steps, against the Swift list.
    func testTheMadeUpListPlaysAsTheAppPlayedIt() throws {
        let starts = [
            Date(timeIntervalSince1970: 1_000_000), Date(timeIntervalSinceReferenceDate: 0),
            Date(
                timeIntervalSinceReferenceDate: 123.5),
        ]
        for start in starts {
            let core = try XCTUnwrap(SettingsWindowCore.orderDemoStart(now: start))
            var swift = SessionOrderDemo(unansweredAt: start)
            XCTAssertEqual(core.sessions, swift.sessions, "\(start)")
            XCTAssertEqual(core.now, swift.now.timeIntervalSinceReferenceDate)
            XCTAssertEqual(core.exact, swift.asked.exact, "a list the core starts counts what Swift would")
            var played = core
            for (index, step) in [2.0, 1.5, 6.0, 1.0, 4.25].cycle(20).enumerated() {
                played = try XCTUnwrap(SettingsWindowCore.orderDemoAdvance(played, step: step))
                swift.unansweredAdvance(by: step)
                XCTAssertEqual(played.sessions, swift.sessions, "step \(index) from \(start)")
                XCTAssertEqual(played.now, swift.now.timeIntervalSinceReferenceDate, "step \(index)")
                XCTAssertEqual(played.step, swift.step)
            }
        }
    }

    /// A step no binary fraction holds: the core counts nanoseconds where Swift added doubles and
    /// let their rounding pile up, so after 40 steps the moments differ by less than ten
    /// microseconds, and nothing a person sees does — the phases, the step, and which session
    /// was heard from last.
    func testAStepNoBinaryFractionHoldsMovesTheListAsTheAppDid() throws {
        let start = Date(timeIntervalSince1970: 1_000_000)
        var played = try XCTUnwrap(SettingsWindowCore.orderDemoStart(now: start))
        var swift = SessionOrderDemo(unansweredAt: start)
        for (index, step) in [1.1, 2.3, 1.7, 5.9].cycle(40).enumerated() {
            played = try XCTUnwrap(SettingsWindowCore.orderDemoAdvance(played, step: step))
            swift.unansweredAdvance(by: step)
            let label = "step \(index)"
            XCTAssertEqual(played.step, swift.step, label)
            XCTAssertEqual(played.now, swift.now.timeIntervalSinceReferenceDate, accuracy: 1e-5, label)
            XCTAssertEqual(played.sessions.map(\.phase), swift.sessions.map(\.phase), label)
            for (core, app) in zip(played.sessions, swift.sessions) {
                XCTAssertEqual(
                    core.lastObservedAt.timeIntervalSinceReferenceDate,
                    app.lastObservedAt.timeIntervalSinceReferenceDate, accuracy: 1e-5, label)
            }
            let heardLast = { (sessions: [SessionSnapshot]) in
                sessions.sorted { $0.lastObservedAt > $1.lastObservedAt }.map(\.id)
            }
            XCTAssertEqual(heardLast(played.sessions), heardLast(swift.sessions), label)
        }
        for order in SessionOrder.allCases {
            XCTAssertEqual(
                try XCTUnwrap(SettingsWindowCore.orderDemoPlays(order: order.rawValue)),
                SessionOrderDemo.unansweredPlays(order), "\(order)")
        }
    }

    /// The list as the window plays it: forty steps of 1.1 s through the core leave its clock
    /// exactly 44 s on, which only the core's own count handed back unread can give, and a list
    /// the Swift rules played for a while goes on through the core as if Swift had played it all.
    func testTheWindowsListKeepsTheCoresCountAndTakesOverFromSwift() throws {
        let start = Date(timeIntervalSince1970: 1_000_000)
        var demo = SessionOrderDemo(now: start)
        for _ in 0..<40 {
            demo.advance(by: 1.1)
        }
        XCTAssertEqual(demo.step, 40)
        XCTAssertEqual(demo.asked.exact.now, 1_000_044_000_000_000)

        var mixed = SessionOrderDemo(unansweredAt: start)
        var swift = SessionOrderDemo(unansweredAt: start)
        for index in 0..<13 {
            if index < 3 {
                mixed.unansweredAdvance(by: 1.1)
            } else {
                let before = mixed.step
                mixed.advance(by: 1.1)
                XCTAssertNotNil(SettingsWindowCore.orderDemoAdvance(mixed.asked, step: 1.1), "step \(index)")
                XCTAssertEqual(mixed.step, before + 1)
            }
            swift.unansweredAdvance(by: 1.1)
            XCTAssertEqual(mixed.sessions.map(\.phase), swift.sessions.map(\.phase), "step \(index)")
            XCTAssertEqual(
                mixed.now.timeIntervalSinceReferenceDate, swift.now.timeIntervalSinceReferenceDate, accuracy: 1e-5)
        }
        XCTAssertEqual(mixed.step, swift.step)
    }

    /// Every drag in lists of one to seven: dropped on an item, as the Swift rule put it, and as
    /// SwiftUI reports it, as `Array.move` put it.
    func testEveryDragLandsWhereTheAppPutIt() throws {
        for count in 1...7 {
            let items = Array(0..<count)
            for from in items {
                for target in items {
                    let to = try XCTUnwrap(items.firstIndex(of: target))
                    let order = try XCTUnwrap(SettingsWindowCore.moving(count: count, from: from, to: to))
                    XCTAssertEqual(
                        order, Reorder.unansweredMoving(from, onto: target, in: items),
                        "\(from) onto \(target) of \(count)")
                }
                for destination in 0...count {
                    var swiftUI = items
                    swiftUI.move(fromOffsets: [from], toOffset: destination)
                    let to = destination > from ? destination - 1 : destination
                    let order = try XCTUnwrap(SettingsWindowCore.moving(count: count, from: from, to: to))
                    XCTAssertEqual(order, swiftUI, "\(from) before \(destination) of \(count)")
                    XCTAssertEqual(
                        Reorder.moving(items, fromOffsets: [from], toOffset: destination), swiftUI)
                }
            }
        }
        XCTAssertEqual(Reorder.moving([0, 1, 2, 3], fromOffsets: [0, 2], toOffset: 4), [1, 3, 0, 2])
    }

    /// The sample session in every phase, and what Restore Defaults on the Order page sets.
    func testTheSampleAndTheOrderDefaultsAreTheAppsOwn() throws {
        for phase in SessionPhase.allCases {
            XCTAssertEqual(
                try XCTUnwrap(SettingsWindowCore.sampleSession(id: "codex:sample", phase: phase.rawValue)),
                SampleSession.unanswered(id: "codex:sample", phase: phase), "\(phase)")
        }
        let defaults = try XCTUnwrap(SettingsWindowCore.orderDefaults())
        XCTAssertEqual(defaults.order, SettingsModel.unansweredOrderDefaults.order.rawValue)
        XCTAssertEqual(defaults.blocks, SettingsModel.unansweredOrderDefaults.blocks.map(\.rawValue))
    }
}

extension Array {
    /// The elements again and again, `count` of them in all.
    fileprivate func cycle(_ count: Int) -> [Element] {
        (0..<count).map { self[$0 % self.count] }
    }
}
