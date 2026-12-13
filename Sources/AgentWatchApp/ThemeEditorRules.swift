import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The theme editor's rules, asked of the core (`ThemeEditorCore`). What does not depend on the
/// theme on screen is asked once and kept: the editor's views read it on every slider tick. If
/// the core does not answer, a release build keeps `unanswered`, the same words written here, and
/// a debug build stops, as on any refusal of the bridge; a test holds the two equal.
///
/// A change itself stays a closure over the app's own types: the core says which looks a scope
/// writes, and whether a change changed anything is compared where the change is made.
@MainActor
enum ThemeEditorRules {
    typealias Vocabulary = ThemeEditorCore.Vocabulary

    static let vocabulary: Vocabulary =
        ThemeEditorCore.vocabulary(systemHasLiquidGlass: WidgetMaterial.systemHasLiquidGlass)
        ?? unanswered(systemHasLiquidGlass: WidgetMaterial.systemHasLiquidGlass)

    private static var glass: Bool { WidgetMaterial.systemHasLiquidGlass }

    static func scope(_ scope: SettingsModel.ThemeScope) -> Vocabulary.Scope {
        vocabulary.scopes[scope.rawValue] ?? unansweredScope(scope)
    }

    static func material(_ material: WidgetMaterial) -> Vocabulary.Material {
        vocabulary.materials[material.rawValue] ?? unansweredMaterial(material, systemHasLiquidGlass: glass)
    }

    static func motion(_ motion: SessionLampAppearance.Motion) -> Vocabulary.Motion {
        vocabulary.motions[motion.rawValue] ?? unansweredMotion(motion)
    }

    /// Where a state's own colour comes from now: a lamp, or the state itself.
    static func stateColourHelp(lamp: SessionPhase?) -> String {
        vocabulary.stateColourHelp[lamp?.rawValue ?? "own"] ?? unansweredColourHelp(lamp: lamp)
    }

    /// How a Timing field's number is shown and written.
    static func unit<Group>(of field: WidgetTheme.Timing.Field<Group>) -> Vocabulary.Unit {
        let unit = TimingUnit(field.unit)
        return vocabulary.units[unit.rawValue] ?? unansweredUnit(unit)
    }

    static func corner(onTheRight: Bool) -> String {
        vocabulary.corners[onTheRight ? "right" : "left"] ?? (onTheRight ? "topRight" : "topLeft")
    }

    static var samplePhases: [SessionPhase] { vocabulary.samplePhases.compactMap(phase(named:)) }

    static var previewCounts: [SessionAttentionCounts] { vocabulary.previewCounts.map(\.counts) }

    static var previewLines: [(String, SessionPhase)] {
        vocabulary.previewLines.compactMap { line in phase(named: line.phase).map { (line.title, $0) } }
    }

    private static func phase(named name: String) -> SessionPhase? {
        guard let phase = SessionPhase(rawValue: name) else {
            assertionFailure("the core named a phase this app does not know: \(name)")
            return nil
        }
        return phase
    }

    private struct NotesKey: Equatable {
        let problem: String?
        let unreadable: [String]
        let inUseName: String
    }

    private static var lastNotes: (key: NotesKey, notes: ThemeEditorCore.Notes)?

    /// The notes under the theme's name and under the Appearance page's themes: what the last
    /// change was refused for comes first.
    static func notes(problem: String?, unreadable: [String], inUseName: String) -> ThemeEditorCore.Notes {
        let key = NotesKey(problem: problem, unreadable: unreadable, inUseName: inUseName)
        if let last = lastNotes, last.key == key {
            return last.notes
        }
        let notes =
            ThemeEditorCore.notes(problem: problem, unreadable: unreadable, inUseName: inUseName)
            ?? unansweredNotes(problem: problem, unreadable: unreadable, inUseName: inUseName)
        lastNotes = (key, notes)
        return notes
    }

    private static var lastOpacity: (opacity: Double, text: String)?

    /// The opacity slider's help, a whole percentage.
    static func opacityText(_ opacity: Double) -> String {
        if let last = lastOpacity, last.opacity == opacity {
            return last.text
        }
        let text = ThemeEditorCore.opacityText(opacity) ?? "\(Int((opacity * 100).rounded()))%"
        lastOpacity = (opacity, text)
        return text
    }

    // MARK: - Without the core

    /// The Timing page's units, as the core names them.
    enum TimingUnit: String, CaseIterable {
        case seconds, fraction, points

        init<Group>(_ unit: WidgetTheme.Timing.Field<Group>.Unit) {
            self =
                switch unit {
                case .seconds: .seconds
                case .fraction: .fraction
                case .points: .points
                }
        }
    }

    nonisolated static func unansweredScope(_ scope: SettingsModel.ThemeScope) -> Vocabulary.Scope {
        switch scope {
        case .both:
            .init(
                title: "Light and Dark", writesLight: true, writesDark: true, showsDarkOnLight: false,
                showsDarkOnDark: true)
        case .light:
            .init(title: "Light", writesLight: true, writesDark: false, showsDarkOnLight: false, showsDarkOnDark: false)
        case .dark:
            .init(title: "Dark", writesLight: false, writesDark: true, showsDarkOnLight: true, showsDarkOnDark: true)
        }
    }

