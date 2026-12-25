import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// Everything a theme's look decides for one count of sessions by phase, as the app draws it:
/// asked of the core (`ThemeCore.decisions`, step 3.4 of the Windows plan) and kept for the look
/// and the counts it was asked about.
///
/// A look is asked at every drawing, by whoever holds one — the theme in use, the editor's copy,
/// a preview — so the answers are kept by the look's value rather than dropped on a theme
/// change: a look changed in place is a new key, never a stale answer.
struct LookDecisions {
    /// Text on one kind of background, and the mark of a session the app is not sure about.
    struct TextColours {
        let text: NSColor
        let secondary: NSColor
        let warning: NSColor
    }

    let background: WidgetBackground
    let textOnLight: TextColours
    let textOnDark: TextColours
    let lampScheme: LampScheme
    private let roles: [WidgetTheme.Role: NSColor]
    private let ownAccents: [SessionAttention: NSColor]
    private let sources: [SessionAttention: WidgetTheme.ColourSource]
    /// A state missing here takes its own colour.
    let lampFor: [SessionAttention: SessionPhase]
    private let accents: [SessionAttention: NSColor]
    private let marks: [SessionAttention: LampStyle]
    private let menuMarks: [SessionPhase: LampStyle]
    let followsLamps: Bool
    let dependsOnSessionPhases: Bool
    let menuColors: WidgetTheme.MenuColors
    let menuMotion: WidgetTheme.MenuMotion
    let material: WidgetMaterial
    let opacity: CGFloat
    let sphere: WidgetTheme.Sphere

    // The core's answer fills every key, so these fallbacks are unreachable rather than
    // decisions — stated here because a dictionary cannot promise it in the type.
    func color(_ role: WidgetTheme.Role) -> NSColor { roles[role] ?? .gray }
    func accent(_ attention: SessionAttention) -> NSColor { accents[attention] ?? .gray }
    func ownAccent(_ attention: SessionAttention) -> NSColor { ownAccents[attention] ?? .gray }
    func source(_ attention: SessionAttention) -> WidgetTheme.ColourSource { sources[attention] ?? .own }
    func mark(_ attention: SessionAttention) -> LampStyle {
        marks[attention] ?? LampStyle(color: .gray, motion: .steady, gradientColor: .gray, animationCycle: 1)
    }
    func menuMark(_ phase: SessionPhase) -> LampStyle { menuMarks[phase] ?? phase.defaultLampStyle }

    /// What `look` decides for `phases`. A look the core has no answer for is drawn as the
    /// built-in one: these are asked at every drawing, and the rows have to stay visible.
    static func of(_ look: WidgetTheme.Look, phases: [SessionPhase: Int]) -> LookDecisions {
        // JSON has no spelling for a number that is not finite. Neither a file nor a control of
        // the editor gives one, so only a look built in code gets here with it.
        guard look.numbers.allSatisfy(\.isFinite) else {
            return builtIn
        }
        return cache.answer(look, phases) { core(look, phases: phases) ?? builtIn }
    }

    /// The core's answer, or `nil` when it has none or gives one the app cannot draw.
    static func core(_ look: WidgetTheme.Look, phases: [SessionPhase: Int]) -> LookDecisions? {
        ThemeCore.decisions(of: look, phases: phases, sphere: WidgetTheme.Sphere.self).flatMap(
            LookDecisions.init(core:))
    }

    /// The built-in theme's decisions, the same for light and dark: its two looks differ only in
    /// the background, which is not among them. The app stops if the core cannot say what its own
    /// built-in look decides (ADR-0071).
    private static let builtIn: LookDecisions = {
        guard let decisions = core(WidgetTheme.standard.dark, phases: [:]) else {
            fatalError("The core has no answer to the built-in look")
        }
        return decisions
    }()

    private static let cache = Cache()

    private init?(core answer: ThemeCore.Decisions<WidgetTheme.Sphere>) {
        func colour(_ spelling: String?) -> NSColor? { spelling.flatMap(NSColor.init(hex:)) }
        func style(_ style: ThemeCore.Style?) -> LampStyle? {
            style.flatMap {
                LampStyle(color: $0.color, motion: $0.motion, fadeTo: $0.fadeTo, cycle: $0.cycle)
            }
        }
        func text(_ colours: ThemeCore.TextColours) -> TextColours? {
            guard let text = colour(colours.text), let secondary = colour(colours.secondary),
                let warning = colour(colours.warning)
            else { return nil }
            return TextColours(text: text, secondary: secondary, warning: warning)
        }
        func each<Key: Hashable, Value>(_ keys: [Key], _ value: (Key) -> Value?) -> [Key: Value]? {
            var values: [Key: Value] = [:]
            for key in keys {
                guard let found = value(key) else { return nil }
                values[key] = found
            }
            return values
        }
        let attentions = SessionAttention.allCases
        let phases = SessionPhase.allCases
        guard let background = WidgetBackground(answer.background),
            let textOnLight = text(answer.textOnLight), let textOnDark = text(answer.textOnDark),
            let lamps = each(phases, { style(answer.lamps[$0.rawValue]) }),
            let roles = each(WidgetTheme.Role.allCases, { colour(answer.roles[$0.rawValue]) }),
            let ownAccents = each(attentions, { colour(answer.ownAccents[$0.rawValue]) }),
            let sources = each(
                attentions,
                { answer.sources[$0.rawValue].flatMap(WidgetTheme.ColourSource.init(spelling:)) }),
            let accents = each(attentions, { colour(answer.accents[$0.rawValue]) }),
            let marks = each(attentions, { style(answer.marks[$0.rawValue]) }),
            let menuMarks = each(phases, { style(answer.menuMarks[$0.rawValue]) }),
            let menuColors = WidgetTheme.MenuColors(rawValue: answer.menuColors),
            let menuMotion = WidgetTheme.MenuMotion(rawValue: answer.menuMotion),
            let material = WidgetMaterial(rawValue: answer.material)
        else { return nil }
        var lampFor: [SessionAttention: SessionPhase] = [:]
        for attention in attentions {
            guard let named = answer.lampFor[attention.rawValue] else { return nil }
            if let name = named {
                guard let phase = SessionPhase(rawValue: name) else { return nil }
                lampFor[attention] = phase
            }
        }
        self.init(
            background: background, textOnLight: textOnLight, textOnDark: textOnDark,
            lampScheme: LampScheme(styles: lamps), roles: roles, ownAccents: ownAccents, sources: sources,
            lampFor: lampFor, accents: accents, marks: marks, menuMarks: menuMarks,
            followsLamps: answer.followsLamps, dependsOnSessionPhases: answer.dependsOnSessionPhases,
            menuColors: menuColors, menuMotion: menuMotion, material: material, opacity: CGFloat(answer.opacity),
            sphere: answer.sphere)
    }

