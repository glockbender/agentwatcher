import AgentWatchCore
import Foundation

/// The settings file's widget keys, kept by the Rust core (`native/core/src/widget_settings.rs`):
/// what a fresh file is given, what the file's values mean, and what one change writes. Values
/// cross as the settings file spells them; the app keeps its own typed values.
///
/// A call that fails answers `nil`; the debug build stops on it.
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
        public let watchesResources: Bool
        public let showsResourcesInMenu: Bool
        public let showsResourcesInCard: Bool
        /// Never in a build that is never updated, whatever the file says.
        public let checksForUpdatesOnLaunch: Bool

        public init(
            locksPosition: Bool, locksSize: Bool, closedSessionRetention: Double, transcriptPollInterval: Double?,
            scale: Double, toggleShortcut: String?, menuBarIconStyle: String, showsWidget: Bool,
            showsFullScreenDot: Bool, waitingBeaconScope: String, showsHeadlessRuns: Bool,
            menuBarIconAttentions: [String], showsUsageLimitsInMenu: Bool, showsMachineResourcesInMenu: Bool,
            listsSessionsInMenu: Bool, menuSessionAttentions: [String], menuSessionsBeforeScrolling: Int,
            sessionOrder: String, sessionBlockOrder: [String], claudeFolders: [String], codexFolders: [String],
            watchesResources: Bool,
            showsResourcesInMenu: Bool, showsResourcesInCard: Bool, checksForUpdatesOnLaunch: Bool
        ) {
            self.locksPosition = locksPosition
            self.locksSize = locksSize
            self.closedSessionRetention = closedSessionRetention
            self.transcriptPollInterval = transcriptPollInterval
            self.scale = scale
            self.toggleShortcut = toggleShortcut
            self.menuBarIconStyle = menuBarIconStyle
            self.showsWidget = showsWidget
            self.showsFullScreenDot = showsFullScreenDot
            self.waitingBeaconScope = waitingBeaconScope
            self.showsHeadlessRuns = showsHeadlessRuns
            self.menuBarIconAttentions = menuBarIconAttentions
            self.showsUsageLimitsInMenu = showsUsageLimitsInMenu
            self.showsMachineResourcesInMenu = showsMachineResourcesInMenu
            self.listsSessionsInMenu = listsSessionsInMenu
            self.menuSessionAttentions = menuSessionAttentions
            self.menuSessionsBeforeScrolling = menuSessionsBeforeScrolling
            self.sessionOrder = sessionOrder
            self.sessionBlockOrder = sessionBlockOrder
            self.claudeFolders = claudeFolders
            self.codexFolders = codexFolders
            self.watchesResources = watchesResources
            self.showsResourcesInMenu = showsResourcesInMenu
            self.showsResourcesInCard = showsResourcesInCard
            self.checksForUpdatesOnLaunch = checksForUpdatesOnLaunch
        }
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
        /// The update check at launch, which a build never updated does not write.
        case checksForUpdatesOnLaunch(isOn: Bool, isDevelopmentBuild: Bool)

        private enum CodingKeys: String, CodingKey {
            case setting, scale, key, isOn, attention, isShown, isListed, count, blocks, interval, seconds, text
            case style, scope, order, source, paths, isDevelopmentBuild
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
    public static func defaults(toggleShortcut: String) -> [String: JSONValue]? {
        RustCore.ask(
            Envelope(Rule(rule: "defaults", toggleShortcut: toggleShortcut)), answering: [String: JSONValue].self)
    }

    /// The resources page's keys at the value a fresh file gets.
    public static func resourceDefaults() -> [String: JSONValue]? {
        RustCore.ask(Envelope(Rule(rule: "resourceDefaults")), answering: [String: JSONValue].self)
    }

    /// The update check's key at the value a fresh file gets: off in a build never updated.
    public static func updateDefaults(isDevelopmentBuild: Bool) -> [String: JSONValue]? {
        RustCore.ask(
            Envelope(Rule(rule: "updateDefaults", isDevelopmentBuild: isDevelopmentBuild)),
            answering: [String: JSONValue].self)
    }

    /// What the file's keys mean. Never refused: what cannot be read is the default.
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

    /// The name a settings file that does not read is kept under, beside it: the moment as a
    /// backup's and `id` as Foundation spells it.
    public static func unreadableFileName(_ fileName: String, at moment: Date, id: UUID) -> String? {
        let bytes = withUnsafeBytes(of: id.uuid) { Array($0) }
        return RustCore.ask(
            Envelope(Rule(rule: "unreadableFileName", fileName: fileName, at: moment, id: bytes)),
            answering: String.self)
    }

    private struct Envelope: Encodable {
        let op = "widgetSettingRule"
        let rule: Rule

        init(_ rule: Rule) {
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
    }
}
