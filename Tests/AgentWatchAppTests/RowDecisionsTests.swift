import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import Foundation
import XCTest

@testable import AgentWatchApp

/// The core's decisions about a row (`widget_row_parts`, with the row's words) against the Swift
/// rules they replaced (`RowDecisions.Swift`): the parts drawn, where the part that gives way
/// goes, what stands where the `×` goes, the name read aloud and the timer's tone.
@MainActor
final class RowDecisionsTests: XCTestCase {
    private static var sessions: [SessionSnapshot] {
        get throws {
            struct Memory: Decodable { let sessions: [SessionSnapshot] }
            let url = URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent("Fixtures/WidgetText/sessions.json")
            return try JSONDecoder().decode(Memory.self, from: Data(contentsOf: url)).sessions
        }
    }

    /// Every part, each one that can give way in turn as the one that does (a template that
    /// names none is repaired to give the name), the column held and given up, the styles that
    /// change which words a row has, one kind counted, and a template with no part to give way.
    private static var layouts: [RowLayout] {
        let givingWay = (RowTemplateCore.partsGivingWay() ?? []).compactMap(RowPart.init(rawValue:))
        let every = RowPart.allCases
        var layouts: [RowLayout] = [.standard, .standard.changing(reservesDismissColumn: true)]
        for flexible in givingWay {
            for reserves in [false, true] {
                layouts.append(
                    RowLayout(
                        parts: every, flexible: flexible, resourceStyle: .both, reservesDismissColumn: reserves))
            }
        }
        layouts.append(
            RowLayout(
                parts: every, flexible: .project, nameStyle: .title, modelStyle: .effort, contextStyle: .tokens,
                resourceStyle: .processor))
        layouts.append(RowLayout(parts: [.counters, .name, .gap, .timer], flexible: .name, counterKinds: [.shell]))
        layouts.append(RowLayout(parts: [.fault, .context, .gap], flexible: nil, counterKinds: []))
        return layouts
    }

    func testTheLayoutsAreAsManyAsTheDocumentSays() {
        XCTAssertEqual(Self.layouts.count, 15)
        XCTAssertNil(Self.layouts.last?.flexible, "the last template has no part to give way")
    }

    private let moments = [
        Date(timeIntervalSinceReferenceDate: 800_000_400), .init(timeIntervalSinceReferenceDate: 800_010_000),
    ]

    func testTheCoreDecidesARowAsTheAppDid() throws {
        let sessions = try Self.sessions
        var checked = 0
        for layout in Self.layouts {
            for now in moments {
                for watches in [false, true] {
                    let rows = layout.rows(of: sessions, now: now, watchesResources: watches)
                    for (session, texts) in zip(sessions, rows) {
                        let label =
                            "\(session.id) \(layout.parts.map(\.rawValue)) \(layout.flexible?.rawValue ?? "-") \(now) \(watches)"
                        // The core answered, so that a fallback cannot pass for it.
                        let drawn = try XCTUnwrap(texts.drawn, label).compactMap(RowPart.init(rawValue:))
                        XCTAssertTrue(
                            RowDecisions.drawnParts(
                                texts, snapshot: session, layout: layout, showsResources: texts.showsResources
                            ).fromCore, label)
                        XCTAssertEqual(drawn.count, texts.drawn?.count, label)
                        XCTAssertEqual(
                            drawn,
                            RowDecisions.Swift.drawnParts(
                                texts, snapshot: session, layout: layout, showsResources: texts.showsResources),
                            label)
                        // Counted as the row counts it for `setFlexibleText`.
                        let index = drawn.first { $0 == layout.flexible }.map { flexible in
                            drawn.prefix { $0 != flexible }.count
                        }
                        XCTAssertEqual(texts.flexibleIndex, index, label)
                        XCTAssertEqual(
                            try XCTUnwrap(texts.dismissColumn, label),
                            RowDecisions.Swift.dismissColumn(texts.dismissal, layout: layout), label)
                        XCTAssertEqual(
                            try XCTUnwrap(texts.accessibleName, label), RowDecisions.Swift.accessibleName(texts), label)
                        checked += 1
                    }
                }
            }
        }
        XCTAssertGreaterThan(checked, 1_000)
    }

    /// Around each edge, a millisecond either side: a moment built from 1970's count lands a
    /// tenth of a microsecond off the exact edge, and which side depends on the number.
    func testTheTimersMomentsGiveTheToneTheAppGave() throws {
        let offsets: [TimeInterval] = [-1, 0, 0.001, 14.999, 15.001, 59.999, 60.001, 3_600]
        var phases = Set<SessionPhase>()
        for session in try Self.sessions {
            let texts = RowLayout.standard.rows(of: [session], now: moments[0], watchesResources: false)[0]
            let timer = try XCTUnwrap(texts.timer, session.id)
            phases.insert(session.phase)
            for offset in offsets {
                let now = session.lastObservedAt.addingTimeInterval(offset)
                XCTAssertEqual(
                    RowDecisions.timerTone(timer, snapshot: session, now: now),
                    RowDecisions.Swift.timerTone(session, now: now), "\(session.id) \(offset)")
            }
        }
        XCTAssertEqual(phases, Set(SessionPhase.allCases), "a phase no session in the fixtures is in")
    }

