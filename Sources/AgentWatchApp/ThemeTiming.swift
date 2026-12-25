import AgentWatchCoreBridge

extension WidgetTheme {
    /// The numbers behind how things move and fade, the same in light and dark: in groups, as
    /// the settings window's Timing page shows them. The defaults, the titles, the ranges and the
    /// units are the core's (`theme`).
    struct Timing: Codable, Equatable, Sendable {
        var widget: Widget
        var menuBar: MenuBar
        var dot: Dot

        /// Every number held to its range, and the beacon in one of its two corners. The built-in
        /// theme's when the core has no answer.
        var clamped: Timing { ThemeCore.clamped(self) ?? WidgetTheme.standard.timing }

        struct Widget: Codable, Equatable, Sendable {
            /// The outline flashed when the widget is shown: for how long, each pulse, how faint.
            var highlightSeconds: Double
            var highlightPulseSeconds: Double
            var highlightPulseLow: Double
            /// How long the pointer rests on a row before its card opens.
            var hoverCardDelay: Double
            /// How long a row takes to reach its new place, and the order example's step.
            var rowMoveSeconds: Double
            var orderExampleStep: Double
            /// How far a dimming lamp fades: a disc, and a ring, which needs more to register.
            var lampDimDisc: Double
            var lampDimRing: Double
            /// The wash under a hovered row, on a light and on a dark background.
            var hoverWashLight: Double
            var hoverWashDark: Double
            /// The border of the hidden-sessions counter while one of them needs you, and otherwise.
            var counterBorder: Double
            var counterBorderQuiet: Double
            /// How strongly the theme's colour tints glass; clear glass takes half.
            var glassTint: Double

            static let fields = Field.all(
                WidgetTheme.constants.timing.widget,
                [
                    "highlightSeconds": \Self.highlightSeconds, "highlightPulseSeconds": \Self.highlightPulseSeconds,
                    "highlightPulseLow": \Self.highlightPulseLow, "hoverCardDelay": \Self.hoverCardDelay,
                    "rowMoveSeconds": \Self.rowMoveSeconds, "orderExampleStep": \Self.orderExampleStep,
                    "lampDimDisc": \Self.lampDimDisc, "lampDimRing": \Self.lampDimRing,
                    "hoverWashLight": \Self.hoverWashLight, "hoverWashDark": \Self.hoverWashDark,
                    "counterBorder": \Self.counterBorder, "counterBorderQuiet": \Self.counterBorderQuiet,
                    "glassTint": \Self.glassTint,
                ])
        }

        struct MenuBar: Codable, Equatable, Sendable {
            /// What an empty mark is drawn at.
            var emptyMark: Double
            /// How far a dimming mark fades: needs you, and every other state.
            var dimNeedsYou: Double
            var dimOthers: Double

            static let fields = Field.all(
                WidgetTheme.constants.timing.menuBar,
                [
                    "emptyMark": \Self.emptyMark, "dimNeedsYou": \Self.dimNeedsYou, "dimOthers": \Self.dimOthers,
                ])
        }

        /// Placement of the waiting beacon. The dot key also reads older themes.
        struct Dot: Codable, Equatable, Sendable {
            var ringDiameter: Double
            var inset: Double
            var corner: String

            static let fields = Field.all(
                WidgetTheme.constants.timing.dot, ["ringDiameter": \Self.ringDiameter, "inset": \Self.inset])

            /// Of a timing held to its ranges, whose corner is one of the two.
            @MainActor var isOnTheRight: Bool { corner == ThemeEditorRules.corner(onTheRight: true) }
        }

        /// One number the Timing page offers, and the range a file is held to.
        struct Field<Group>: @unchecked Sendable {
            let title: String
            let path: WritableKeyPath<Group, Double>
            let range: ClosedRange<Double>
            /// As the editor's vocabulary names it: `seconds`, `fraction` or `points`.
            let unit: String

            /// The core's fields, each over the property its key names. One without a property
            /// means that the two halves of one build do not fit together (ADR-0071).
            static func all(
                _ fields: [ThemeCore.Constants<WidgetTheme>.Field], _ paths: [String: WritableKeyPath<Group, Double>]
            ) -> [Field] {
                fields.map { field in
                    guard let path = paths[field.key] else {
                        fatalError("The core offers a timing this app does not keep: \(field.key)")
                    }
                    return Field(title: field.title, path: path, range: field.range, unit: field.unit)
                }
            }
        }
    }
}
