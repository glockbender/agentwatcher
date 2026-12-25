import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The theme on screen, for the drawings that are not handed one — the menu bar's marks, the
/// menu's, the widget's counters, timers and outline — and the phases the sessions are in,
/// which a state that borrows a lamp depends on. Set by the app delegate whenever the theme,
/// the system's appearance or the sessions change; read where everything is drawn. `timing`
/// is the theme's, clamped, the same in either mode.
@MainActor
enum ThemeInUse {
    static var look = WidgetTheme.standard.dark
    static var phases: [SessionPhase: Int] = [:]
    static var timing = WidgetTheme.standard.timing {
        didSet { depths = nil }
    }

    /// Asked once for a timing: the menu's marks ask at every frame they move.
    private static var depths: [String: Double]?

    /// How far this state's mark fades at the bottom of its breath: the core's
    /// (`breath_depth`). It holds still without an answer.
    static func breathDepth(of attention: SessionAttention) -> CGFloat {
        let known = depths ?? ThemeCore.breathDepths(["menuBar": timing.menuBar]) ?? [:]
        depths = known
        return CGFloat(known[attention.rawValue] ?? 0)
    }
}
