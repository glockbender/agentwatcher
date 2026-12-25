import CoreGraphics
import Foundation

/// The rules about where the app's windows stand, asked of the core (`window_bridge`): the
/// widget's edge strips and lit bands, the frame a drag on an edge gives, where the widget and a
/// hover card open, how many rows hide past the list's edges, and the waiting beacon's screens,
/// place, cover test and words.
///
/// Rectangles go as the app holds them, a negative size included, and come back the same way.
/// Each answer is `nil` when the core refused, and also when a number is not finite: JSON has no
/// such number, and a drag or a scroll must not stop a debug copy over one.
public enum WindowCore {
    public struct Zone: Decodable, Equatable {
        public let rect: CGRect
        public let edge: String

        private enum Keys: String, CodingKey { case rect, edge }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: Keys.self)
            rect = try container.decode(RectForm.self, forKey: .rect).rect
            edge = try container.decode(String.self, forKey: .edge)
        }
    }

    public struct HiddenRows: Decodable, Equatable {
        public let above: Int
        public let below: Int
    }

    /// Which screens the beacon stands on: none, every one, or the ones another application covers.
    public enum BeaconScreens: String, Decodable {
        case none, all, fullScreen
    }

    public struct BeaconCount: Decodable, Equatable {
        public let title: String
        public let accessibilityLabel: String
    }

    public struct Constants: Decodable, Equatable {
        public let edgeThickness: Double
        /// How thick the lit band along an edge is: thinner than the strip it marks.
        public let highlightThickness: Double
        public let bandDepth: Double
        public let cornerRun: Double
        public let cardRowGap: Double
        public let hiddenRowFraction: Double
        /// The space kept between the widget and a screen's edge.
        public let screenMargin: Double
        /// The most rows the widget's height follows until a person sizes it by hand.
        public let mostRowsFollowed: Int
        public let beaconSide: Double
    }

    /// Another application's window: its process and its bounds, from the top left of the
    /// primary screen.
    public struct OtherWindow {
        public let owner: Int64
        public let bounds: CGRect

        public init(owner: Int64, bounds: CGRect) {
            self.owner = owner
            self.bounds = bounds
        }
    }

    public static func edgeZones(in bounds: CGRect, thickness: CGFloat) -> [Zone]? {
        ask(["rule": .text("edgeZones"), "bounds": rect(bounds), "thickness": number(thickness)])
    }

    /// The strip under `point`: `.some(nil)` for the middle of the widget.
    public static func zone(at point: CGPoint, in bounds: CGRect) -> Zone?? {
        ask(["rule": .text("zone"), "point": self.point(point), "bounds": rect(bounds)], answering: Zone?.self)
    }

    public static func highlightRects(
        for edge: String, in bounds: CGRect, depth: CGFloat, cornerRun: CGFloat
    ) -> [CGRect]? {
        let answer: [RectForm]? = ask([
            "rule": .text("highlightRects"), "edge": .text(edge), "bounds": rect(bounds),
            "depth": number(depth), "cornerRun": number(cornerRun),
        ])
        return answer?.map(\.rect)
    }

    public static func resizedFrame(
        from initial: CGRect, edge: String, delta: CGPoint, minimum: CGSize
    ) -> CGRect? {
        let answer: RectForm? = ask([
            "rule": .text("resizedFrame"), "initial": rect(initial), "edge": .text(edge),
            "delta": point(delta), "minimum": size(minimum),
        ])
        return answer?.rect
    }

    public static func origin(
        savedOrigin: CGPoint?, size widget: CGSize, visibleFrames: [CGRect], primaryVisibleFrame: CGRect,
        margin: CGFloat
    ) -> CGPoint? {
        let answer: PointForm? = ask([
            "rule": .text("origin"), "savedOrigin": savedOrigin.map(point) ?? .null, "size": size(widget),
            "visibleFrames": .list(visibleFrames.map(rect)), "primaryVisibleFrame": rect(primaryVisibleFrame),
            "margin": number(margin),
        ])
        return answer?.point
    }

    public static func centeredOrigin(for widget: CGSize, in visibleFrame: CGRect) -> CGPoint? {
        let answer: PointForm? = ask([
            "rule": .text("centeredOrigin"), "size": size(widget), "visibleFrame": rect(visibleFrame),
        ])
        return answer?.point
    }

    public static func cardOrigin(below row: CGRect, size card: CGSize, visibleFrame: CGRect?) -> CGPoint? {
        let answer: PointForm? = ask([
            "rule": .text("cardOrigin"), "row": rect(row), "size": size(card),
            "visibleFrame": visibleFrame.map(rect) ?? .null,
        ])
        return answer?.point
    }

    public static func hiddenRows(rowFrames: [CGRect], visible: CGRect) -> HiddenRows? {
        ask(["rule": .text("hiddenRows"), "rowFrames": .list(rowFrames.map(rect)), "visible": rect(visible)])
    }

    public static func beaconScreens(waitingCount: Int, enabled: Bool, scope: String) -> BeaconScreens? {
        ask([
            "rule": .text("beaconScreens"), "waitingCount": .integer(Int64(max(0, waitingCount))),
            "enabled": .flag(enabled), "scope": .text(scope),
        ])
    }

    public static func beaconFrame(on screen: CGRect, menuHeight: CGFloat, right: Bool, inset: CGFloat) -> CGRect? {
        let answer: RectForm? = ask([
            "rule": .text("beaconFrame"), "screen": rect(screen), "menuHeight": number(menuHeight),
            "right": .flag(right), "inset": number(inset),
        ])
        return answer?.rect
    }

    public static func isCovered(
        _ frame: CGRect, topInset: CGFloat, primaryHeight: CGFloat, by windows: [OtherWindow]
    ) -> Bool? {
        ask([
            "rule": .text("isCovered"), "frame": rect(frame), "topInset": number(topInset),
            "primaryHeight": number(primaryHeight),
            "windows": .list(
                windows.map { .object(["owner": .integer($0.owner), "bounds": rect($0.bounds)]) }),
        ])
    }

    /// `nil` for a negative count, which no rule counts: the caller says what it says.
    public static func beaconCount(_ count: Int) -> BeaconCount? {
        guard count >= 0 else { return nil }
        return ask(["rule": .text("beaconCount"), "count": .integer(Int64(count))])
    }

    public static func constants(cornerRadius: CGFloat) -> Constants? {
        ask(["rule": .text("constants"), "cornerRadius": number(cornerRadius)])
    }

    /// Hears each rule as it is sent, for the fixture test that checks what was recorded is what
    /// the app asks.
    @TaskLocal public static var hears: (@Sendable (Data) -> Void)?

    // MARK: - The question

    /// A rule's fields: JSON values small enough to tell a non-finite number before encoding.
    indirect enum Field: Encodable {
        case number(Double)
        /// A whole number, written without a fraction or an exponent whatever its size.
        case integer(Int64)
        case text(String)
        case flag(Bool)
        case null
        case list([Field])
        case object([String: Field])

        var isFinite: Bool {
            switch self {
            case let .number(value): value.isFinite
            case .integer, .text, .flag, .null: true
            case let .list(fields): fields.allSatisfy(\.isFinite)
            case let .object(fields): fields.values.allSatisfy(\.isFinite)
            }
        }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.singleValueContainer()
            switch self {
            case let .number(value): try container.encode(value)
            case let .integer(value): try container.encode(value)
            case let .text(value): try container.encode(value)
            case let .flag(value): try container.encode(value)
            case .null: try container.encodeNil()
            case let .list(fields): try container.encode(fields)
            case let .object(fields): try container.encode(fields)
            }
        }
    }

    private struct Envelope: Encodable {
        let op = "windowRule"
        let rule: [String: Field]
    }

    private static func ask<Answer: Decodable>(_ rule: [String: Field], answering: Answer.Type = Answer.self)
        -> Answer?
    {
        guard Field.object(rule).isFinite else { return nil }
        if let hears {
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.sortedKeys]
            if let question = try? encoder.encode(rule) { hears(question) }
        }
        return RustCore.ask(Envelope(rule: rule), answering: answering)
    }

    private static func number(_ value: CGFloat) -> Field { .number(Double(value)) }

    private static func point(_ point: CGPoint) -> Field {
        .object(["x": number(point.x), "y": number(point.y)])
    }

    private static func size(_ size: CGSize) -> Field {
        .object(["width": number(size.width), "height": number(size.height)])
    }

    /// The rectangle's own origin and size, not standardized: a negative size goes as it is.
    private static func rect(_ rect: CGRect) -> Field {
        .object([
            "x": number(rect.origin.x), "y": number(rect.origin.y),
            "width": number(rect.size.width), "height": number(rect.size.height),
        ])
    }

    private struct PointForm: Decodable {
        let x: Double
        let y: Double
        var point: CGPoint { CGPoint(x: x, y: y) }
    }

    struct RectForm: Decodable {
        let x: Double
        let y: Double
        let width: Double
        let height: Double
        var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
    }
}