    nonisolated static func unansweredMaterial(
        _ material: WidgetMaterial, systemHasLiquidGlass: Bool
    ) -> Vocabulary.Material {
        let drawn = material.needsLiquidGlass && !systemHasLiquidGlass ? WidgetMaterial.frosted : material
        let note =
            if material.needsLiquidGlass && !systemHasLiquidGlass {
                "Glass needs macOS 26. Until then the widget is drawn frosted, and a Mac that has it draws glass."
            } else {
                switch drawn {
                case .glass: "Glass is recommended: the desktop shows through, and the colour keeps text readable."
                case .clearGlass: "Clear glass shows more of the desktop. Best on a quiet wallpaper."
                case .frosted: "Frosted blurs what is behind the widget."
                case .solid: "Solid hides the desktop entirely, so opacity does not apply. Best on a busy wallpaper."
                }
            }
        return Vocabulary.Material(note: note, opacityApplies: drawn != .solid)
    }

    nonisolated static func unansweredMotion(_ motion: SessionLampAppearance.Motion) -> Vocabulary.Motion {
        Vocabulary.Motion(fadeToApplies: motion == .gradient, cycleApplies: motion != .steady)
    }

    nonisolated static func unansweredColourHelp(lamp: SessionPhase?) -> String {
        lamp.map { "Taken from the \($0.settingsName) lamp." } ?? "This state's own colour."
    }

    nonisolated static func unansweredUnit(_ unit: TimingUnit) -> Vocabulary.Unit {
        switch unit {
        case .seconds: .init(decimals: 1, suffix: "s", whole: false)
        case .fraction: .init(decimals: 2, suffix: "", whole: false)
        case .points: .init(decimals: 0, suffix: "pt", whole: true)
        }
    }

    /// The editor's words and rules as this app wrote them before the core said them, for a core
    /// that does not answer.
    nonisolated static func unanswered(systemHasLiquidGlass: Bool) -> Vocabulary {
        var help = Dictionary(
            uniqueKeysWithValues: SessionPhase.allCases.map { ($0.rawValue, unansweredColourHelp(lamp: $0)) })
        help["own"] = unansweredColourHelp(lamp: nil)
        return Vocabulary(
            scopes: Dictionary(
                uniqueKeysWithValues: SettingsModel.ThemeScope.allCases.map { ($0.rawValue, unansweredScope($0)) }),
            materials: Dictionary(
                uniqueKeysWithValues: WidgetMaterial.allCases.map {
                    ($0.rawValue, unansweredMaterial($0, systemHasLiquidGlass: systemHasLiquidGlass))
                }),
            motions: Dictionary(
                uniqueKeysWithValues: SessionLampAppearance.Motion.allCases.map { ($0.rawValue, unansweredMotion($0)) }),
            stateColourHelp: help,
            folderNote: "Themes are JSON files in the Themes folder, so they can also be shared and edited by hand.",
            units: Dictionary(uniqueKeysWithValues: TimingUnit.allCases.map { ($0.rawValue, unansweredUnit($0)) }),
            corners: ["right": "topRight", "left": "topLeft"],
            samplePhases: [SessionPhase.waitingForUser, .executing, .completed].map(\.rawValue),
            previewCounts: [
                SessionAttentionCounts(needsPerson: 1, working: 3, done: 1, quiet: 6),
                SessionAttentionCounts(needsPerson: 2, working: 3, done: 1, quiet: 5),
                SessionAttentionCounts(needsPerson: 1, working: 3, done: 2, quiet: 5),
                SessionAttentionCounts(needsPerson: 0, working: 3, done: 3, quiet: 5),
            ].map(Vocabulary.Counts.init),
            previewCountsSeconds: 3,
            previewLines: [
                ("Rewrite the ingress", SessionPhase.waitingForUser),
                ("Port the probe", .failed),
                ("Monitoring AI sessions", .executing),
                ("Docs for the project", .completed),
                ("Background script", .idle),
            ].map { Vocabulary.Line(title: $0.0, phase: $0.1.rawValue) })
    }

    nonisolated static func unansweredNotes(
        problem: String?, unreadable: [String], inUseName: String
    ) -> ThemeEditorCore.Notes {
        let name =
            problem
            ?? (inUseName == WidgetTheme.standard.name
                ? "Default is built in. The first change makes a copy of it, and the copy is used from then on."
                : "Every change is used and saved at once. A theme has a look for light and one for dark; "
                    + "“Light and Dark” changes both.")
        let themes =
            problem
            ?? (unreadable.isEmpty
                ? "A theme holds every colour and animation, the widget's panel included, for light and dark."
                : "Some theme files could not be read: " + unreadable.joined(separator: "; "))
        return ThemeEditorCore.Notes(name: name, themes: themes)
    }
}
