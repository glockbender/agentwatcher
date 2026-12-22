import AgentWatchCore
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCoreBridge

/// A row held to a width narrower than its parts (ADR-0065). In what order it gives them up is
/// the core's rule, with cases of its own in `native/core/tests/widget_fit.rs`; here is that the
/// row measures itself truly and draws exactly what the core left it.
@MainActor
final class NarrowRowTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 7_000)
    private let everything = RowLayout(
        parts: [
            .timer, .lamp, .agent, .fault, .name, .project, .branch, .model, .host, .thread, .gap, .counters, .context,
            .resources,
        ],
        flexible: .name
    )

    /// The room for the name is what the other pieces leave, so a sum that misses the row's own
    /// width by a point sends the row past the widget's edge by that point.
    func testThePiecesAddUpToTheRow() {
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            for dismissal in [RowDismissal.now, .notOffered(until: .distantFuture)] {
                let row = makeRow(busy(), layout: everything, style: style, dismissal: dismissal)
                let width: CGFloat = 5_000
                let measured = row.measured(for: width)
                let pieces = measured.pieces.map(\.width).reduce(0, +)
                let gaps = CGFloat(measured.pieces.count - 1) * style.elementSpacing
                let sum = pieces + gaps + (width - measured.width)
                // A label is measured rounded up and drawn to half a point, so never too narrow.
                let rounding = 0.5 * CGFloat(measured.pieces.count)
                XCTAssertGreaterThanOrEqual(sum, row.fittingSize.width, "at \(Int(scale * 100))%, \(dismissal)")
                XCTAssertLessThanOrEqual(
                    sum, row.fittingSize.width + rounding, "at \(Int(scale * 100))%, \(dismissal)")
            }
        }
    }

    func testARowIsNeverWiderThanItsRoom() {
        var cases = 0
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            // The narrowest is less than a row gets in the smallest widget, 86 points at half size.
            for base: CGFloat in [170, 200, 240, 300, 420, 600] {
                for flexible in [RowPart.name, .branch, .thread] {
                    for dismissal in [RowDismissal.now, .notOffered(until: .distantFuture)] {
                        let layout = RowLayout(parts: everything.parts, flexible: flexible)
                        let row = makeRow(busy(), layout: layout, style: style, dismissal: dismissal)
                        let width = (base * scale).rounded()
                        HUDSessionRowView.fit([row], toWidth: width, style: style)
                        XCTAssertLessThanOrEqual(
                            row.fittingSize.width, width + 0.5,
                            "\(Int(base)) points at \(Int(scale * 100))%, \(flexible) gives way, \(dismissal)")
                        cases += 1
                    }
                }
            }
        }
        XCTAssertGreaterThan(cases, 100)
    }

    /// What this answers: at 200 points the context's `333k` was drawn as `3` and read as a
    /// figure. A label holds its whole text or is not in the row; only the word that gives way is
    /// cut.
    func testNoFigureIsEverCut() {
        for scale: CGFloat in [0.5, 1, 1.5, 2] {
            let style = WidgetStyle(scale: scale)
            for base in stride(from: CGFloat(180), through: 620, by: 20) {
                let row = makeRow(busy(), layout: everything, style: style, dismissal: .now)
                let width = (base * scale).rounded()
                HUDSessionRowView.fit([row], toWidth: width, style: style)
                row.frame = NSRect(x: 0, y: 0, width: width, height: style.rowHeight)
                row.layoutSubtreeIfNeeded()
                let name = busy().title ?? ""
                for label in labels(in: row) where !label.isHidden && label.stringValue != name {
                    XCTAssertGreaterThanOrEqual(
                        label.frame.width + 0.5, label.fittingSize.width,
                        "`\(label.stringValue)` in \(Int(base)) points at \(Int(scale * 100))%")
                }
            }
        }
    }

    func testARowWithRoomKeepsEverything() {
        let row = makeRow(busy(), layout: everything)
        let whole = row.fittingSize.width
        let parts = row.drawnParts
        HUDSessionRowView.fit([row], toWidth: whole + 8, style: .standard)
        XCTAssertEqual(row.fittingSize.width, whole, accuracy: 0.5)
        XCTAssertEqual(row.drawnParts, parts)
        XCTAssertGreaterThanOrEqual(parts.count, 12, "this session fills nearly every part")
    }

    /// The marks that say something about the session outlast the words the card repeats.
    func testANarrowRowKeepsItsSymbolsAndLosesItsWords() {
        let row = makeRow(busy(), layout: everything)
        HUDSessionRowView.fit([row], toWidth: 260, style: .standard)
        for part in [RowPart.timer, .lamp, .agent, .fault, .name, .counters] {
            XCTAssertTrue(row.drawnParts.contains(part), "\(part)")
        }
        for part in [RowPart.project, .branch, .model, .host, .thread] {
            XCTAssertFalse(row.drawnParts.contains(part), "\(part)")
        }
    }

    /// A counter gives up its number before itself: `1` says no more than the symbol does.
    func testACounterOfOneLosesItsNumberFirst() {
        let row = makeRow(busy(), layout: everything)
        XCTAssertTrue(labels(in: row).contains { $0.stringValue == "2" })
        let whole = row.fittingSize.width
        // Too narrow by more than the name can give, and by less than a word is wide.
        let name = labelWidth(of: busy().title ?? "", font: WidgetStyle.standard.titleFont)
        let width = whole - (name - WidgetStyle.standard.comfortableTitleWidth) - 1
        HUDSessionRowView.fit([row], toWidth: width, style: .standard)
        XCTAssertFalse(labels(in: row).contains { $0.stringValue == "1" })
        XCTAssertTrue(labels(in: row).contains { $0.stringValue == "2" })
        XCTAssertTrue(row.drawnParts.contains(.branch), "no word had to go")
    }

    /// The first letter stays whatever the room: it can be hovered, and it still tells two
    /// neighbouring rows apart.
    func testARowWithNoRoomAtAllKeepsAFirstLetter() {
        let row = makeRow(busy(), layout: .standard)
        HUDSessionRowView.fit([row], toWidth: 60, style: .standard)
        XCTAssertEqual(labels(in: row).last?.stringValue, "R…")
    }

    /// What a narrow row leaves out is not restated by the next reading either.
    func testResourcesLeftOutOfANarrowRowAreNotRefreshed() {
        let row = makeRow(busy(), layout: everything)
        XCTAssertNotNil(row.resourceStyle)
        HUDSessionRowView.fit([row], toWidth: 170, style: .standard)
        XCTAssertFalse(row.drawnParts.contains(.resources))
        XCTAssertNil(row.resourceStyle)
        XCTAssertFalse(row.refreshResources(ResourceFigure(footprint: 1 << 30, cpuLoad: 0.5)))
    }

    /// A load past `999%` needs a digit more than its label keeps room for, and the name gives it:
    /// also a name that was whole until then.
    func testAFigureThatGrowsTakesItsRoomFromTheName() throws {
        for room: CGFloat in [0, 1, -40] {
            let layout = RowLayout(parts: everything.parts, flexible: .name, resourceStyle: .both)
            let row = makeRow(busy(), layout: layout, dismissal: .now)
            let width = ceil(row.fittingSize.width) + room
            HUDSessionRowView.fit([row], toWidth: width, style: .standard)
            row.refreshResources(ResourceFigure(footprint: 512 << 20, cpuLoad: 99))
            row.widthAnchor.constraint(equalToConstant: width).isActive = true
            row.layoutSubtreeIfNeeded()
            let text = try XCTUnwrap(row.shownResources.last)
            XCTAssertEqual(text, "9900%")
            let figure = try XCTUnwrap(labels(in: row).first { $0.stringValue == text })
            XCTAssertGreaterThanOrEqual(figure.frame.width + 0.5, figure.fittingSize.width, "with \(room) to spare")
        }
    }

    /// Without the core's answer the row still fits as far as its name can give way.
    func testWithoutAnAnswerOnlyTheNameIsCut() throws {
        let row = makeRow(busy(), layout: everything)
        let whole = row.measured(for: row.fittingSize.width)
        XCTAssertTrue(HUDSessionRowView.unansweredFits(row.measured(for: 2_000), .standard).allSatisfy { $0 == .whole })
        let name = try XCTUnwrap(whole.pieces.firstIndex { $0.part == "name" })
        let narrower = row.measured(for: row.fittingSize.width - 100)
        for (index, fit) in HUDSessionRowView.unansweredFits(narrower, .standard).enumerated() {
            guard index == name else {
                XCTAssertEqual(fit, .whole)
                continue
            }
            guard case .cut(let width) = fit else { return XCTFail("\(fit)") }
            XCTAssertEqual(width, whole.pieces[name].width - 100, accuracy: 0.5 * CGFloat(whole.pieces.count))
        }
    }

    /// The core answers for each row in its own place, whatever its neighbours hold.
    func testRowsAreHeldToOneWidthEachByItsOwnParts() {
        let quiet = makeRow(testSession(title: "Quiet", lastObservedAt: now), layout: everything)
        let full = makeRow(busy(), layout: everything)
        HUDSessionRowView.fit([quiet, full], toWidth: 260, style: .standard)
        XCTAssertTrue(labels(in: quiet).contains { $0.stringValue == "Quiet" })
        XCTAssertLessThanOrEqual(full.fittingSize.width, 260.5)
    }

    // MARK: - Building a row

    private func busy() -> SessionSnapshot {
        var session = testSession(
            title: "Rewrite the narrow rows of the widget on both systems",
            projectName: "agent-watch",
            activities: [
                SessionActivity(id: "a", kind: .shell, startedAt: now),
                SessionActivity(id: "b", kind: .subagent, startedAt: now),
                SessionActivity(id: "c", kind: .subagent, startedAt: now),
                SessionActivity(id: "d", kind: .tool, startedAt: now),
            ],
            clientKind: .cli,
            lastObservedAt: now
        )
        session.gitBranch = "claude/mac-narrow-rows"
        session.contextTelemetry = .init(totalInputTokens: 333_000)
        session.monitoringFault = .unexplainedSilence
        return session
    }

    private func makeRow(
        _ session: SessionSnapshot,
        layout: RowLayout,
        style: WidgetStyle = .standard,
        dismissal: RowDismissal = .notOffered(until: .distantFuture)
    ) -> HUDSessionRowView {
        HUDSessionRowView(
            snapshot: session, now: now, background: .graphite, lampScheme: LampScheme(), layout: layout, style: style,
            showsResources: layout.shows(.resources),
            resourceFigure: ResourceFigure(footprint: 512 << 20, cpuLoad: 0.12),
            onFocus: {}, dismissal: dismissal, onRemove: {})
    }

    private func labels(in view: NSView) -> [NSTextField] {
        view.subviews.flatMap { [$0 as? NSTextField].compactMap { $0 } + labels(in: $0) }
    }
}
