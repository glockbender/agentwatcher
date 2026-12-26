import AgentWatchCore
import Foundation

/// The settings file's widget keys, kept by the Rust core (`native/core/src/widget_settings.rs`):
/// what a fresh file is given, what the file's values mean, and what one change writes. Values
/// cross as the settings file spells them; the app keeps its own typed values.
///
/// What a fresh file holds always has an answer; a question about a person's own file answers `nil`
/// when the core refuses it.
public enum WidgetSettingsCore {
    /// Every widget setting as the app draws it, read from the file's values.
    public struct Values: Decodable, Equatable, Sendable {
        public let locksPosition: Bool
        public let locksSize: Bool
        /// Seconds a closed session stays, `0` until a person dismisses it.
        public let closedSessionRetention: Double
        /// Seconds between reads of a working session's transcript, `nil` when it is not read.
        public let transcriptPollInterval: Double?
        public let scale: Double
        /// The shortcut's text as the file holds it, empty when a person cleared it, `nil` when
        /// the file holds none — which the app reads as its own default.
        public let toggleShortcut: String?
        public let menuBarIconStyle: String
        public let showsWidget: Bool
        public let showsFullScreenDot: Bool
        public let waitingBeaconScope: String
        public let showsHeadlessRuns: Bool
        public let menuBarIconAttentions: [String]
        public let showsUsageLimitsInMenu: Bool
        public let showsMachineResourcesInMenu: Bool
        public let listsSessionsInMenu: Bool
        public let menuSessionAttentions: [String]
        public let menuSessionsBeforeScrolling: Int
        public let sessionOrder: String
        public let sessionBlockOrder: [String]
        public let claudeFolders: [String]
        public let codexFolders: [String]
        /// The agent's program a person chose, `nil` until they do.
        public let claudeProgram: String?
        public let codexProgram: String?
        public let watchesResources: Bool
        public let showsResourcesInMenu: Bool
        public let showsResourcesInCard: Bool
        /// Never in a build that is never updated, whatever the file says.
        public let checksForUpdatesOnLaunch: Bool
    }

    /// One change to a widget setting, spelled as the core reads it.
    public enum Change: Encodable, Sendable {
        case scale(Double)
        /// One of the switches, named by its key in the settings file.
        case flag(key: String, isOn: Bool)
        case menuBarIconShows(attention: String, isShown: Bool)
        case menuLists(attention: String, isListed: Bool)
        case menuSessionsBeforeScrolling(Int)
        case sessionBlockOrder([String])
        case transcriptPollInterval(Double?)
        case closedSessionRetention(seconds: Double)
        case toggleShortcut(String?)
        case menuBarIconStyle(String)
        case waitingBeaconScope(String)
        case sessionOrder(String)
        case extraFolders(source: String, paths: [String])
        /// `stored` is that of a `ToolingCore.ProgramChoice.Option`.
        case agentProgram(source: String, stored: String)
        /// The update check at launch, which a build never updated does not write.
        case checksForUpdatesOnLaunch(isOn: Bool, isDevelopmentBuild: Bool)

