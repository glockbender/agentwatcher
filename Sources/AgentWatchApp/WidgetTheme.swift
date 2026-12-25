import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// Every colour and animation the widget, the menu bar and the menu are drawn with, for light
/// and for dark.
///
/// One file per theme in the `Themes` folder, so a theme can be shared, edited by hand, or
/// written by somebody else. The core reads the file (`theme`): what it leaves out is the
/// built-in theme's, in the same mode, and a value of the wrong kind makes it unreadable, which
/// the settings window says, with which file and why (ADR-0017). Here a theme is only held, whole.
struct WidgetTheme: Codable, Equatable, Sendable {
    var name: String
    var light: Look
    var dark: Look
    var timing: Timing

    struct Look: Codable, Equatable {
        /// `#RRGGBB`.
        var background: String
        /// What the widget's panel is made of, as `WidgetMaterial` spells it.
        var material: String
        /// How much of the panel's colour is drawn, within `WidgetTheme.ranges.opacity`.
        var opacity: Double
        /// By phase, as `SessionPhase` spells it.
        var lamps: [String: Lamp]
        /// Each state's own colour, by state as `SessionAttention` spells it: the menu bar's
        /// marks, the menu's, and the widget's counter of hidden sessions that need you.
        var attention: [String: String]
        /// A state that takes its colour from a lamp instead: state → phase, or
        /// `mostSessions` for the lamp of the phase most of its sessions are in at the moment.
        /// Only a phase of that state counts (`SessionPhase.attention`); anything else leaves
        /// the state its own colour.
        var attentionLamps: [String: String]
        /// How each state's mark moves, in the menu bar's grid and in the menu.
        var attentionMotion: [String: Motion]
        /// The widget's other marks, by `WidgetTheme.Role`.
        var colors: [String: String]
        var menu: Menu
        var sphere: Sphere
    }

    struct Lamp: Codable, Equatable {
        var color: String
        var motion: String
        var fadeTo: String
        var cycle: Double
    }

    /// A mark's movement, the way a lamp's is described: `steady`, `dim` or `gradient`, the
    /// colour a `gradient` goes to, and one full round trip in seconds.
    struct Motion: Codable, Equatable {
        var motion: String
        var fadeTo: String
        var cycle: Double
    }

    /// What colours the menu's session lines and how they move.
    struct Menu: Codable, Equatable {
        /// `state`: the colour of the line's state, as in the menu bar. `lamp`: the line's own
        /// session's lamp, as in its row in the widget.
        var colors: String
        /// `none`, `state` for the state's movement, or `lamp` for the session's lamp's.
        var motion: String
    }

    enum MenuColors: String, CaseIterable {
        case state, lamp
    }

    enum MenuMotion: String, CaseIterable {
        case none, state, lamp
    }

    /// The sphere's own movements. Nothing in a lamp maps onto a ball of blended colours, so
    /// they are the sphere's alone; the defaults are the ones ADR-0015 records.
    struct Sphere: Codable, Equatable {
        /// A halo in the colour of the most important state the sphere holds.
        var halo: Bool
        /// Whether the halo breathes while a session needs you, and over how long.
        var haloBreathes: Bool
        var haloCycle: Double
        /// The colours swaying under the light while anything works or needs you.
        var sway: Bool
        var swayDegrees: Double
        var swayCycle: Double
        /// One swell when a count changes, and how much larger it gets.
        var swell: Bool
        var swellSeconds: Double
        var swellScale: Double
        /// The halo's size and strength, and how far it breathes.
        var haloRadius: Double
        var haloOpacity: Double
        var haloBreathLow: Double
        var haloBreathHigh: Double
    }

    enum Role: String, CaseIterable {
        /// A timer on a session that has gone quiet, and one that has been silent too long.
        case timerQuiet, timerStale
        /// The outline that flashes when the widget is shown.
        case highlight
        /// Text on a light background; secondary text on a light and on a dark one.
        case ink, inkSecondaryOnLight, inkSecondaryOnDark
        /// The mark on a session the app is no longer sure about, on a light and a dark background.
        case warningOnLight, warningOnDark
        /// What text on glass is drawn for, in light and in dark mode.
        case glassLight, glassDark

