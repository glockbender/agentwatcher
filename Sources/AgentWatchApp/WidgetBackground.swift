import AgentWatchCoreBridge
import AppKit

/// What the widget's text and controls are drawn for: a colour, and whether text on it is dark.
struct WidgetBackground: Hashable {
    let color: NSColor
    /// Whether the text on it is dark: the one of the two text colours that stands out from it
    /// more, by WCAG contrast. The core's (`wants_dark_text`).
    let isLight: Bool

    init(color: NSColor, isLight: Bool) {
        self.color = color
        self.isLight = isLight
    }

    /// `nil` for a spelling that is no colour, which the core never answers.
    init?(_ answer: ThemeCore.Background) {
        guard let color = NSColor(hex: answer.colour) else {
            return nil
        }
        self.init(color: color, isLight: answer.darkText)
    }

    @MainActor var foregroundColor: NSColor {
        ThemeInUse.look.textColours(onLight: isLight).text
    }

    /// The appearance AppKit is to draw controls on this background in — the bezel of a row's
    /// `×`, which takes the system's own colours rather than these. Left to inherit the Mac's,
    /// a dark widget under the light appearance drew a near-black `×` on a dark bezel.
    var controlAppearance: NSAppearance? {
        NSAppearance(named: isLight ? .aqua : .darkAqua)
    }

    /// The wash under a hovered row. Faint on purpose: it answers "which row am I on"
    /// without competing with the lamp for attention.
    @MainActor var hoverColor: NSColor {
        let timing = ThemeInUse.timing.widget
        return foregroundColor.withAlphaComponent(isLight ? timing.hoverWashLight : timing.hoverWashDark)
    }

    @MainActor var secondaryForegroundColor: NSColor {
        ThemeInUse.look.textColours(onLight: isLight).secondary
    }

    /// The marker for a session the app has stopped being sure about.
    ///
    /// Amber rather than red: nothing has failed in the session itself, and a red row would
    /// send a person looking at the agent instead of at the monitoring. Its shape is a
    /// triangle beside the lamp's disc, so the colour is not carrying the meaning alone —
    /// which matters here more than anywhere, because `systemYellow` is invisible on a light
    /// background.
    @MainActor var warningColor: NSColor {
        ThemeInUse.look.textColours(onLight: isLight).warning
    }
}

/// What the widget's panel is made of.
enum WidgetMaterial: String, CaseIterable {
    /// Liquid Glass carrying the chosen colour. The default where the system has it.
    case glass
    /// Liquid Glass that lets more of the desktop through, for a quiet wallpaper.
    case clearGlass
    /// The frosted material every macOS before 26 has.
    case frosted
    /// The chosen colour and nothing behind it, for a busy wallpaper.
    case solid

    /// The core's word on it: its name, whether it is glass and what this system draws for it.
    private var facts: ThemeCore.Constants<WidgetTheme>.Material {
        guard let facts = WidgetTheme.constants.materials[rawValue] else {
            fatalError("The core says nothing about the material \(rawValue)")
        }
        return facts
    }

    var name: String { facts.title }
    var needsLiquidGlass: Bool { facts.needsLiquidGlass }

    /// The system, and the build: one made with an SDK older than macOS 26 draws no glass
    /// anywhere (`makeGlass`), and settings that offered it would promise what it cannot draw.
    static var systemHasLiquidGlass: Bool {
        #if compiler(>=6.2)
            if #available(macOS 26.0, *) { true } else { false }
        #else
            false
        #endif
    }

    /// What is drawn: glass asked for on a system without it is frosted, and everything is solid
    /// when the person has asked the system to reduce transparency. The text is drawn for this,
    /// not for the material that was chosen: on a solid colour, text for glass may not be readable.
    @MainActor var drawn: WidgetMaterial {
        drawn(reducesTransparency: NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency)
    }

    func drawn(reducesTransparency: Bool) -> WidgetMaterial {
        WidgetMaterial(rawValue: reducesTransparency ? facts.drawnReducingTransparency : facts.drawn) ?? .solid
    }
}

extension WidgetTheme.Look {
    /// What the widget's text is drawn for. On glass the desktop, not the theme's colour, is
    /// behind the text, so the text follows light and dark mode as the Dock's labels do.
    /// - Parameter drawn: the material on the screen; a test names it, since this Mac's own answer
    ///   depends on Reduce Transparency.
    @MainActor func textBackground(dark: Bool, drawn: WidgetMaterial? = nil) -> WidgetBackground {
        TextBackgrounds.of(self, dark: dark, drawn: drawn ?? widgetMaterial.drawn)
    }
}

/// The last answer about the text's background: the order example asks at every step.
@MainActor
private enum TextBackgrounds {
    private struct Question: Equatable {
        let look: WidgetTheme.Look
        let dark: Bool
        let drawn: WidgetMaterial
    }

    private static var last: (question: Question, answer: WidgetBackground)?

    /// The theme's own background when the core has no answer.
    static func of(_ look: WidgetTheme.Look, dark: Bool, drawn: WidgetMaterial) -> WidgetBackground {
        let question = Question(look: look, dark: dark, drawn: drawn)
        if let last, last.question == question {
            return last.answer
        }
        let answer =
            ThemeCore.textBackground(of: look, dark: dark, drawnMaterial: drawn.rawValue)
            .flatMap(WidgetBackground.init) ?? look.widgetBackground
        last = (question, answer)
        return answer
    }
}
