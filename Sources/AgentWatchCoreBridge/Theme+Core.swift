import AgentWatchCore
import Foundation

/// A theme's look, asked of the core (`theme_bridge`): what it decides, what a change to it
/// writes, and what no theme changes. The look goes over as the theme file writes it — the app's
/// own `Codable` form — and every colour comes back as `#RRGGBB`, with `AA` after it when not
/// opaque.
public enum ThemeCore {
    /// A lamp or a mark: its colour, how it moves, the colour a `gradient` goes to and one full
    /// round trip in seconds.
    public struct Style: Decodable, Equatable, Sendable {
        public let color: String
        public let motion: String
        public let fadeTo: String
        public let cycle: Double
    }

    /// A background, and whether the text that stands out from it is dark.
    public struct Background: Decodable, Equatable, Sendable {
        public let colour: String
        public let darkText: Bool
    }

    /// The colours of a row's text and of its warning mark.
    public struct TextColours: Decodable, Equatable, Sendable {
        public let text: String
        public let secondary: String
        public let warning: String
    }

    /// Everything a look decides for one count of sessions by phase. `Sphere` is the app's form
    /// of the sphere's movements, each number already held to its range.
    public struct Decisions<Sphere: Decodable & Sendable>: Decodable, Sendable {
        public let background: Background
        public let textOnLight: TextColours
        public let textOnDark: TextColours
        /// By phase.
        public let lamps: [String: Style]
        /// By `WidgetTheme.Role`.
        public let roles: [String: String]
        /// Each state's own colour, whether or not it follows a lamp at the moment.
        public let ownAccents: [String: String]
        /// Where each state's colour comes from: `own`, `mostSessions` or a phase.
        public let sources: [String: String]
        /// The phase whose lamp each state takes its colour from for these counts, if any.
        public let lampFor: [String: String?]
        /// Each state's colour as drawn, for these counts.
        public let accents: [String: String]
        /// Each state's mark, for these counts.
        public let marks: [String: Style]
        /// A menu line's mark, by its session's phase, for these counts.
        public let menuMarks: [String: Style]
        public let followsLamps: Bool
        public let dependsOnSessionPhases: Bool
        public let menuColors: String
        public let menuMotion: String
        public let material: String
        public let opacity: Double
        public let sphere: Sphere
    }

    /// Everything `look` decides for `phases`, or `nil` when the core cannot read it.
    public static func decisions<Look: Encodable, Sphere: Decodable & Sendable>(
        of look: Look, phases: [SessionPhase: Int], sphere: Sphere.Type
    ) -> Decisions<Sphere>? {
        RustCore.ask(LookQuestion(look: look, phases: named(phases)), answering: Decisions<Sphere>.self)
    }

    // MARK: - What no theme changes

    /// The built-in theme, in the app's form, and the names, ranges and fields of every theme.
    public struct Constants<Theme: Decodable & Sendable>: Decodable, Sendable {
        public struct Material: Decodable, Sendable {
            public let title: String
            public let needsLiquidGlass: Bool
            /// What is drawn for it on this system, and with Reduce Transparency on.
            public let drawn: String
            public let drawnReducingTransparency: String
        }

        public struct Ranges: Decodable, Sendable {
            public let opacity: ClosedRange<Double>
            /// One full trip of a lamp or a mark, in seconds.
            public let cycle: ClosedRange<Double>
            public let haloCycle: ClosedRange<Double>
            public let swayDegrees: ClosedRange<Double>
            public let swayCycle: ClosedRange<Double>
            public let swellSeconds: ClosedRange<Double>
            public let swellScale: ClosedRange<Double>
            public let haloRadius: ClosedRange<Double>
            public let fraction: ClosedRange<Double>
        }

        /// One number the Timing page offers: its key in the file, its title, the range a file
        /// is held to and its unit, as the editor's vocabulary names it.
        public struct Field: Decodable, Sendable {
            public let key: String
            public let title: String
            public let range: ClosedRange<Double>
            public let unit: String
        }

        public struct Timing: Decodable, Sendable {
            public let widget: [Field]
            public let menuBar: [Field]
            public let dot: [Field]
        }

        public let standard: Theme
        /// The names a person reads, by the name in the file.
        public let roles: [String: String]
        public let modes: [String: String]
        public let motions: [String: String]
        public let materials: [String: Material]
        /// `disc`, `ring` or `pause`, by phase.
        public let lampShapes: [String: String]
        /// The phases whose lamp can stand for a state.
        public let statePhases: [String: [String]]
        /// The rhythm the menu bar's marks breathe at by default, in seconds.
        public let markCycle: Double
        public let ranges: Ranges
        public let timing: Timing
    }

    public static func constants<Theme: Decodable & Sendable>(
        systemHasLiquidGlass: Bool, theme: Theme.Type
    ) -> Constants<Theme> {
        RustCore.require(
            Envelope(rule: ConstantsRule(systemHasLiquidGlass: systemHasLiquidGlass)), answering: Constants<Theme>.self)
    }

    // MARK: - Changing a look

    /// One change of the theme editor's. Colours are spelled `#RRGGBB`, a role's with its alpha;
    /// a name the core does not know, or a number that is none, changes nothing.
    public struct Change: Encodable, Sendable {
        private let kind: String
        private var role: String?
        private var attention: String?
        private var source: String?
        private var phase: String?
        private var colour: String?
        private var color: String?
        private var motion: String?
        private var fadeTo: String?
        private var cycle: Double?
        private var value: Value?
        private var on: Bool?

        private enum Value: Encodable, Sendable {
            case name(String), number(Double)

