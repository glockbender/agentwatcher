import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

@testable import AgentWatchApp

// Short spellings the tests build themes with. The app has no use for them: it takes every colour,
// lamp and background from the core.

extension NSColor {
    /// A fixed colour from its `#RRGGBB` spelling.
    convenience init(sRGB hex: String) {
        guard let color = NSColor(hex: hex) else {
            preconditionFailure("not a colour: \(hex)")
        }
        self.init(
            srgbRed: color.redComponent, green: color.greenComponent, blue: color.blueComponent, alpha: 1)
    }
}

extension LampStyle {
    /// A lamp that fades to white, over 2.8 seconds unless told otherwise.
    init(color: NSColor, motion: SessionLampAppearance.Motion, animationCycle: TimeInterval = 2.8) {
        self.init(color: color, motion: motion, gradientColor: .white, animationCycle: animationCycle)
    }
}

extension WidgetBackground {
    /// What a theme with this background draws the text for on a solid panel.
    static func of(_ spelling: String) -> WidgetBackground {
        var look = WidgetTheme.standard.dark
        look.background = spelling
        return look.widgetBackground
    }

    static let defaultBackground = WidgetTheme.standard.dark.widgetBackground
    /// The built-in theme's two neutral backgrounds: what the text on glass is drawn for in dark
    /// and in light mode.
    static let graphite = of(WidgetTheme.standard.dark.colors["glassDark"] ?? "")
    static let pearl = of(WidgetTheme.standard.dark.colors["glassLight"] ?? "")
}

extension SessionLamp {
    /// The lamp as the app draws it when nothing has been changed.
    static func builtIn(for snapshot: SessionSnapshot) -> SessionLampAppearance {
        appearance(for: snapshot, scheme: LampScheme())
    }
}

extension ThemeStore {
    /// A theme file as the folder reads it, under the name it gets on an empty shelf.
    static func decode(_ data: Data) throws -> WidgetTheme {
        guard
            let answer = ThemeStoreCore.imported(data, shelf: [ThemeStoreCore.Shelved<WidgetTheme>]())
        else { throw Problem.unanswered }
        guard let theme = answer.theme else {
            throw Problem.refused(answer.sentence ?? "")
        }
        return theme
    }
}
