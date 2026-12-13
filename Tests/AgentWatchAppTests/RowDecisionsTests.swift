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

    /// Every part, each one that can give way in turn as the one that does, and none; the
    /// column held and given up; every kind counted, one kind, and none of the session's.
    private static var layouts: [RowLayout] {
        let givingWay = (RowTemplateCore.partsGivingWay() ?? []).compactMap(RowPart.init(rawValue:))
        let every = RowPart.allCases
        var layouts: [RowLayout] = [.standard, .standard.changing(reservesDismissColumn: true)]
        for flexible in [nil] + givingWay.map(Optional.some) {
            for reserves in [false, true] {
                layouts.append(
                    RowLayout(
                        parts: every, flexible: flexible, resourceStyle: .both, reservesDismissColumn: reserves))
            }
        }
        layouts.append(RowLayout(parts: [.counters, .name, .gap, .timer], flexible: .name, counterKinds: [.shell]))
        layouts.append(RowLayout(parts: [.fault, .context, .gap], flexible: nil, counterKinds: []))
        return layouts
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
        let footprints: [UInt64] = [
            0, 1, 512 * 1024, mib - 1, mib, 1023 * mib, 1023 * mib + mib / 2 - 1, 1023 * mib + mib / 2,
            1024 * mib - 1, 1024 * mib, 1024 * mib + 1, 1075 * mib, 1076 * mib, 1536 * mib, 102_349 * mib,
            102_400 * mib, 1 << 50, UInt64.max,
        ]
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

    /// A row built from the core's answer draws what the core listed, its `×` as the core said.
    func testTheRowDrawsWhatTheCoreDecided() throws {
        let sessions = try Self.sessions
        let layout = RowLayout(parts: RowPart.allCases, flexible: .name, reservesDismissColumn: true)
        let rows = layout.rows(of: sessions, now: moments[0], watchesResources: false)
        for (session, texts) in zip(sessions, rows) {
            let row = HUDSessionRowView(
                snapshot: session, now: moments[0], background: .graphite, lampScheme: LampScheme(), layout: layout,
                onFocus: {}, dismissal: texts.dismissal, onRemove: {}, texts: texts)
            XCTAssertEqual(row.drawnParts.map(\.rawValue), texts.drawn, session.id)
            XCTAssertEqual(row.accessibilityLabel(), texts.accessibleName, session.id)
        }
    }
}