    /// Memory on either side of 1024 MB and of each tenth of a gigabyte, loads around a
    /// percent and past every core, and no figure at all, in every style.
    func testTheCoreWritesTheFiguresAsTheAppDid() throws {
        let mib: UInt64 = 1_048_576
        let footprints: [UInt64] =
            [
                0, 1, 512 * 1024, mib - 1, mib, 1023 * mib, 1023 * mib + mib / 2 - 1, 1023 * mib + mib / 2,
                1024 * mib - 1, 1024 * mib, 1024 * mib + 1, 1536 * mib, 1 << 50, UInt64.max,
            ]
            // Either side of where one decimal of gigabytes rounds up.
            + [1.05, 1.15, 1.25, 2.55, 9.95, 10.05, 99.95].flatMap { gigabytes -> [UInt64] in
                let edge = UInt64(gigabytes * 1_073_741_824)
                return [edge - 1, edge, edge + 1]
            }
        let loads: [Double?] = [nil, 0, 0.004, 0.005, 0.0051, 0.125, 0.5, 0.995, 1, 9.99, 9.995, 14, 100, -0.5]
        let figures: [ResourceFigure?] =
            [nil] + footprints.flatMap { footprint in loads.map { ResourceFigure(footprint: footprint, cpuLoad: $0) } }
        for style in [RowLayout.ResourceStyle.memory, .processor, .both] {
            let core = try XCTUnwrap(RowCore.resourceTexts(style: style.rawValue, figures: figures), "\(style)")
            XCTAssertEqual(core.count, figures.count)
            for (figure, texts) in zip(figures, core) {
                XCTAssertEqual(
                    texts, RowDecisions.Swift.resourceTexts(style, figure: figure),
                    "\(style) \(String(describing: figure))")
            }
        }
        for cores in [1, 2, 8, 9, 10, 14, 64, 1_024] {
            let core = try XCTUnwrap(RowCore.widestFigures(cores: cores))
            XCTAssertEqual(core.memory, RowDecisions.Swift.widestMemory)
            XCTAssertEqual(core.load, RowDecisions.Swift.widestLoad(cores: cores), "\(cores) cores")
        }
    }

    /// A row built from the core's answer draws what the core listed, its `×` as the core said,
    /// and the core decided it rather than the Swift rules.
    func testTheRowDrawsWhatTheCoreDecided() throws {
        let sessions = try Self.sessions
        for layout in Self.layouts {
            for watches in [false, true] {
                let rows = layout.rows(of: sessions, now: moments[1], watchesResources: watches)
                for (session, texts) in zip(sessions, rows) {
                    let row = HUDSessionRowView(
                        snapshot: session, now: moments[1], background: .graphite, lampScheme: LampScheme(),
                        layout: layout, showsResources: texts.showsResources, onFocus: {}, dismissal: texts.dismissal,
                        onRemove: {}, texts: texts)
                    XCTAssertTrue(row.partsDecidedByCore, session.id)
                    XCTAssertEqual(row.drawnParts.map(\.rawValue), texts.drawn, session.id)
                    XCTAssertEqual(row.dismissColumn, texts.dismissColumn, session.id)
                    XCTAssertEqual(row.accessibilityLabel(), texts.accessibleName, session.id)
                }
            }
        }
    }

    /// A row offered another `×` or another resources column than the core was asked about — a
    /// preview does that — is drawn by the Swift rules from what it was given.
    func testARowGivenOtherThanTheCoreWasAskedIsDrawnFromWhatItWasGiven() throws {
        let busy = try XCTUnwrap(try Self.sessions.first { $0.id == "claude:busy" })
        let layout = RowLayout(parts: RowPart.allCases, flexible: .name, reservesDismissColumn: true)
        let texts = layout.rows(of: [busy], now: moments[0], watchesResources: false)[0]
        XCTAssertEqual(texts.dismissColumn, .heldOpen)
        let row = HUDSessionRowView(
            snapshot: busy, now: moments[0], background: .graphite, lampScheme: LampScheme(), layout: layout,
            showsResources: true, onFocus: {}, dismissal: .now, onRemove: {}, texts: texts)
        XCTAssertEqual(row.dismissColumn, .button(enabled: true))
        XCTAssertFalse(row.partsDecidedByCore)
        XCTAssertTrue(row.drawnParts.contains(.resources))
    }

    /// The timer of a row already on screen turns quiet and then stale on later ticks, from the
    /// moments the core gave when the row was built.
    func testABuiltRowsTimerTurnsQuietThenStale() throws {
        let busy = try XCTUnwrap(try Self.sessions.first { $0.id == "claude:busy" })
        let built = busy.lastObservedAt.addingTimeInterval(1)
        let texts = RowLayout.standard.rows(of: [busy], now: built, watchesResources: false)[0]
        XCTAssertNotNil(texts.timer)
        let row = HUDSessionRowView(
            snapshot: busy, now: built, background: .graphite, lampScheme: LampScheme(), layout: .standard,
            onFocus: {}, dismissal: texts.dismissal, onRemove: {}, texts: texts)
        let plain = row.timerColor
        row.refreshTimer(now: busy.lastObservedAt.addingTimeInterval(20), elapsed: nil)
        XCTAssertEqual(row.timerColor, ThemeInUse.look.color(.timerQuiet))
        XCTAssertNotEqual(row.timerColor, plain)
        row.refreshTimer(now: busy.lastObservedAt.addingTimeInterval(61), elapsed: nil)
        XCTAssertEqual(row.timerColor, ThemeInUse.look.color(.timerStale))
    }
}
