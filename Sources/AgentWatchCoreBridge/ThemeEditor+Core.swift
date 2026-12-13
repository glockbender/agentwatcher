import AgentWatchCore
import Foundation

/// The theme editor's rules, asked of the core (`theme_editor`): the scopes an edit goes into,
/// which fields apply, the pages' notes, how a Timing number is written and the editor's examples.
public enum ThemeEditorCore {
    /// Everything the editor says that the theme on screen does not change, for the app to keep.
    public struct Vocabulary: Codable, Equatable, Sendable {
        public struct Scope: Codable, Equatable, Sendable {
            public let title: String
            public let writesLight: Bool
            public let writesDark: Bool
            public let showsDarkOnLight: Bool
            public let showsDarkOnDark: Bool

            public init(
                title: String, writesLight: Bool, writesDark: Bool, showsDarkOnLight: Bool, showsDarkOnDark: Bool
            ) {
                self.title = title
                self.writesLight = writesLight
                self.writesDark = writesDark
                self.showsDarkOnLight = showsDarkOnLight
                self.showsDarkOnDark = showsDarkOnDark
            }
        }

        public struct Material: Codable, Equatable, Sendable {
            public let note: String
            public let opacityApplies: Bool

            public init(note: String, opacityApplies: Bool) {
                self.note = note
                self.opacityApplies = opacityApplies
            }
        }

        public struct Motion: Codable, Equatable, Sendable {
            public let fadeToApplies: Bool
            public let cycleApplies: Bool

            public init(fadeToApplies: Bool, cycleApplies: Bool) {
                self.fadeToApplies = fadeToApplies
                self.cycleApplies = cycleApplies
            }
        }

        /// How a Timing number is shown — digits after the point and the unit after a space — and
        /// whether it is written whole.
        public struct Unit: Codable, Equatable, Sendable {
            public let decimals: Int
            public let suffix: String
            public let whole: Bool

            public init(decimals: Int, suffix: String, whole: Bool) {
                self.decimals = decimals
                self.suffix = suffix
                self.whole = whole
            }
        }

        public struct Counts: Codable, Equatable, Sendable {
            public let needsPerson: Int
            public let working: Int
            public let done: Int
            public let quiet: Int

            public init(_ counts: SessionAttentionCounts) {
                needsPerson = counts.needsPerson
                working = counts.working
                done = counts.done
                quiet = counts.quiet
            }

            public var counts: SessionAttentionCounts {
                SessionAttentionCounts(needsPerson: needsPerson, working: working, done: done, quiet: quiet)
            }
        }

        public struct Line: Codable, Equatable, Sendable {
            public let title: String
            public let phase: String

            public init(title: String, phase: String) {
                self.title = title
                self.phase = phase
            }
        }

        /// By `ThemeScope` raw value: `both`, `light`, `dark`.
        public let scopes: [String: Scope]
        /// By material raw value.
        public let materials: [String: Material]
        /// By lamp motion raw value.
        public let motions: [String: Motion]
        /// By the phase whose lamp gives a state's colour, and `own` for none.
        public let stateColourHelp: [String: String]
        public let folderNote: String
        /// By unit: `seconds`, `fraction`, `points`.
        public let units: [String: Unit]
        /// The beacon's corner as written: `right` and `left`.
        public let corners: [String: String]
        /// The lamps of the Theme page's sample rows, by phase raw value.
        public let samplePhases: [String]
        /// The menu bar icon example's day, one count after another.
        public let previewCounts: [Counts]
        public let previewCountsSeconds: Double
        /// The menu example's lines.
        public let previewLines: [Line]

        public init(
            scopes: [String: Scope], materials: [String: Material], motions: [String: Motion],
            stateColourHelp: [String: String], folderNote: String, units: [String: Unit], corners: [String: String],
            samplePhases: [String], previewCounts: [Counts], previewCountsSeconds: Double,
            previewLines: [Line]
        ) {
            self.scopes = scopes
            self.materials = materials
            self.motions = motions
            self.stateColourHelp = stateColourHelp
            self.folderNote = folderNote
            self.units = units
            self.corners = corners
            self.samplePhases = samplePhases
            self.previewCounts = previewCounts
            self.previewCountsSeconds = previewCountsSeconds
            self.previewLines = previewLines
        }
    }

    /// The note under the theme's name and the one under the Appearance page's themes.
    public struct Notes: Decodable, Equatable, Sendable {
        public let name: String
        public let themes: String

        public init(name: String, themes: String) {
            self.name = name
            self.themes = themes
        }
    }

    public static func vocabulary(systemHasLiquidGlass: Bool) -> Vocabulary? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "vocabulary", systemHasLiquidGlass: systemHasLiquidGlass)),
            answering: Vocabulary.self)
    }

    /// `problem` is what the last change was refused for; `unreadable` the theme files that could
    /// not be read, each as the app words it.
    public static func notes(problem: String?, unreadable: [String], inUseName: String) -> Notes? {
        RustCore.ask(
            Envelope(rule: Rule(rule: "notes", problem: problem, unreadable: unreadable, inUseName: inUseName)),
            answering: Notes.self)
    }

    /// The opacity slider's help: a whole percentage.
    public static func opacityText(_ opacity: Double) -> String? {
        RustCore.ask(Envelope(rule: Rule(rule: "opacityText", opacity: opacity)), answering: String.self)
    }

    private struct Envelope: Encodable {
        let op = "themeEditorRule"
        let rule: Rule
    }

    private struct Rule: Encodable {
        let rule: String
        var systemHasLiquidGlass: Bool?
        var problem: String?
        var unreadable: [String]?
        var inUseName: String?
        var opacity: Double?
    }
}