        var name: String { WidgetTheme.constants.roles[rawValue] ?? rawValue }
    }

    /// Where a state's colour comes from.
    enum ColourSource: Hashable {
        /// The state's own colour.
        case own
        /// Always this phase's lamp.
        case lamp(SessionPhase)
        /// The lamp of the phase most of the state's sessions are in at the moment.
        case mostSessions

        /// As the theme file and the core spell it: `own`, `mostSessions` or the phase.
        var spelling: String {
            switch self {
            case .own: "own"
            case .mostSessions: "mostSessions"
            case let .lamp(phase): phase.rawValue
            }
        }

        init?(spelling: String) {
            switch spelling {
            case Self.own.spelling: self = .own
            case Self.mostSessions.spelling: self = .mostSessions
            default:
                guard let phase = SessionPhase(rawValue: spelling) else { return nil }
                self = .lamp(phase)
            }
        }
    }

    /// The built-in theme, and what no theme changes: the core's, asked once.
    static let constants = ThemeCore.constants(
        systemHasLiquidGlass: WidgetMaterial.systemHasLiquidGlass, theme: WidgetTheme.self)
    static var standard: WidgetTheme { constants.standard }
    /// What the editor's sliders offer, and what a file's numbers are held to.
    static var ranges: ThemeCore.Constants<WidgetTheme>.Ranges { constants.ranges }

    func look(dark isDark: Bool) -> Look {
        isDark ? dark : light
    }
}

extension SessionAttention {
    /// The phases whose lamp can stand for this state in the menu bar: the ones that count
    /// towards it. `closed` is counted nowhere and has none.
    var phases: [SessionPhase] {
        WidgetTheme.constants.statePhases[rawValue, default: []].compactMap(SessionPhase.init(rawValue:))
    }
}

/// What a look decides is the core's (`LookDecisions`), and so is what a change to it writes.
extension WidgetTheme.Look {
    func color(_ role: WidgetTheme.Role) -> NSColor {
        decisions().color(role)
    }

    /// What this look decides for `phases`; only the colours a state takes from a lamp depend
    /// on them.
    private func decisions(_ phases: [SessionPhase: Int] = [:]) -> LookDecisions {
        LookDecisions.of(self, phases: phases)
    }

    /// Makes one change of the editor's; the look stays as it was where the core cannot.
    private mutating func make(_ change: ThemeCore.Change?) {
        self = change.flatMap { ThemeCore.edited(self, $0) } ?? self
    }

    mutating func setColor(_ colour: NSColor, for role: WidgetTheme.Role) {
        make(colour.srgbHexWithAlpha.map { .role(role.rawValue, colour: $0) })
    }

    /// The state's colour as it is drawn: its lamp's when it follows one, its own otherwise.
    func accent(for attention: SessionAttention, phases: [SessionPhase: Int]) -> NSColor {
        decisions(phases).accent(attention)
    }

    /// The state's own colour, whether or not it follows a lamp at the moment — what the
    /// editor shows under the switch, and what the state goes back to.
    func ownAccent(for attention: SessionAttention) -> NSColor {
        decisions().ownAccent(attention)
    }

    mutating func setOwnAccent(_ colour: NSColor, for attention: SessionAttention) {
        make(colour.srgbHex.map { .ownAccent(of: attention, colour: $0) })
    }

    func colourSource(for attention: SessionAttention) -> WidgetTheme.ColourSource {
        decisions().source(attention)
    }

    mutating func setColourSource(_ source: WidgetTheme.ColourSource, for attention: SessionAttention) {
        make(.source(of: attention, source.spelling))
    }

    /// The phase whose lamp the state takes its colour from now, if it takes one at all.
    ///
    /// For `mostSessions`, the phase most of the state's sessions are in. A tie goes to the
    /// state's lead phase, then to the phases in their order, and a state with no sessions
    /// takes its lead phase — it shows nowhere then, but its colour in the editor has to be one.
    func lamp(for attention: SessionAttention, phases: [SessionPhase: Int]) -> SessionPhase? {
        decisions(phases).lampFor[attention]
    }

    /// Whether every state shown in the menu bar takes a lamp's colour, and the menu's lines
    /// their own session's lamp: the one switch for a person who wants everything to match.
    var followsLamps: Bool {
        decisions().followsLamps
    }

