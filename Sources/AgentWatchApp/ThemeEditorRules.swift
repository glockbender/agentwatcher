import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// The theme editor's rules, asked of the core (`ThemeEditorCore`). What does not depend on the
/// theme on screen is asked once and kept: the editor's views read it on every slider tick.
///
/// A change itself stays a closure over the app's own types: the core says which looks a scope
/// writes, and whether a change changed anything is compared where the change is made.
@MainActor
enum ThemeEditorRules {
    typealias Vocabulary = ThemeEditorCore.Vocabulary

    static let vocabulary: Vocabulary =
        ThemeEditorCore.vocabulary(systemHasLiquidGlass: WidgetMaterial.systemHasLiquidGlass)

    /// What the core says under one of this app's own names. No entry means that the two halves of
    /// one build do not fit together, and the app stops (ADR-0071).
    private static func entry<Entry>(_ name: String, in table: [String: Entry]) -> Entry {
        guard let entry = table[name] else {
            fatalError("The core's theme editor says nothing about \(name)")
        }
        return entry
    }

    static func scope(_ scope: SettingsModel.ThemeScope) -> Vocabulary.Scope {
        entry(scope.rawValue, in: vocabulary.scopes)
    }

    static func material(_ material: WidgetMaterial) -> Vocabulary.Material {
        entry(material.rawValue, in: vocabulary.materials)
    }

    static func motion(_ motion: SessionLampAppearance.Motion) -> Vocabulary.Motion {
        entry(motion.rawValue, in: vocabulary.motions)
    }

    /// Where a state's own colour comes from now: a lamp, or the state itself.
    static func stateColourHelp(lamp: SessionPhase?) -> String {
        entry(lamp?.rawValue ?? "own", in: vocabulary.stateColourHelp)
    }

    /// How a Timing field's number is shown and written.
    static func unit<Group>(of field: WidgetTheme.Timing.Field<Group>) -> Vocabulary.Unit {
        entry(TimingUnit(field.unit).rawValue, in: vocabulary.units)
    }

    static func corner(onTheRight: Bool) -> String {
        entry(onTheRight ? "right" : "left", in: vocabulary.corners)
    }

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
    /// change was refused for comes first, and is all they say if the core does not answer.
    static func notes(problem: String?, unreadable: [String], inUseName: String) -> ThemeEditorCore.Notes {
        let key = NotesKey(problem: problem, unreadable: unreadable, inUseName: inUseName)
        if let last = lastNotes, last.key == key {
            return last.notes
        }
        let notes =
            ThemeEditorCore.notes(problem: problem, unreadable: unreadable, inUseName: inUseName)
            ?? ThemeEditorCore.Notes(name: problem ?? "", themes: problem ?? "")
        lastNotes = (key, notes)
        return notes
    }

    private static var lastOpacity: (opacity: Double, text: String)?

    /// The opacity slider's help, a whole percentage.
    static func opacityText(_ opacity: Double) -> String {
        if let last = lastOpacity, last.opacity == opacity {
            return last.text
        }
        let text = ThemeEditorCore.opacityText(opacity) ?? ""
        lastOpacity = (opacity, text)
        return text
    }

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
}
