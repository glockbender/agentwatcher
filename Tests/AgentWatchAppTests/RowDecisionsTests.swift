import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import Foundation
import XCTest

@testable import AgentWatchApp

/// The core's decisions about a row (`widget_row_parts`, with the row's words) as they reach the
/// row the widget draws: the parts drawn, where the part that gives way goes, what stands where
/// the `×` goes, the name read aloud and the timer's tone. The rules themselves have their cases
/// in `native/core/tests/widget_row_parts.rs`.
@MainActor
final class RowDecisionsTests: XCTestCase {
    private static var sessions: [SessionSnapshot] {
        get throws { try FixtureFile.widgetTextSessions() }
    }

    /// Every part, each one that can give way in turn as the one that does (a template that
    /// names none is repaired to give the name), the column held and given up, the styles that
    /// change which words a row has, one kind counted, and a template with no part to give way.
    private static var layouts: [RowLayout] {
        let givingWay = RowTemplateCore.partsGivingWay().compactMap(RowPart.init(rawValue:))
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

    func testTheCoreDecidesEveryRowUnderEveryTemplate() throws {
        let sessions = try Self.sessions
        var checked = 0
        var showingResources = 0
        for layout in Self.layouts {
            for now in moments {
                for watches in [false, true] {
                    let rows = layout.rows(of: sessions, now: now, watchesResources: watches)
                    for (session, texts) in zip(sessions, rows) {
                        let label =
                            "\(session.id) \(layout.parts.map(\.rawValue)) \(layout.flexible?.rawValue ?? "-") "
                            + "\(now) \(watches)"
                        let (drawn, fromCore) = RowDecisions.drawnParts(
                            texts, layout: layout, showsResources: texts.showsResources)
                        XCTAssertTrue(fromCore, label)
                        XCTAssertEqual(texts.drawn?.count, drawn.count, label)
                        XCTAssertEqual(
                            drawn,
                            Self.expectedParts(texts, session: session, layout: layout),
                            label)
                        // Counted in parts, the counters once.
                        let index = drawn.first { $0 == layout.flexible }.map { flexible in
                            drawn.prefix { $0 != flexible }.count
                        }
                        XCTAssertEqual(texts.flexibleIndex, index, label)
                        XCTAssertEqual(texts.accessibleName, texts.unmarkedName?.nonEmpty ?? "Session", label)
                        // The column a preview's row takes, told here, is the one the core gives.
                        XCTAssertEqual(
                            RowDecisions.dismissColumn(.unanswered, dismissal: texts.dismissal, layout: layout),
                            try XCTUnwrap(texts.dismissColumn, label), label)
                        if texts.showsResources {
                            XCTAssertTrue(watches && layout.parts.contains(.resources), label)
                            showingResources += 1
                        }
                        checked += 1
                    }
                }
            }
        }
        XCTAssertGreaterThan(checked, 1_000)
        XCTAssertGreaterThan(showingResources, 100)
    }

    /// What a row draws, told from the session and the words it was given, so that a part list or a
    /// setting lost on its way across the bridge shows: the part that gives way whatever it holds,
    /// and of the others those with something to say.
    private static func expectedParts(
        _ texts: RowCore.Row, session: SessionSnapshot, layout: RowLayout
    ) -> [RowPart] {
        layout.parts.filter { part in
            guard part != layout.flexible else { return true }
            return switch part {
            case .timer, .lamp, .agent, .gap: true
            case .fault: session.monitoringFault != nil
            case .name, .project, .branch, .model, .host, .thread: texts.parts[part.rawValue] != nil
            case .counters: activityCounts(for: session).contains { layout.counterKinds.contains($0.kind) }
            case .context: texts.context != nil
            case .resources: texts.showsResources
            }
        }
    }

    /// Around each edge, a millisecond either side: a moment built from 1970's count lands a
    /// tenth of a microsecond off the exact edge, and which side depends on the number.
    func testTheTimersMomentsGiveTheTone() throws {
        let working: [(offset: TimeInterval, tone: RowDecisions.TimerTone)] = [
            (-1, .current), (0, .current), (0.001, .current), (14.999, .current), (15.001, .quiet),
            (59.999, .quiet), (60.001, .stale), (3_600, .stale),
        ]
        var phases = Set<SessionPhase>()
        for session in try Self.sessions {
            let texts = RowLayout.standard.rows(of: [session], now: moments[0], watchesResources: false)[0]
            let timer = try XCTUnwrap(texts.timer, session.id)
            phases.insert(session.phase)
            for (offset, tone) in working {
                let expected: RowDecisions.TimerTone =
                    switch session.phase {
                    case .planning, .executing, .waitingForChildren: tone
                    case .disconnected: .noSignal
                    default: .current
                    }
                XCTAssertEqual(
                    RowDecisions.timerTone(timer, now: session.lastObservedAt.addingTimeInterval(offset)),
                    expected, "\(session.id) \(offset)")
            }
        }
        XCTAssertEqual(phases, Set(SessionPhase.allCases), "a phase no session in the fixtures is in")
    }

    /// Memory on either side of 1024 MB and of each tenth of a gigabyte, loads around a
    /// percent and past every core, and no figure at all, in every style.
    func testTheCoreWritesTheFigures() throws {
        var memory: [(footprint: UInt64, text: String)] = [
            (0, "0 MB"), (1, "0 MB"), (524_288, "0 MB"), (1_048_575, "1 MB"), (1_048_576, "1 MB"),
            // 1023 MB, and the last byte before 1023.5 MB and that byte.
            (1_072_693_248, "1023 MB"), (1_073_217_535, "1023 MB"), (1_073_217_536, "1024 MB"),
            // The last byte before 1024 MB, 1024 MB, one byte more.
            (1_073_741_823, "1024 MB"), (1_073_741_824, "1.0 GB"), (1_073_741_825, "1.0 GB"),
            (1_610_612_736, "1.5 GB"), (1_125_899_906_842_624, "1048576.0 GB"),
            (UInt64.max, "17179869184.0 GB"),
        ]
        // Either side of where one decimal of gigabytes rounds up.
        let edges: [(gigabytes: Double, below: String, above: String)] = [
            (1.05, "1.0 GB", "1.1 GB"), (1.15, "1.1 GB", "1.2 GB"), (1.25, "1.2 GB", "1.3 GB"),
            (2.55, "2.5 GB", "2.6 GB"), (9.95, "9.9 GB", "10.0 GB"), (10.05, "10.0 GB", "10.1 GB"),
            (99.95, "99.9 GB", "100.0 GB"),
        ]
        for (gigabytes, below, above) in edges {
            let edge = UInt64(gigabytes * 1_073_741_824)
            memory += [(edge - 1, below), (edge, below), (edge + 1, above)]
        }
        let loads: [(load: Double?, text: String)] = [
            (nil, "–"), (0, "0%"), (0.004, "0%"), (0.005, "0%"), (0.0051, "1%"), (0.125, "12%"), (0.5, "50%"),
            (0.995, "100%"), (1, "100%"), (9.99, "999%"), (9.995, "999%"), (14, "1400%"), (100, "10000%"),
            (-0.5, "0%"),
        ]
        var figures: [ResourceFigure?] = [nil]
        var expected = [["–", "–"]]
        for (footprint, written) in memory {
            for (load, percent) in loads {
                figures.append(ResourceFigure(footprint: footprint, cpuLoad: load))
                expected.append([written, percent])
            }
        }
        XCTAssertEqual(RowDecisions.resourceTexts(.both, figures: figures), expected)
        XCTAssertEqual(RowDecisions.resourceTexts(.memory, figures: figures), expected.map { [$0[0]] })
        XCTAssertEqual(RowDecisions.resourceTexts(.processor, figures: figures), expected.map { [$0[1]] })
        // Every core busy, but no more than 999%.
        for (cores, load) in [
            (1, "100%"), (2, "200%"), (8, "800%"), (9, "900%"), (10, "999%"), (14, "999%"), (64, "999%"),
            (1_024, "999%"),
        ] {
            let widest = try XCTUnwrap(RowCore.widestFigures(cores: cores))
            XCTAssertEqual(widest.memory, ["1023 MB", "99.9 GB"])
            XCTAssertEqual(widest.load, load, "\(cores) cores")
        }
    }

    /// A row built from the core's answer draws what the core listed, its `×` as the core said.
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
                    // The part that gives way is listed whatever it holds.
                    let empty = layout.flexible.flatMap { texts.parts[$0.rawValue] == nil ? $0.rawValue : nil }
                    XCTAssertEqual(
                        row.drawnParts.map(\.rawValue), texts.drawn?.filter { $0 != empty }, session.id)
                    XCTAssertEqual(row.dismissColumn, texts.dismissColumn, session.id)
                    XCTAssertEqual(row.accessibilityLabel(), texts.accessibleName, session.id)
                    XCTAssertEqual(row.accessibilityValue() as? String, session.phase.settingsName, session.id)
                }
            }
        }
    }

    /// A row offered another `×` or another resources column than the core was asked about — a
    /// preview does that — is drawn from what it was given, with every part that has something to
    /// say.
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
        let watched = layout.rows(of: [busy], now: moments[0], watchesResources: true)[0]
        XCTAssertTrue(watched.showsResources)
        XCTAssertEqual(row.drawnParts.map(\.rawValue), watched.drawn, "as the core lists them when asked so")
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
