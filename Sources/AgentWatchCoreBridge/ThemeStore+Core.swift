import AgentWatchCore
import Foundation

/// The themes folder's rules, asked of the core (`theme_store_bridge`): which files are themes
/// and under which names, which theme is in use, what may be saved, deleted and imported, which
/// file a theme goes into, and what the settings file gets.
///
/// The core keeps nothing between questions: each one carries the shelf the app holds — its
/// custom themes in order, with their files and names. A theme's body goes over in the app's own
/// `Codable` form, and only where a rule looks into it. Names are compared as Swift's `String`
/// compares them.
public enum ThemeStoreCore {
    /// One custom theme of the shelf.
    public struct Shelved<Theme: Encodable>: Encodable {
        public let file: String
        public let name: String
        public let theme: Theme?

        public init(file: String, name: String, theme: Theme? = nil) {
            self.file = file
            self.name = name
            self.theme = theme
        }
    }

    /// Why the core does not read a file as a theme.
    public struct Refusal: Decodable, Equatable, Sendable {
        /// `notJson`, `missing` or `wrongKind`.
        public let kind: String
        /// Where in the file, for `missing` and `wrongKind`.
        public let at: String?
        /// The core's words for it (`ThemeRefusal::sentence`).
        public let said: String?

        private enum CodingKeys: String, CodingKey {
            case kind, at
            case said = "sentence"
        }

        public init(kind: String, at: String?, said: String?) {
            self.kind = kind
            self.at = at
            self.said = said
        }

        /// In words, for a file the app's own reading took and the core's did not: the core's,
        /// else `unansweredSentence`.
        public var sentence: String {
            said ?? unansweredSentence
        }

        /// This app's own words, kept equal to the core's by `ThemeStoreCoreTests`. No place, or
        /// an empty one — the file's top — is "A value".
        public var unansweredSentence: String {
            let place = at.flatMap { $0.isEmpty ? nil : $0 } ?? "A value"
            return switch kind {
            case "notJson": "The file is not JSON."
            case "missing": "\(place) is missing."
            default: "\(place) is not the kind of value a theme has there."
            }
        }
    }

    /// The folder read: its themes in order under their names, and the files that are not.
    public struct Loaded: Decodable, Sendable {
        public struct Theme: Decodable, Sendable {
            public let file: String
            public let name: String
        }

        public struct Problem: Decodable, Sendable {
            public let file: String
            public let refusal: Refusal
        }

        public let themes: [Theme]
        public let problems: [Problem]
    }

    /// One answer of the rules that may refuse: a name, a file, "nothing changed", or why not.
    public struct Outcome: Decodable, Sendable {
        public let name: String?
        public let file: String?
        public let unchanged: Bool?
        /// The theme in use is itself editable.
        public let itself: String?
        /// The name the built-in theme's editable copy gets.
        public let copy: String?
        /// `noFolder`, `unreadable`, `nameTaken`, `emptyName` or `builtIn`.
        public let problem: String?
        public let refusal: Refusal?
    }

    /// The theme in use, by name, and the mode the file names.
    public struct Reading: Decodable, Equatable, Sendable {
        public let inUse: String
        public let mode: String
    }

    /// The file a theme goes into, and the old file that then goes.
    public struct Target: Decodable, Sendable {
        public let file: String
        public let removes: String?
    }

    public typealias Write = WidgetSettingsCore.Write

    public static func defaults() -> [String: JSONValue]? {
        ask(Rule<Never>(rule: "defaults"), answering: [String: JSONValue].self)
    }

    public static func read<Theme: Encodable>(settings: [String: JSONValue], shelf: [Shelved<Theme>]) -> Reading? {
        ask(Rule(rule: "read", settings: settings, shelf: shelf), answering: Reading.self)
    }

    /// The folder's files, each with its bytes.
    public static func load(files: [(file: String, bytes: Data)]) -> Loaded? {
        ask(
            Rule<Never>(rule: "load", files: files.map { Listed(file: $0.file, bytes: [UInt8]($0.bytes)) }),
            answering: Loaded.self)
    }