        private enum CodingKeys: String, CodingKey {
            case setting, scale, key, isOn, attention, isShown, isListed, count, blocks, interval, seconds, text
            case style, scope, order, source, paths, stored, isDevelopmentBuild
        }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case let .scale(scale):
                try container.encode("scale", forKey: .setting)
                try container.encode(scale, forKey: .scale)
            case let .flag(key, isOn):
                try container.encode("flag", forKey: .setting)
                try container.encode(key, forKey: .key)
                try container.encode(isOn, forKey: .isOn)
            case let .menuBarIconShows(attention, isShown):
                try container.encode("menuBarIconShows", forKey: .setting)
                try container.encode(attention, forKey: .attention)
                try container.encode(isShown, forKey: .isShown)
            case let .menuLists(attention, isListed):
                try container.encode("menuLists", forKey: .setting)
                try container.encode(attention, forKey: .attention)
                try container.encode(isListed, forKey: .isListed)
            case let .menuSessionsBeforeScrolling(count):
                try container.encode("menuSessionsBeforeScrolling", forKey: .setting)
                // The core counts in whole sessions from none up; a negative count is the fewest.
                try container.encode(max(count, 0), forKey: .count)
            case let .sessionBlockOrder(blocks):
                try container.encode("sessionBlockOrder", forKey: .setting)
                try container.encode(blocks, forKey: .blocks)
            case let .transcriptPollInterval(interval):
                try container.encode("transcriptPollInterval", forKey: .setting)
                try container.encode(interval, forKey: .interval)
            case let .closedSessionRetention(seconds):
                try container.encode("closedSessionRetention", forKey: .setting)
                try container.encode(seconds, forKey: .seconds)
            case let .toggleShortcut(text):
                try container.encode("toggleShortcut", forKey: .setting)
                try container.encode(text, forKey: .text)
            case let .menuBarIconStyle(style):
                try container.encode("menuBarIconStyle", forKey: .setting)
                try container.encode(style, forKey: .style)
            case let .waitingBeaconScope(scope):
                try container.encode("waitingBeaconScope", forKey: .setting)
                try container.encode(scope, forKey: .scope)
            case let .sessionOrder(order):
                try container.encode("sessionOrder", forKey: .setting)
                try container.encode(order, forKey: .order)
            case let .extraFolders(source, paths):
                try container.encode("extraFolders", forKey: .setting)
                try container.encode(source, forKey: .source)
                try container.encode(paths, forKey: .paths)
            case let .agentProgram(source, stored):
                try container.encode("agentProgram", forKey: .setting)
                try container.encode(source, forKey: .source)
                try container.encode(stored, forKey: .stored)
            case let .checksForUpdatesOnLaunch(isOn, isDevelopmentBuild):
                try container.encode("checksForUpdatesOnLaunch", forKey: .setting)
                try container.encode(isOn, forKey: .isOn)
                try container.encode(isDevelopmentBuild, forKey: .isDevelopmentBuild)
            }
        }
    }

    /// The one value a change puts into the file, and the setting it announces — none for a
    /// value read only when it is next needed.
    public struct Write: Decodable, Equatable, Sendable {
        public let key: String
        public let value: JSONValue
        public let announces: String?
    }

    /// Every widget key at the value a fresh file gets, the shortcut's text the app's own.
    public static func defaults(toggleShortcut: String) -> [String: JSONValue] {
        RustCore.require(
            Envelope(Rule(rule: "defaults", toggleShortcut: toggleShortcut)), answering: [String: JSONValue].self)
    }

    /// The resources page's keys at the value a fresh file gets.
    public static func resourceDefaults() -> [String: JSONValue] {
        RustCore.require(Envelope(Rule(rule: "resourceDefaults")), answering: [String: JSONValue].self)
    }

    /// The update check's key at the value a fresh file gets: off in a build never updated.
    public static func updateDefaults(isDevelopmentBuild: Bool) -> [String: JSONValue] {
        RustCore.require(
            Envelope(Rule(rule: "updateDefaults", isDevelopmentBuild: isDevelopmentBuild)),
            answering: [String: JSONValue].self)
    }

    /// What a file with no keys means.
    public static func fresh(isDevelopmentBuild: Bool) -> Values {
        RustCore.require(
            Envelope(Rule(rule: "read", settings: [:], isDevelopmentBuild: isDevelopmentBuild)),
            answering: Values.self)
    }

    /// What the file's keys mean. A value that cannot be read is that key's default.
    /// `isDevelopmentBuild` is read only by the update check.
    public static func read(settings: [String: JSONValue], isDevelopmentBuild: Bool = false) -> Values? {
        RustCore.ask(
            Envelope(Rule(rule: "read", settings: settings, isDevelopmentBuild: isDevelopmentBuild)),
            answering: Values.self)
    }

    /// What `change` writes into a file holding `settings`: `.some(nil)` when it writes nothing
    /// — a scale already at that size, an icon left counting no state — and `nil` when the core
    /// refused it or did not answer.
    public static func write(_ change: Change, settings: [String: JSONValue]) -> Write?? {
        RustCore.ask(Envelope(Rule(rule: "write", settings: settings, change: change)), answering: Write?.self)
    }

    /// The values the settings file holds, or `nil` for bytes that are no settings file, and
    /// without an answer.
    public static func values(inFile data: Data) -> [String: JSONValue]? {
        RustCore.ask(["op": "readSettingsFile"], about: data, answering: [String: JSONValue]?.self) ?? nil
    }

    /// The file's bytes for these values. Without an answer nothing is written.
    public static func file(holding values: [String: JSONValue]) -> Data? {
        RustCore.ask(Envelope(FileText(settings: values)), answering: String.self).map { Data($0.utf8) }
    }

    /// The name a settings file that does not read is kept under, beside it: the moment as a
    /// backup's and `id` as Foundation spells it.
    public static func unreadableFileName(_ fileName: String, at moment: Date, id: UUID) -> String? {
        let bytes = withUnsafeBytes(of: id.uuid) { Array($0) }
        return RustCore.ask(
            Envelope(Rule(rule: "unreadableFileName", fileName: fileName, at: moment, id: bytes)),
            answering: String.self)
    }

    /// What the settings window says once such a file was kept as `name`.
    public static func keptAsideText(_ name: String) -> String? {
        RustCore.ask(Envelope(Rule(rule: "keptAsideText", fileName: name)), answering: String.self)
    }

    // MARK: - The widget's place and size

    /// Where the widget was left and how large it is.
    public struct Frame: Decodable, Equatable, Sendable {
        public struct Origin: Decodable, Equatable, Sendable {
            public let x, y: Double
        }

        public struct Size: Codable, Equatable, Sendable {
            public let width, height: Double

            public init(width: Double, height: Double) {
                self.width = width
                self.height = height
            }
        }

        public let origin: Origin?
        public let size: Size
        public let sizeFollowsSessions: Bool
    }

    public enum FrameChange: Encodable, Sendable {
        case origin(x: Double, y: Double)
        /// A size chosen by hand, which also ends the following of the session count.
        case size(Frame.Size, minimum: Frame.Size)
        case reset

        private enum CodingKeys: String, CodingKey { case kind, x, y, size, minimum }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case let .origin(x, y):
                try container.encode("origin", forKey: .kind)
                try container.encode(x, forKey: .x)
                try container.encode(y, forKey: .y)
            case let .size(size, minimum):
                try container.encode("size", forKey: .kind)
                try container.encode(size, forKey: .size)
                try container.encode(minimum, forKey: .minimum)
            case .reset:
                try container.encode("reset", forKey: .kind)
            }
        }
    }

    /// What seeding writes for the size and whether it follows the sessions, which an older file
    /// without that key already says by holding a size or none.
    public static func frameDefaults(settings: [String: JSONValue]) -> [String: JSONValue]? {
        RustCore.ask(
            Envelope(Rule(rule: "frameDefaults", settings: settings)), answering: [String: JSONValue].self)
    }

    public static func frame(settings: [String: JSONValue], minimum: Frame.Size) -> Frame? {
        RustCore.ask(
            Envelope(Rule(rule: "frame", settings: settings, minimum: minimum)), answering: Frame.self)
    }

    /// What a file with no keys means.
    public static func freshFrame(minimum: Frame.Size) -> Frame {
        RustCore.require(Envelope(Rule(rule: "frame", settings: [:], minimum: minimum)), answering: Frame.self)
    }

    /// Every key the change writes.
    public static func writes(_ change: FrameChange) -> [String: JSONValue]? {
        RustCore.ask(
            Envelope(FrameWrites(change: change)), answering: [String: JSONValue].self)
    }

    private struct FrameWrites: Encodable {
        let rule = "frameWrites"
        let change: FrameChange
    }

    private struct FileText: Encodable {
        let rule = "fileText"
        let settings: [String: JSONValue]
    }

    private struct Envelope<Question: Encodable>: Encodable {
        let op = "widgetSettingRule"
        let rule: Question

        init(_ rule: Question) {
            self.rule = rule
        }
    }

    /// One rule's question; the fields a rule does not read are left out.
    private struct Rule: Encodable {
        let rule: String
        var toggleShortcut: String?
        var settings: [String: JSONValue]?
        var isDevelopmentBuild: Bool?
        var change: Change?
        var fileName: String?
        var at: Date?
        var id: [UInt8]?
        var minimum: Frame.Size?
    }
}
