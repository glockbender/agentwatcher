import AgentWatchCore
import Foundation

/// What a theme's look decides, asked of the core (`theme_look`). The look goes over as the
/// theme file writes it — the app's own `Codable` form — and every colour comes back as
/// `#RRGGBB`, with `AA` after it when not opaque.
public enum ThemeCore {
    /// A lamp or a mark: its colour, how it moves, the colour a `gradient` goes to and one full
    /// round trip in seconds.
    public struct Style: Decodable, Equatable, Sendable {
        public let color: String
        public let motion: String
        public let fadeTo: String
        public let cycle: Double
    }

    /// Everything a look decides for one count of sessions by phase. `Sphere` is the app's form
    /// of the sphere's movements, each number already held to its range.
    public struct Decisions<Sphere: Decodable & Sendable>: Decodable, Sendable {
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
        RustCore.ask(
            LookQuestion(
                look: look, phases: Dictionary(uniqueKeysWithValues: phases.map { ($0.key.rawValue, $0.value) })),
            answering: Decisions<Sphere>.self)
    }

    private struct LookQuestion<Look: Encodable>: Encodable {
        let op = "lookDecisions"
        let look: Look
        let phases: [String: Int]
    }
}
