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

    // Both initialisers fill every key, so these fallbacks are unreachable rather than
    // decisions — stated here because a dictionary cannot promise it in the type.
    func color(_ role: WidgetTheme.Role) -> NSColor { roles[role] ?? .gray }
    func accent(_ attention: SessionAttention) -> NSColor { accents[attention] ?? .gray }
    func ownAccent(_ attention: SessionAttention) -> NSColor { ownAccents[attention] ?? .gray }
    func source(_ attention: SessionAttention) -> WidgetTheme.ColourSource { sources[attention] ?? .own }
    func mark(_ attention: SessionAttention) -> LampStyle {
        marks[attention] ?? LampStyle(color: .gray, motion: .steady)
    }
    func menuMark(_ phase: SessionPhase) -> LampStyle { menuMarks[phase] ?? phase.defaultLampStyle }

    /// What `look` decides for `phases`. The core's answer, or the app's own rules for the
    /// whole look when the core has none — never a mix, which would draw two rules at once.
    static func of(_ look: WidgetTheme.Look, phases: [SessionPhase: Int]) -> LookDecisions {
        // A number that is not a number is never equal to itself, so such a look would miss the
        // memory every time and push the looks on screen out of it.
        if usesSwiftRules || !look.numbers.allSatisfy(\.isFinite) {
            return LookDecisions(rules: SwiftLookRules(look: look), phases: phases)
        }
        return cache.answer(look, phases) {
            core(look, phases: phases) ?? LookDecisions(rules: SwiftLookRules(look: look), phases: phases)
        }
    }

    /// The core's answer, or `nil` when it has none or gives one the app cannot draw.
    ///
    /// A number that is not finite cannot be asked about: JSON has no spelling for it. No file
    /// holds one — `JSONDecoder` refuses `1e999` — so only a look built in code gets here with
    /// one, and the app's own rules hold it to its range.
    static func core(_ look: WidgetTheme.Look, phases: [SessionPhase: Int]) -> LookDecisions? {
        guard look.numbers.allSatisfy(\.isFinite) else {
            return nil
        }
        return ThemeCore.decisions(of: look, phases: phases, sphere: WidgetTheme.Sphere.self).flatMap(
            LookDecisions.init(core:))
    }

    /// Set while the app's own rules are to answer instead of the core: what the theme
    /// fixtures record and what the core is compared with.
    @TaskLocal static var usesSwiftRules = false

    private static let cache = Cache()

    private init?(core answer: ThemeCore.Decisions<WidgetTheme.Sphere>) {
        func colour(_ spelling: String?) -> NSColor? { spelling.flatMap(NSColor.init(hex:)) }
        func style(_ style: ThemeCore.Style?) -> LampStyle? {
            guard let style, let color = colour(style.color), let fadeTo = colour(style.fadeTo),
                let motion = SessionLampAppearance.Motion(rawValue: style.motion)
            else { return nil }
            return LampStyle(color: color, motion: motion, gradientColor: fadeTo, animationCycle: style.cycle)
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
        guard let lamps = each(phases, { style(answer.lamps[$0.rawValue]) }),
            let roles = each(WidgetTheme.Role.allCases, { colour(answer.roles[$0.rawValue]) }),
            let ownAccents = each(attentions, { colour(answer.ownAccents[$0.rawValue]) }),
            let sources = each(
                attentions,
                { attention in
                    answer.sources[attention.rawValue].flatMap { name -> WidgetTheme.ColourSource? in
                        switch name {
                        case "own": .own
                        case WidgetTheme.ColourSource.mostSessionsName: .mostSessions
                        default: SessionPhase(rawValue: name).map { .lamp($0) }
                        }
                    }
                }),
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
            lampScheme: LampScheme(styles: lamps), roles: roles, ownAccents: ownAccents, sources: sources,
            lampFor: lampFor, accents: accents, marks: marks, menuMarks: menuMarks,
            followsLamps: answer.followsLamps, dependsOnSessionPhases: answer.dependsOnSessionPhases,
            menuColors: menuColors, menuMotion: menuMotion, material: material, opacity: CGFloat(answer.opacity),
            sphere: answer.sphere)
    }

    init(rules: SwiftLookRules, phases: [SessionPhase: Int]) {
        let attentions = SessionAttention.allCases
        func each<Key: Hashable, Value>(_ keys: [Key], _ value: (Key) -> Value) -> [Key: Value] {
            Dictionary(uniqueKeysWithValues: keys.map { ($0, value($0)) })
        }
        self.init(
            lampScheme: rules.lampScheme,
            roles: each(WidgetTheme.Role.allCases, rules.color),
            ownAccents: each(attentions, rules.ownAccent),
            sources: each(attentions, rules.colourSource),
            lampFor: each(attentions) { rules.lamp(for: $0, phases: phases) }.compactMapValues { $0 },
            accents: each(attentions) { rules.accent(for: $0, phases: phases) },
            marks: each(attentions) { rules.markStyle(for: $0, phases: phases) },
            menuMarks: each(SessionPhase.allCases) { rules.menuMarkStyle(for: $0, phases: phases) },
            followsLamps: rules.followsLamps, dependsOnSessionPhases: rules.dependsOnSessionPhases,
            menuColors: rules.menuColors, menuMotion: rules.menuMotion, material: rules.widgetMaterial,
            opacity: rules.widgetOpacity, sphere: rules.sphereMotion)
    }

    private init(
        lampScheme: LampScheme, roles: [WidgetTheme.Role: NSColor], ownAccents: [SessionAttention: NSColor],
        sources: [SessionAttention: WidgetTheme.ColourSource], lampFor: [SessionAttention: SessionPhase],
        accents: [SessionAttention: NSColor], marks: [SessionAttention: LampStyle],
        menuMarks: [SessionPhase: LampStyle], followsLamps: Bool, dependsOnSessionPhases: Bool,
        menuColors: WidgetTheme.MenuColors, menuMotion: WidgetTheme.MenuMotion, material: WidgetMaterial,
        opacity: CGFloat, sphere: WidgetTheme.Sphere
    ) {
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

/// The app's own rules for a look, as they were before the core took them: the answer when the
/// core has none, and what the theme fixtures record (`Fixtures/Themes`).
struct SwiftLookRules {
    let look: WidgetTheme.Look

    func color(_ role: WidgetTheme.Role) -> NSColor {
        look.colors[role.rawValue].flatMap(NSColor.init(hex:))
            ?? WidgetTheme.colors[role.rawValue].flatMap(NSColor.init(hex:)) ?? .gray
    }

    /// The state's colour as it is drawn: its lamp's when it follows one, its own otherwise.
    func accent(for attention: SessionAttention, phases: [SessionPhase: Int]) -> NSColor {
        if let phase = lamp(for: attention, phases: phases) {
            return lampScheme.style(for: phase).color
        }
        return ownAccent(for: attention)
    }

    func ownAccent(for attention: SessionAttention) -> NSColor {
        look.attention[attention.rawValue].flatMap(NSColor.init(hex:))
            ?? WidgetTheme.attention[attention.rawValue].flatMap(NSColor.init(hex:)) ?? .gray
    }

    func colourSource(for attention: SessionAttention) -> WidgetTheme.ColourSource {
        let stored = look.attentionLamps[attention.rawValue]
        if stored == WidgetTheme.ColourSource.mostSessionsName, !attention.phases.isEmpty {
            return .mostSessions
        }
        guard let phase = stored.flatMap(SessionPhase.init(rawValue:)), phase.attention == attention else {
            return .own
        }
        return .lamp(phase)
    }

    /// For `mostSessions`, the phase most of the state's sessions are in. A tie goes to the
    /// state's lead phase, then to the phases in their order, and a state with no sessions
    /// takes its lead phase — it shows nowhere then, but its colour in the editor has to be one.
    func lamp(for attention: SessionAttention, phases: [SessionPhase: Int]) -> SessionPhase? {
        switch colourSource(for: attention) {
        case .own:
            return nil
        case let .lamp(phase):
            return phase
        case .mostSessions:
            let lead = attention.leadPhase
            let ranked = attention.phases.sorted { phases[$0, default: 0] > phases[$1, default: 0] }
            guard let top = ranked.first else { return lead }
            let topCount = phases[top, default: 0]
            if let lead, phases[lead, default: 0] == topCount {
                return lead
            }
            return top
        }
    }

    var followsLamps: Bool {
        SessionAttention.counted.allSatisfy { colourSource(for: $0) != .own } && menuColors == .lamp
    }

    var dependsOnSessionPhases: Bool {
        SessionAttention.counted.contains { colourSource(for: $0) == .mostSessions }
    }

    func markStyle(for attention: SessionAttention, phases: [SessionPhase: Int]) -> LampStyle {
        let stored =
            look.attentionMotion[attention.rawValue] ?? WidgetTheme.attentionMotion[attention.rawValue]
        return LampStyle(
            color: accent(for: attention, phases: phases),
            motion: stored.flatMap { SessionLampAppearance.Motion(rawValue: $0.motion) } ?? .steady,
            gradientColor: stored.flatMap { NSColor(hex: $0.fadeTo) } ?? NSColor(sRGB: "#FFFFFF"),
            animationCycle: (stored?.cycle ?? WidgetTheme.markCycle).clamped(
                to: LampStyle.animationCycleRange, or: WidgetTheme.markCycle)
        )
    }

    var menuColors: WidgetTheme.MenuColors {
        WidgetTheme.MenuColors(rawValue: look.menu.colors) ?? .state
    }

    var menuMotion: WidgetTheme.MenuMotion {
        WidgetTheme.MenuMotion(rawValue: look.menu.motion) ?? .none
    }

    func menuMarkStyle(for phase: SessionPhase, phases: [SessionPhase: Int]) -> LampStyle {
        let lamp = lampScheme.style(for: phase)
        let state = markStyle(for: phase.attention, phases: phases)
        var style = state
        style.color = menuColors == .lamp ? lamp.color : state.color
        switch menuMotion {
        case .none:
            style.motion = .steady
        case .state:
            break
        case .lamp:
            style.motion = lamp.motion
            style.gradientColor = lamp.gradientColor
            style.animationCycle = lamp.animationCycle
        }
        return style
    }

    var widgetMaterial: WidgetMaterial {
        WidgetMaterial(rawValue: look.material) ?? .glass
    }

    var widgetOpacity: CGFloat {
        CGFloat(look.opacity.clamped(to: WidgetTheme.opacityRange, or: WidgetTheme.defaultOpacity))
    }

    var sphereMotion: WidgetTheme.Sphere {
        look.sphere.clamped
    }

    var lampScheme: LampScheme {
        var styles: [SessionPhase: LampStyle] = [:]
        for phase in SessionPhase.allCases {
            let fallback = phase.defaultLampStyle
            guard let lamp = look.lamps[phase.rawValue] else {
                continue
            }
            styles[phase] = LampStyle(
                color: NSColor(hex: lamp.color) ?? fallback.color,
                motion: SessionLampAppearance.Motion(rawValue: lamp.motion) ?? fallback.motion,
                gradientColor: NSColor(hex: lamp.fadeTo) ?? fallback.gradientColor,
                animationCycle: lamp.cycle.clamped(to: LampStyle.animationCycleRange, or: fallback.animationCycle)
            )
        }
        return LampScheme(styles: styles)
    }
}
