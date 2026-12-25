import AgentWatchCore
import AppKit

/// One phase's lamp, including the colour endpoints and animation period.
struct LampStyle: Equatable {
    var color: NSColor
    var motion: SessionLampAppearance.Motion
    var gradientColor: NSColor
    /// A full dim/bright or colour round trip, in seconds.
    var animationCycle: TimeInterval
}

extension SessionPhase {
    /// The lamp this phase gets when nobody has chosen anything: the built-in theme's.
    var defaultLampStyle: LampStyle {
        guard let style = LampScheme.builtIn[self] else {
            fatalError("The core's built-in theme has no lamp for \(rawValue)")
        }
        return style
    }
}

/// The lamp, phase by phase, as it is going to be drawn.
///
/// Complete by construction: every phase has a colour and a motion, and anything the stored
/// file does not say is filled from `defaultLampStyle` on the way in. That is what makes
/// "every field is written" true by type rather than by discipline — there is no half-set
/// phase to reason about, and no optional to answer for at the drawing end.
///
/// Colours, motion and fade period. The shape — disc, ring or pause — and the wording
/// in the hover card stay the app's.
struct LampScheme: Equatable {
    private var styles: [SessionPhase: LampStyle]

    fileprivate static let builtIn = LookDecisions.styles(WidgetTheme.standard.dark.lamps)

    /// - Parameter styles: what the file said. Phases it did not mention take the default.
    init(styles: [SessionPhase: LampStyle] = [:]) {
        self.styles = Dictionary(
            uniqueKeysWithValues: SessionPhase.allCases.map { phase in
                (phase, styles[phase] ?? phase.defaultLampStyle)
            }
        )
    }

    func style(for phase: SessionPhase) -> LampStyle {
        // The initialiser fills every phase, so the fallback is unreachable rather than a
        // decision — stated here because a dictionary cannot promise it in the type.
        styles[phase] ?? phase.defaultLampStyle
    }

    mutating func setColor(_ color: NSColor, for phase: SessionPhase) {
        styles[phase]?.color = color
    }
}