            func encode(to encoder: any Encoder) throws {
                var container = encoder.singleValueContainer()
                switch self {
                case let .name(name): try container.encode(name)
                case let .number(number): try container.encode(number)
                }
            }
        }

        public static func role(_ role: String, colour: String) -> Change {
            Change(kind: "role", role: role, colour: colour)
        }

        public static func ownAccent(of attention: SessionAttention, colour: String) -> Change {
            Change(kind: "ownAccent", attention: attention.rawValue, colour: colour)
        }

        /// `source`: `own`, `mostSessions` or a phase. A phase of another state reads as `own`.
        public static func source(of attention: SessionAttention, _ source: String) -> Change {
            Change(kind: "source", attention: attention.rawValue, source: source)
        }

        /// Every state shown and the menu's lines take their lamps, or none does.
        public static func followsLamps(_ follows: Bool) -> Change {
            Change(kind: "followsLamps", on: follows)
        }

        public static func markMotion(
            of attention: SessionAttention, _ motion: String, fadeTo: String, cycle: Double
        ) -> Change {
            Change(
                kind: "markMotion", attention: attention.rawValue, motion: motion, fadeTo: fadeTo, cycle: cycle)
        }

        public static func menuColors(_ name: String) -> Change { Change(kind: "menuColors", value: .name(name)) }
        public static func menuMotion(_ name: String) -> Change { Change(kind: "menuMotion", value: .name(name)) }
        public static func material(_ name: String) -> Change { Change(kind: "material", value: .name(name)) }
        public static func opacity(_ opacity: Double) -> Change { Change(kind: "opacity", value: .number(opacity)) }
        public static func background(_ colour: String) -> Change { Change(kind: "background", colour: colour) }

        public static func lamp(
            of phase: SessionPhase, color: String, motion: String, fadeTo: String, cycle: Double
        ) -> Change {
            Change(
                kind: "lamp", phase: phase.rawValue, color: color, motion: motion, fadeTo: fadeTo, cycle: cycle)
        }

        public static let restoreLamps = Change(kind: "restoreLamps")
    }

    /// `look` with `change` made, each number in its range, or `nil` when the core cannot make it.
    public static func edited<Look: Codable>(_ look: Look, _ change: Change) -> Look? {
        RustCore.ask(Envelope(rule: Edit(look: look, change: change)), answering: Look.self)
    }

    /// The timing with every number held to the range the Timing page offers.
    public static func clamped<Timing: Codable>(_ timing: Timing) -> Timing? {
        RustCore.ask(Envelope(rule: TimingRule(rule: "timing", timing: timing)), answering: Timing.self)
    }

    // MARK: - Text and the icon

    /// What the widget's text is drawn for: the theme's background, or on glass the desktop
    /// behind it, which the text follows light and dark mode for. `drawnMaterial` is what the
    /// system draws for the look's material (`Constants.Material`).
    public static func textBackground<Look: Encodable>(
        of look: Look, dark: Bool, drawnMaterial: String
    ) -> Background? {
        RustCore.ask(
            Envelope(rule: TextBackground(look: look, dark: dark, drawnMaterial: drawnMaterial)),
            answering: Background.self)
    }

    /// How far each state's mark fades at the bottom of its breath, by state.
    public static func breathDepths<Timing: Encodable>(_ timing: Timing) -> [String: Double]? {
        RustCore.ask(
            Envelope(rule: TimingRule(rule: "breathDepths", timing: timing)), answering: [String: Double].self)
    }

    /// One state as the menu bar's icon draws it.
    public struct IconCell: Decodable, Equatable, Sendable {
        public let attention: String
        public let count: Int
        public let accent: String
        /// Zero for a mark that does not breathe.
        public let breathDepth: Double
        public let cycle: Double
        /// The colour the mark fades to and back from, when it moves that way instead.
        public let fadeTo: String?
    }

    /// A cell for each state of `shown`, in their order of importance.
    public static func iconCells<Look: Encodable, Timing: Encodable>(
        for counts: SessionAttentionCounts, showing shown: Set<SessionAttention>, look: Look,
        phases: [SessionPhase: Int], timing: Timing
    ) -> [IconCell]? {
        RustCore.ask(
            Envelope(
                rule: Icon(
                    counts: [counts.needsPerson, counts.working, counts.done, counts.quiet],
                    shown: SessionAttention.allCases.filter(shown.contains).map(\.rawValue), look: look,
                    phases: named(phases), timing: timing)),
            answering: [IconCell].self)
    }

    private static func named(_ phases: [SessionPhase: Int]) -> [String: Int] {
        Dictionary(uniqueKeysWithValues: phases.map { ($0.key.rawValue, $0.value) })
    }

    private struct LookQuestion<Look: Encodable>: Encodable {
        let op = "lookDecisions"
        let look: Look
        let phases: [String: Int]
    }

    private struct Envelope<Rule: Encodable>: Encodable {
        let op = "themeRule"
        let rule: Rule
    }

    private struct ConstantsRule: Encodable {
        let rule = "constants"
        let systemHasLiquidGlass: Bool
    }

    private struct Edit<Look: Encodable>: Encodable {
        let rule = "edit"
        let look: Look
        let change: Change
    }

    private struct TimingRule<Timing: Encodable>: Encodable {
        let rule: String
        let timing: Timing
    }

    private struct TextBackground<Look: Encodable>: Encodable {
        let rule = "textBackground"
        let look: Look
        let dark: Bool
        let drawnMaterial: String
    }

    private struct Icon<Look: Encodable, Timing: Encodable>: Encodable {
        let rule = "iconCells"
        let counts: [Int]
        let shown: [String]
        let look: Look
        let phases: [String: Int]
        let timing: Timing
    }
}
