import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCoreBridge

/// The Swift side of `Fixtures/Windows/rules.json`: each window rule as the app asks it, on the
/// boundaries the rules turn on, with the question the app sends and the answer the Swift rules
/// give. The core path must give the same answer to the same question; the Rust core replays the
/// file (`engine_bridge`, `every_window_rule_answers_as_swift_did`).
///
/// `AGENT_WATCH_RECORD_FIXTURES=WindowRulesFixtureTests swift test --filter WindowRulesFixtureTests`
/// writes it again.
@MainActor
final class WindowRulesFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Windows/rules.json")

    /// A JSON value, compared exactly.
    indirect enum JSON: Codable, Equatable {
        case number(Double)
        case text(String)
        case flag(Bool)
        case null
        case list([JSON])
        case object([String: JSON])

        init(from decoder: any Decoder) throws {
            let container = try decoder.singleValueContainer()
            if container.decodeNil() {
                self = .null
            } else if let flag = try? container.decode(Bool.self) {
                self = .flag(flag)
            } else if let number = try? container.decode(Double.self) {
                self = .number(number)
            } else if let text = try? container.decode(String.self) {
                self = .text(text)
            } else if let list = try? container.decode([JSON].self) {
                self = .list(list)
            } else {
                self = .object(try container.decode([String: JSON].self))
            }
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            switch self {
            case let .number(value): try container.encode(value)
            case let .text(value): try container.encode(value)
            case let .flag(value): try container.encode(value)
            case .null: try container.encodeNil()
            case let .list(values): try container.encode(values)
            case let .object(values): try container.encode(values)
            }
        }
    }

    private struct Case {
        let name: String
        let ask: @MainActor () -> JSON
    }

    private struct Recorded: Codable {
        let name: String
        let rule: JSON
        let answer: JSON
    }

    // MARK: - The answers, in the core's form

    private static func json(_ rect: NSRect) -> JSON {
        .object([
            "x": .number(rect.origin.x), "y": .number(rect.origin.y),
            "width": .number(rect.size.width), "height": .number(rect.size.height),
        ])
    }

    private static func json(_ point: NSPoint) -> JSON { .object(["x": .number(point.x), "y": .number(point.y)]) }

    private static func json(_ zone: WidgetEdgeHighlightView.EdgeZone?) -> JSON {
        guard let zone else { return .null }
        return .object(["rect": json(zone.rect), "edge": .text(zone.edge.rawValue)])
    }

    // MARK: - The cases

    private static func cases() -> [Case] {
        typealias View = WidgetEdgeHighlightView
        var cases: [Case] = []
        func add(_ name: String, _ ask: @escaping @MainActor () -> JSON) { cases.append(Case(name: name, ask: ask)) }

        let widget = NSRect(x: 0, y: 0, width: 340, height: 84)
        let zoneBounds: [(String, NSRect)] = [
            ("the widget", widget),
            ("exactly two strips wide", NSRect(x: 0, y: 0, width: 12, height: 40)),
            ("exactly two strips tall", NSRect(x: 0, y: 0, width: 40, height: 12)),
            ("just over two strips", NSRect(x: 0, y: 0, width: 12.5, height: 12.5)),
            ("a negative size", NSRect(x: 340, y: 84, width: -340, height: -84)),
            ("away from the origin", NSRect(x: 10, y: -20, width: 100, height: 50)),
        ]
        for (name, bounds) in zoneBounds {
            add("edge zones: \(name)") { .list(View.edgeZones(in: bounds).map { json($0) }) }
        }
        add("edge zones: a thinner strip") { .list(View.edgeZones(in: widget, thickness: 2).map { json($0) }) }
        let points: [(String, NSPoint)] = [
            ("the lower-left corner", NSPoint(x: 0, y: 0)),
            ("just inside the corner's end", NSPoint(x: 5.999, y: 0)),
            ("where the corner ends", NSPoint(x: 6, y: 0)),
            ("the inner corner", NSPoint(x: 6, y: 6)),
            ("the right strip's start", NSPoint(x: 334, y: 42)),
            ("just left of the right strip", NSPoint(x: 333.999, y: 42)),
            ("on the right edge", NSPoint(x: 340, y: 42)),
            ("on the top edge", NSPoint(x: 170, y: 84)),
            ("the top strip's start", NSPoint(x: 170, y: 78)),
            ("the middle", NSPoint(x: 170, y: 42)),
            ("just outside on the left", NSPoint(x: -0.001, y: 10)),
            ("the upper-right corner strip", NSPoint(x: 339.5, y: 83.5)),
        ]
        for (name, point) in points {
            add("zone: \(name)") { json(View.zone(at: point, in: widget)) }
        }
        add("zone: a negative size, near its far corner") {
            json(View.zone(at: NSPoint(x: 339, y: 83), in: NSRect(x: 340, y: 84, width: -340, height: -84)))
        }
        add("zone: a widget with no strips") {
            json(View.zone(at: NSPoint(x: 1, y: 1), in: NSRect(x: 0, y: 0, width: 12, height: 40)))
        }

        for edge in View.Edge.allCases {
            add("lit: \(edge.rawValue)") { .list(View.highlightRects(for: edge, in: widget).map { json($0) }) }
            add("lit: \(edge.rawValue), a widget shorter than a corner's run") {
                .list(View.highlightRects(for: edge, in: NSRect(x: 0, y: 0, width: 40, height: 15)).map { json($0) })
            }
        }
        add("lit: a negative size") {
            .list(
                View.highlightRects(for: .topRight, in: NSRect(x: 340, y: 84, width: -340, height: -84)).map {
                    json($0)
                })
        }

        let initial = NSRect(x: 100, y: 100, width: 340, height: 120)
        let minimum = NSSize(width: 200, height: 84)
        for edge in View.Edge.allCases {
            add("drag: \(edge.rawValue)") {
                json(View.resizedFrame(from: initial, edge: edge, delta: NSPoint(x: 10, y: -7), minimum: minimum))
            }
            add("drag: \(edge.rawValue) past the minimum") {
                json(View.resizedFrame(from: initial, edge: edge, delta: NSPoint(x: 500, y: 500), minimum: minimum))
            }
            add("drag: \(edge.rawValue) inward past the minimum") {
                json(View.resizedFrame(from: initial, edge: edge, delta: NSPoint(x: -500, y: -500), minimum: minimum))
            }
        }
        add("drag: exactly to the minimum") {
            json(View.resizedFrame(from: initial, edge: .left, delta: NSPoint(x: 140, y: 0), minimum: minimum))
        }
        add("drag: a point short of the minimum") {
            json(View.resizedFrame(from: initial, edge: .left, delta: NSPoint(x: 139, y: 0), minimum: minimum))
        }
        add("drag: a point past the minimum") {
            json(View.resizedFrame(from: initial, edge: .left, delta: NSPoint(x: 141, y: 0), minimum: minimum))
        }
        add("drag: the top of a negative size") {
            json(
                View.resizedFrame(
                    from: NSRect(x: 440, y: 220, width: -340, height: -120), edge: .top,
                    delta: NSPoint(x: 0, y: 5), minimum: minimum))
        }
        add("drag: nowhere") {
            json(View.resizedFrame(from: initial, edge: .bottomLeft, delta: .zero, minimum: minimum))
        }

        let main = NSRect(x: 0, y: 0, width: 1440, height: 875)
        let screens = [
            main,
            NSRect(x: 1440, y: 0, width: 1920, height: 1055),
            NSRect(x: -1280, y: 100, width: 1280, height: 800),
            NSRect(x: 0, y: 900, width: 1440, height: 875),
        ]
        let places: [(String, NSPoint?, NSSize, CGFloat)] = [
            ("nothing saved", nil, NSSize(width: 340, height: 84), 10),
            ("on the edge two screens share", NSPoint(x: 1440, y: 100), NSSize(width: 340, height: 84), 10),
            ("on a screen's outer right edge", NSPoint(x: 3360, y: 100), NSSize(width: 340, height: 84), 10),
            ("on the left screen's corner", NSPoint(x: -1280, y: 100), NSSize(width: 340, height: 84), 10),
            ("on the screen above", NSPoint(x: 100, y: 900), NSSize(width: 340, height: 84), 10),
            ("near the right of its screen", NSPoint(x: 1400, y: 860), NSSize(width: 340, height: 84), 10),
            ("larger than its screen", NSPoint(x: 1500, y: 10), NSSize(width: 2000, height: 1200), 10),
            ("with no margin", NSPoint(x: 1400, y: 860), NSSize(width: 340, height: 84), 0),
            ("between the screens", NSPoint(x: 0, y: 887), NSSize(width: 340, height: 84), 10),
        ]
        for (name, saved, size, margin) in places {
            add("opens: \(name)") {
                json(
                    HUDPlacement.origin(
                        savedOrigin: saved, size: size, visibleFrames: screens, primaryVisibleFrame: main,
                        margin: margin))
            }
        }
        let centred: [(String, NSSize, NSRect)] = [
            ("the widget", NSSize(width: 340, height: 84), main),
            ("an odd size", NSSize(width: 101, height: 51), main),
            ("larger than the screen", NSSize(width: 2000, height: 1200), main),
            ("a screen left of the main one", NSSize(width: 340, height: 84), screens[2]),
        ]
        for (name, size, screen) in centred {
            add("reset place: \(name)") { json(HUDPlacement.centeredOrigin(for: size, in: screen)) }
        }

        let card = NSSize(width: 300, height: 200)
        let rows: [(String, NSRect, NSSize, NSRect?)] = [
            ("room below", NSRect(x: 100, y: 300, width: 340, height: 40), card, main),
            ("exactly room below", NSRect(x: 100, y: 204, width: 340, height: 40), card, main),
            ("just short of room below", NSRect(x: 100, y: 203.999, width: 340, height: 40), card, main),
            ("near the top as well", NSRect(x: 100, y: 150, width: 340, height: 700), card, main),
            ("at the right edge", NSRect(x: 1300, y: 500, width: 340, height: 40), card, main),
            (
                "larger than the screen", NSRect(x: 100, y: 500, width: 340, height: 40),
                NSSize(width: 2000, height: 1000), main
            ),
            ("no known screen", NSRect(x: 100, y: 10, width: 340, height: 40), card, nil),
            ("a screen left of the main one", NSRect(x: -1500, y: 150, width: 340, height: 40), card, screens[2]),
        ]
        for (name, row, size, visible) in rows {
            add("card: \(name)") { json(SessionHoverCard.origin(below: row, size: size, visibleFrame: visible)) }
        }

        let list = (0..<6).map { NSRect(x: 0, y: CGFloat($0) * 40, width: 300, height: 40) }
        let views: [(String, [NSRect], NSRect)] = [
            ("every row fits", list, NSRect(x: 0, y: 0, width: 300, height: 240)),
            ("exactly 0.3 of a row above", list, NSRect(x: 0, y: 12, width: 300, height: 100)),
            ("just over 0.3 of a row above", list, NSRect(x: 0, y: 12.001, width: 300, height: 100)),
            ("exactly 0.3 of a row below", list, NSRect(x: 0, y: 0, width: 300, height: 108)),
            ("just over 0.3 of a row below", list, NSRect(x: 0, y: 0, width: 300, height: 107.999)),
            ("a view shorter than a row", list, NSRect(x: 0, y: 45, width: 300, height: 30)),
            (
                "rows wider than the view", list.map { $0.insetBy(dx: -50, dy: 0) },
                NSRect(x: 0, y: 40, width: 300, height: 80)
            ),
            ("no rows", [], NSRect(x: 0, y: 0, width: 300, height: 100)),
        ]
        for (name, frames, visible) in views {
            add("hidden rows: \(name)") {
                let hidden = hiddenRows(rowFrames: frames, visibleRect: visible)
                return .object(["above": .number(Double(hidden.above)), "below": .number(Double(hidden.below))])
            }
        }

        let beacons: [(Int, Bool, WaitingBeaconScope)] = [
            (0, true, .allModes), (1, false, .allModes), (1, true, .allModes), (1, true, .fullScreenOnly),
            (0, true, .fullScreenOnly), (100, true, .fullScreenOnly), (-1, true, .allModes),
        ]
        for (count, enabled, scope) in beacons {
            add("beacon screens: \(count) waiting, \(enabled ? "on" : "off"), \(scope.rawValue)") {
                var asked = false
                let kept = FullScreenDot.targetScreens(
                    waitingCount: count, enabled: enabled, scope: scope, screens: [1],
                    fullScreen: { _ in
                        asked = true
                        return []
                    })
                return .text(asked ? "fullScreen" : kept.isEmpty ? "none" : "all")
            }
        }
        for (name, screen, menu, right) in [
            ("right, a short menu bar", main, CGFloat(24), true),
            ("left, a notch's menu bar", main, CGFloat(37), false),
            ("a screen left of the main one", screens[2], CGFloat(24), true),
        ] {
            add("beacon place: \(name)") {
                json(FullScreenDot.frame(on: screen, menuHeight: menu, right: right, inset: 8))
            }
        }

        let full = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let covers: [(String, NSRect, CGFloat, [(owner: pid_t, bounds: CGRect)])] = [
            ("one window", full, 0, [(7, CGRect(x: 0, y: 0, width: 1440, height: 900))]),
            ("off by exactly a point", full, 0, [(7, CGRect(x: 1, y: 0, width: 1440, height: 900))]),
            ("off by just under a point", full, 0, [(7, CGRect(x: 0.999, y: 0, width: 1440, height: 900))]),
            ("narrower by exactly a point", full, 0, [(7, CGRect(x: 0, y: 0, width: 1439, height: 900))]),
            ("narrower by just under a point", full, 0, [(7, CGRect(x: 0, y: 0, width: 1439.001, height: 900))]),
            (
                "a tab bar and a window under it", full, 0,
                [(7, CGRect(x: 0, y: 28, width: 1440, height: 872)), (7, CGRect(x: 0, y: 0, width: 1440, height: 72))]
            ),
            (
                "a gap of exactly a point", full, 0,
                [
                    (7, CGRect(x: 0, y: 0, width: 1440, height: 100)),
                    (7, CGRect(x: 0, y: 101, width: 1440, height: 799)),
                ]
            ),
            (
                "a gap of just over a point", full, 0,
                [
                    (7, CGRect(x: 0, y: 0, width: 1440, height: 100)),
                    (7, CGRect(x: 0, y: 101.001, width: 1440, height: 799)),
                ]
            ),
            (
                "the split shared by two applications", full, 0,
                [
                    (7, CGRect(x: 0, y: 0, width: 1440, height: 100)),
                    (8, CGRect(x: 0, y: 100, width: 1440, height: 800)),
                ]
            ),
            ("below the notch's band", full, 33, [(7, CGRect(x: 0, y: 33, width: 1440, height: 867))]),
            ("just past the notch's allowance", full, 33, [(7, CGRect(x: 0, y: 34.001, width: 1440, height: 866))]),
            ("short of the bottom by a point", full, 0, [(7, CGRect(x: 0, y: 0, width: 1440, height: 899))]),
            ("short of the bottom by more", full, 0, [(7, CGRect(x: 0, y: 0, width: 1440, height: 898.999))]),
            ("past the screen's top", full, 0, [(7, CGRect(x: 0, y: -1.001, width: 1440, height: 901))]),
            ("exactly a point above the screen's top", full, 0, [(7, CGRect(x: 0, y: -1, width: 1440, height: 901))]),
            ("exactly at the notch's allowance", full, 33, [(7, CGRect(x: 0, y: 34, width: 1440, height: 866))]),
            (
                "a screen under the main one", NSRect(x: 0, y: -1080, width: 1920, height: 1080), 0,
                [(7, CGRect(x: 0, y: 900, width: 1920, height: 1080))]
            ),
            ("no windows", full, 0, []),
        ]
        for (name, frame, inset, windows) in covers {
            add("covered: \(name)") {
                .flag(FullScreenDot.isCovered(frame, topInset: inset, primaryHeight: 900, by: windows))
            }
        }

        for count in [0, 1, 2, 99, 100, 1000] {
            add("beacon count: \(count)") {
                let words = WaitingBeaconButton.countWords(count)
                return .object(["title": .text(words.title), "accessibilityLabel": .text(words.accessibilityLabel)])
            }
        }
        return cases
    }

    private final class Heard: @unchecked Sendable {
        var questions: [Data] = []
    }

    private func recorded() throws -> (swift: [Recorded], core: [Recorded]) {
        var swift: [Recorded] = []
        var core: [Recorded] = []
        for item in Self.cases() {
            let swiftAnswer = WindowRules.$usesSwiftRules.withValue(true) { item.ask() }
            let heard = Heard()
            let coreAnswer = WindowCore.$hears.withValue({ heard.questions.append($0) }) { item.ask() }
            XCTAssertEqual(heard.questions.count, 1, "\(item.name): one question to the core")
            let rule = try heard.questions.first.map { try JSONDecoder().decode(JSON.self, from: $0) } ?? .null
            swift.append(Recorded(name: item.name, rule: rule, answer: swiftAnswer))
            core.append(Recorded(name: item.name, rule: rule, answer: coreAnswer))
        }
        return (swift, core)
    }

    /// The Swift rules write the fixture; the core must answer each question the same, and each
    /// question must be the one the app sends.
    func testEveryRuleAnswersWhatWasRecorded() throws {
        let (swift, core) = try recorded()
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        if recordsFixtures(of: Self.self) {
            try FileManager.default.createDirectory(
                at: Self.fixture.deletingLastPathComponent(), withIntermediateDirectories: true)
            try encoder.encode(swift).write(to: Self.fixture)
            return
        }
        let fixture = try JSONDecoder().decode([Recorded].self, from: Data(contentsOf: Self.fixture))
        XCTAssertEqual(fixture.map(\.name), swift.map(\.name))
        for (recorded, (swift, core)) in zip(fixture, zip(swift, core)) {
            XCTAssertEqual(swift.answer, recorded.answer, "the Swift rules: \(recorded.name)")
            XCTAssertEqual(core.answer, recorded.answer, "the core: \(recorded.name)")
            XCTAssertEqual(core.rule, recorded.rule, "the question: \(recorded.name)")
        }
    }

    /// The sizes the Swift rules hold are the ones the core holds.
    func testTheSizesAreTheCores() throws {
        let constants = try XCTUnwrap(WindowCore.constants(cornerRadius: WidgetStyle.windowCornerRadius))
        XCTAssertEqual(constants.edgeThickness, WidgetEdgeHighlightView.edgeThickness)
        XCTAssertEqual(constants.bandDepth, WidgetEdgeHighlightView.bandDepth)
        XCTAssertEqual(constants.cornerRun, WidgetEdgeHighlightView.cornerRun)
        XCTAssertEqual(constants.cardRowGap, SessionHoverCard.rowGap)
        XCTAssertEqual(constants.hiddenRowFraction, hiddenRowFraction)
        XCTAssertEqual(constants.beaconSide, WaitingBeaconButton.side)
    }

    /// A number JSON cannot carry is answered by the Swift rules, without a question to the core.
    func testANumberThatIsNotFiniteStaysWithSwift() {
        let heard = Heard()
        let frame = WindowCore.$hears.withValue({ heard.questions.append($0) }) {
            WidgetEdgeHighlightView.resizedFrame(
                from: NSRect(x: 0, y: 0, width: 340, height: 120), edge: .right,
                delta: NSPoint(x: CGFloat.nan, y: 0), minimum: NSSize(width: 200, height: 84))
        }
        XCTAssertTrue(heard.questions.isEmpty)
        XCTAssertEqual(frame.width, 200, "the Swift rule: the larger of the minimum and NaN")
        XCTAssertEqual(frame.height, 120)
    }

    /// How `NSRect` holds a point, which the core's rectangles copy (`geometry`): not on the right
    /// and top edges, so a point on the edge two screens share belongs to one; a negative size
    /// read from its smaller end; a rectangle flush with the edges inside. Measured on macOS 27.2.
    func testNSRectHoldsPointsTheWayTheCoreReadsThem() {
        let rect = NSRect(x: 0, y: 0, width: 10, height: 10)
        XCTAssertTrue(rect.contains(NSPoint(x: 0, y: 0)))
        XCTAssertTrue(rect.contains(NSPoint(x: 9.999, y: 9.999)))
        XCTAssertFalse(rect.contains(NSPoint(x: 10, y: 5)))
        XCTAssertFalse(rect.contains(NSPoint(x: 5, y: 10)))
        let negative = NSRect(x: 10, y: 10, width: -10, height: -10)
        XCTAssertTrue(negative.contains(NSPoint(x: 5, y: 5)))
        XCTAssertTrue(negative.contains(NSPoint(x: 0, y: 0)))
        XCTAssertFalse(negative.contains(NSPoint(x: 10, y: 10)))
        XCTAssertEqual(negative.width, 10)
        XCTAssertTrue(rect.contains(NSRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertTrue(rect.contains(NSRect(x: 2, y: 2, width: 8, height: 8)))
        XCTAssertFalse(rect.contains(NSRect(x: 2, y: 2, width: 8.001, height: 8)))
    }
}