    /// Turned on, every state that has its own colour takes the lamp most of its sessions are
    /// in; a lamp chosen by hand stays.
    mutating func setFollowsLamps(_ follows: Bool) {
        make(.followsLamps(follows))
    }

    /// Whether any state's colour depends on which phases its sessions are in.
    var dependsOnSessionPhases: Bool {
        decisions().dependsOnSessionPhases
    }

    /// Whether sessions moving from one set of phases to another change a colour this look
    /// draws, which is what the icon is redrawn for besides its counts.
    func isRedrawn(forPhases phases: [SessionPhase: Int], after previous: [SessionPhase: Int]) -> Bool {
        dependsOnSessionPhases && phases != previous
    }

    /// The state's mark as the grid and the menu draw it: its colour and how it moves.
    func markStyle(for attention: SessionAttention, phases: [SessionPhase: Int]) -> LampStyle {
        decisions(phases).mark(attention)
    }

    mutating func setMarkMotion(
        _ motion: SessionLampAppearance.Motion, fadeTo: NSColor, cycle: Double, for attention: SessionAttention
    ) {
        make(
            fadeTo.srgbHex.map { .markMotion(of: attention, motion.rawValue, fadeTo: $0, cycle: cycle) })
    }

    /// Changes one thing about the state's mark and keeps the rest as this look has it — which
    /// matters when a change goes into both looks and they differ.
    mutating func changeMarkStyle(for attention: SessionAttention, _ change: (inout LampStyle) -> Void) {
        // Without the sessions' phases: only the movement is written, never the colour.
        var style = markStyle(for: attention, phases: [:])
        change(&style)
        setMarkMotion(style.motion, fadeTo: style.gradientColor, cycle: style.animationCycle, for: attention)
    }

    var menuColors: WidgetTheme.MenuColors {
        get { decisions().menuColors }
        set { make(.menuColors(newValue.rawValue)) }
    }

    var menuMotion: WidgetTheme.MenuMotion {
        get { decisions().menuMotion }
        set { make(.menuMotion(newValue.rawValue)) }
    }

    /// A menu line's mark, for a session in this phase: the colour and the movement the
    /// theme's `menu` block chooses between the state's and the session's own lamp.
    func menuMarkStyle(for phase: SessionPhase, phases: [SessionPhase: Int]) -> LampStyle {
        decisions(phases).menuMark(phase)
    }

    var widgetBackground: WidgetBackground {
        decisions().background
    }

    mutating func setBackground(_ colour: NSColor) {
        make(colour.srgbHex.map(ThemeCore.Change.background))
    }

    var widgetMaterial: WidgetMaterial {
        get { decisions().material }
        set { make(.material(newValue.rawValue)) }
    }

    var widgetOpacity: CGFloat {
        get { decisions().opacity }
        set { make(.opacity(Double(newValue))) }
    }

    /// The colours of text on a light or on a dark background, and of its warning mark.
    func textColours(onLight isLight: Bool) -> LookDecisions.TextColours {
        isLight ? decisions().textOnLight : decisions().textOnDark
    }

    var sphereMotion: WidgetTheme.Sphere {
        decisions().sphere
    }

    var lampScheme: LampScheme {
        decisions().lampScheme
    }

    mutating func restoreDefaultLamps() {
        make(.restoreLamps)
    }

    /// Changes one thing about the phase's lamp and keeps the rest as this look has it.
    mutating func changeLampStyle(for phase: SessionPhase, _ change: (inout LampStyle) -> Void) {
        var style = lampScheme.style(for: phase)
        change(&style)
        setLampStyle(style, for: phase)
    }

    mutating func setLampStyle(_ style: LampStyle, for phase: SessionPhase) {
        guard let color = style.color.srgbHex, let fadeTo = style.gradientColor.srgbHex else { return }
        make(
            .lamp(
                of: phase, color: color, motion: style.motion.rawValue, fadeTo: fadeTo, cycle: style.animationCycle))
    }
}

enum ThemeMode: String, CaseIterable {
    case auto, light, dark

    var name: String { WidgetTheme.constants.modes[rawValue] ?? rawValue }
}