    private init(
        background: WidgetBackground, textOnLight: TextColours, textOnDark: TextColours, lampScheme: LampScheme,
        roles: [WidgetTheme.Role: NSColor], ownAccents: [SessionAttention: NSColor],
        sources: [SessionAttention: WidgetTheme.ColourSource], lampFor: [SessionAttention: SessionPhase],
        accents: [SessionAttention: NSColor], marks: [SessionAttention: LampStyle],
        menuMarks: [SessionPhase: LampStyle], followsLamps: Bool, dependsOnSessionPhases: Bool,
        menuColors: WidgetTheme.MenuColors, menuMotion: WidgetTheme.MenuMotion, material: WidgetMaterial,
        opacity: CGFloat, sphere: WidgetTheme.Sphere
    ) {
        self.background = background
        self.textOnLight = textOnLight
        self.textOnDark = textOnDark
        self.lampScheme = lampScheme
        self.roles = roles
        self.ownAccents = ownAccents
        self.sources = sources
        self.lampFor = lampFor
        self.accents = accents
        self.marks = marks
        self.menuMarks = menuMarks
        self.followsLamps = followsLamps
        self.dependsOnSessionPhases = dependsOnSessionPhases
        self.menuColors = menuColors
        self.menuMotion = menuMotion
        self.material = material
        self.opacity = opacity
        self.sphere = sphere
    }

    /// The lamps of a look built in the core, by phase.
    static func styles(_ lamps: [String: WidgetTheme.Lamp]) -> [SessionPhase: LampStyle] {
        lamps.reduce(into: [:]) { styles, lamp in
            guard let phase = SessionPhase(rawValue: lamp.key) else { return }
            styles[phase] = LampStyle(
                color: lamp.value.color, motion: lamp.value.motion, fadeTo: lamp.value.fadeTo, cycle: lamp.value.cycle)
        }
    }

    /// The answers for the last few looks, newest first. A look whose colours do not follow the
    /// sessions' phases is answered once for any counts; one whose colours do, once per count.
    private final class Cache: @unchecked Sendable {
        private struct Entry {
            let look: WidgetTheme.Look
            var byPhases: [[SessionPhase: Int]: LookDecisions]
        }

        /// The theme in use in both modes, the editor's copy and the previews beside it.
        private static let looks = 8
        /// The counts a look that follows them is asked about between two changes of the look.
        private static let counts = 32

        /// Recursive, so that a rule which asks about a look while the core answers another waits
        /// for nothing rather than for itself.
        private let lock = NSRecursiveLock()
        private var entries: [Entry] = []

        /// The answer kept for `look` and `phases`, or the one `asking` gives, kept. The lock is
        /// held while the core answers, which takes a fraction of a millisecond.
        func answer(
            _ look: WidgetTheme.Look, _ phases: [SessionPhase: Int], asking: () -> LookDecisions
        ) -> LookDecisions {
            lock.lock()
            defer { lock.unlock() }
            var entry =
                entries.firstIndex { $0.look == look }.map { entries.remove(at: $0) }
                ?? Entry(look: look, byPhases: [:])
            defer {
                entries.removeAll { $0.look == look }
                entries.insert(entry, at: 0)
                if entries.count > Self.looks {
                    entries.removeLast()
                }
            }
            if let any = entry.byPhases.values.first, !any.dependsOnSessionPhases {
                return any
            }
            if let found = entry.byPhases[phases] {
                return found
            }
            if entry.byPhases.count >= Self.counts {
                entry.byPhases.removeAll()
            }
            let answer = asking()
            entry.byPhases[phases] = answer
            return answer
        }
    }
}

extension WidgetTheme.Look {
    /// Every number the look holds.
    fileprivate var numbers: [Double] {
        let sphere = self.sphere
        return [opacity] + lamps.values.map(\.cycle) + attentionMotion.values.map(\.cycle) + [
            sphere.haloCycle, sphere.swayDegrees, sphere.swayCycle, sphere.swellSeconds, sphere.swellScale,
            sphere.haloRadius, sphere.haloOpacity, sphere.haloBreathLow, sphere.haloBreathHigh,
        ]
    }
}

extension LampStyle {
    /// From the core's spelling; `nil` for what it never answers.
    fileprivate init?(color: String, motion: String, fadeTo: String, cycle: Double) {
        guard let color = NSColor(hex: color), let fadeTo = NSColor(hex: fadeTo),
            let motion = SessionLampAppearance.Motion(rawValue: motion)
        else { return nil }
        self.init(color: color, motion: motion, gradientColor: fadeTo, animationCycle: cycle)
    }
}