    public static func editable<Theme: Encodable>(settings: [String: JSONValue], shelf: [Shelved<Theme>]) -> Outcome? {
        ask(Rule(rule: "editable", settings: settings, shelf: shelf), answering: Outcome.self)
    }

    public static func newName<Theme: Encodable>(_ name: String, shelf: [Shelved<Theme>]) -> String? {
        ask(Rule(rule: "newName", shelf: shelf, name: name), answering: String.self)
    }

    public static func duplicateName<Theme: Encodable>(of name: String, shelf: [Shelved<Theme>]) -> String? {
        ask(Rule(rule: "duplicateName", shelf: shelf, name: name), answering: String.self)
    }

    public static func importName<Theme: Encodable>(of bytes: Data, shelf: [Shelved<Theme>]) -> Outcome? {
        ask(Rule(rule: "import", shelf: shelf, bytes: [UInt8](bytes)), answering: Outcome.self)
    }

    /// `shelf` carries the body of the theme called `previousName`.
    public static func save<Theme: Encodable>(_ theme: Theme, replacing previousName: String, shelf: [Shelved<Theme>])
        -> Outcome?
    {
        ask(Rule(rule: "save", shelf: shelf, theme: theme, previousName: previousName), answering: Outcome.self)
    }

    /// `taken`: the files the folder was found to hold, of those offered before.
    public static func writeTarget(oldFile: String?, name: String, taken: [String]) -> Target? {
        ask(Rule<Never>(rule: "writeTarget", name: name, oldFile: oldFile, taken: taken), answering: Target.self)
    }

    /// What the settings file gets once the theme called `previousName` became `name` in `file`;
    /// `shelf` is the shelf before. The outer `nil` is no answer.
    public static func saved<Theme: Encodable>(
        name: String, replacing previousName: String, file: String, settings: [String: JSONValue],
        shelf: [Shelved<Theme>]
    ) -> Write?? {
        ask(
            Rule(
                rule: "saved", settings: settings, shelf: shelf, name: name, previousName: previousName, file: file),
            answering: Write?.self)
    }

    public static func deletable<Theme: Encodable>(_ name: String, shelf: [Shelved<Theme>]) -> Outcome? {
        ask(Rule(rule: "deletable", shelf: shelf, name: name), answering: Outcome.self)
    }

    /// What the settings file gets once the theme called `name` is gone; `shelf` is the shelf
    /// before. The outer `nil` is no answer.
    public static func deleted<Theme: Encodable>(_ name: String, settings: [String: JSONValue], shelf: [Shelved<Theme>])
        -> Write??
    {
        ask(Rule(rule: "deleted", settings: settings, shelf: shelf, name: name), answering: Write?.self)
    }

    /// The bytes of `theme`'s file as the core writes it: every key, sorted, numbers as
    /// `JSONEncoder` writes them. `nil` for a theme the core does not read, or no answer.
    public static func file<Theme: Encodable>(of theme: Theme) -> Data? {
        ask(Rule(rule: "file", theme: theme), answering: [UInt8].self).map { Data($0) }
    }

    public static func select(_ name: String) -> Write? {
        ask(Rule<Never>(rule: "select", name: name), answering: Write.self)
    }

    public static func setMode(_ mode: String) -> Write? {
        ask(Rule<Never>(rule: "setMode", mode: mode), answering: Write.self)
    }

    private static func ask<Theme: Encodable, Answer: Decodable>(_ rule: Rule<Theme>, answering: Answer.Type) -> Answer?
    {
        RustCore.ask(Envelope(rule: rule), answering: Answer.self)
    }

    private struct Envelope<Theme: Encodable>: Encodable {
        let op = "themeStoreRule"
        let rule: Rule<Theme>
    }

    private struct Listed: Encodable {
        let file: String
        let bytes: [UInt8]
    }

    /// One rule's question; the fields a rule does not read are left out.
    private struct Rule<Theme: Encodable>: Encodable {
        let rule: String
        var settings: [String: JSONValue]?
        var shelf: [Shelved<Theme>]?
        var files: [Listed]?
        var theme: Theme?
        var name: String?
        var previousName: String?
        var file: String?
        var oldFile: String?
        var taken: [String]?
        var bytes: [UInt8]?
        var mode: String?
    }
}
