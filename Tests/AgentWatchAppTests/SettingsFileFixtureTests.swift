import AgentWatchCore
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Settings/`: the settings file a first launch writes, the file
/// after each control writes its key, settings files written by hand with what this app reads
/// from each, and the order `.sortedKeys` writes keys in. The Rust core reads and writes the same
/// keys (`settings_file`, `widget_settings`, `widget_frame`) and checks itself against these
/// files (`tests/settings_fixtures.rs`).
///
/// Recorded by the Swift readers and writers before the stores moved onto the core, and kept as
/// that record: the stores now ask the core, so these tests check the path through it against
/// what Swift wrote on its own. Recording again records the core's own answers, after which
/// `tests/settings_fixtures.rs` checks the core against itself — do it only for a deliberate
/// change of the file.
/// `AGENT_WATCH_RECORD_FIXTURES=SettingsFileFixtureTests swift test --filter SettingsFileFixtureTests`
/// writes them again.
@MainActor
final class SettingsFileFixtureTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Settings")

    private var record: Bool {
        recordsFixtures(of: Self.self)
    }

    private static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return encoder
    }()

    private struct Stores {
        let preferences: PreferenceFile
        let file: URL
        let settings: WidgetSettingsStore
        let frame: HUDFrameStore
        let resources: ResourceSettings
        let updater: AppUpdater
        let owners: [PreferenceDefaults]

        /// The same merge `AppDelegate` does at launch.
        func seed() {
            var everyDefault: [String: JSONValue] = [:]
            for owner in owners {
                everyDefault.merge(owner.defaultValues) { existing, _ in existing }
            }
            preferences.seed(everyDefault)
        }
    }

    /// The stores over a settings file in a folder of its own, holding `text` when given.
    private func stores(holding text: String? = nil) throws -> Stores {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchSettingsFixture.\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent("settings.json")
        if let text { try Data(text.utf8).write(to: file) }
        let preferences = PreferenceFile(directoryURL: folder)
        let settings = WidgetSettingsStore(preferences: preferences)
        let frame = HUDFrameStore(preferences: preferences)
        let resources = ResourceSettings(preferences: preferences)
        let updater = AppUpdater(preferences: preferences)
        return Stores(
            preferences: preferences, file: file, settings: settings, frame: frame, resources: resources,
            updater: updater,
            owners: [
                settings, frame, ThemeStore(preferences: preferences, folder: nil),
                RowLayoutStore(preferences: preferences), updater, resources,
            ])
    }

    private func compare(_ data: Data, with name: String) throws {
        let url = Self.fixtures.appendingPathComponent(name)
        if record {
            try FileManager.default.createDirectory(at: Self.fixtures, withIntermediateDirectories: true)
            try data.write(to: url)
            return
        }
        XCTAssertEqual(String(decoding: data, as: UTF8.self), try String(contentsOf: url, encoding: .utf8), name)
    }

    // MARK: - A first launch

    /// The bytes a first launch writes, every owner seeded as `AppDelegate` seeds them. This
    /// process is not a development build, so the shortcut and the update check are a release's.
    func testAFirstLaunchWritesTheRecordedFile() throws {
        let stores = try stores()
        stores.seed()
        try compare(try Data(contentsOf: stores.file), with: "seeded.json")
    }

    // MARK: - What each control writes

    private struct Step: Codable {
        let id: String
        /// Whether the control wrote the file at all: every write replaces it with a new file,
        /// so a write of the same bytes still shows as a new inode.
        let wrote: Bool
        /// Whether the file's contents changed. A control that stores what is already there
        /// rewrites the same bytes.
        let changed: Bool
        /// The file after the step.
        let file: [String: JSONValue]
    }

    /// Each control in turn on a seeded file, with the file after it, whether it wrote and
    /// whether the file changed.
    func testEachControlWritesTheRecordedKeys() throws {
        let stores = try stores()
        stores.seed()
        let settings = stores.settings
        let steps: [(String, () -> Void)] = [
            ("saveSize 500x300", { stores.frame.save(NSSize(width: 500, height: 300)) }),
            ("saveSize 100x50", { stores.frame.save(NSSize(width: 100, height: 50)) }),
            ("saveSize 640x480", { stores.frame.save(NSSize(width: 640, height: 480)) }),
            ("resetSize", { stores.frame.resetSize() }),
            ("saveOrigin 12.5,-40", { stores.frame.save(NSPoint(x: 12.5, y: -40)) }),
            ("scale 1.37", { settings.setScale(1.37) }),
            ("scale 1.36", { settings.setScale(1.36) }),
            ("scale 3", { settings.setScale(3) }),
            ("scale 0.1", { settings.setScale(0.1) }),
            ("iconShows needsPerson off", { settings.setMenuBarIconShows(.needsPerson, false) }),
            ("iconShows working off", { settings.setMenuBarIconShows(.working, false) }),
            ("iconShows done off", { settings.setMenuBarIconShows(.done, false) }),
            ("iconShows quiet off", { settings.setMenuBarIconShows(.quiet, false) }),
            ("iconShows needsPerson on", { settings.setMenuBarIconShows(.needsPerson, true) }),
            ("menuLists working on", { settings.setMenuLists(.working, true) }),
            ("menuLists needsPerson off", { settings.setMenuLists(.needsPerson, false) }),
            ("menuLists closed on", { settings.setMenuLists(.closed, true) }),
            ("menuSessionsBeforeScrolling 25", { settings.setMenuSessionsBeforeScrolling(25) }),
            ("menuSessionsBeforeScrolling 1", { settings.setMenuSessionsBeforeScrolling(1) }),
            ("blockOrder broken,active,broken", { settings.setSessionBlockOrder([.broken, .active, .broken]) }),
            ("transcriptPollInterval off", { settings.setTranscriptPollInterval(nil) }),
            ("transcriptPollInterval 10", { settings.setTranscriptPollInterval(10) }),
            ("closedSessionRetention manual", { settings.setClosedSessionRetention(.manual) }),
            ("closedSessionRetention 600", { settings.setClosedSessionRetention(.after(600)) }),
            ("toggleShortcut none", { settings.setToggleShortcut(nil) }),
            ("menuBarIconStyle counts", { settings.setMenuBarIconStyle(.counts) }),
            ("waitingBeaconScope allModes", { settings.setWaitingBeaconScope(.allModes) }),
            ("sessionOrder attention", { settings.setSessionOrder(.attention) }),
            ("locksPosition on", { settings.setLocksPosition(true) }),
            ("locksSize on", { settings.setLocksSize(true) }),
            ("showsWidget off", { settings.setShowsWidget(false) }),
            ("showsFullScreenDot on", { settings.setShowsFullScreenDot(true) }),
            ("showsHeadlessRuns on", { settings.setShowsHeadlessRuns(true) }),
            ("listsSessionsInMenu off", { settings.setListsSessionsInMenu(false) }),
            ("showsUsageLimitsInMenu on", { settings.setShowsUsageLimitsInMenu(true) }),
            ("showsMachineResourcesInMenu on", { settings.setShowsMachineResourcesInMenu(true) }),
            ("extraFolders claude", { settings.setExtraFolders(["/work/a", "~/b"], for: .claude) }),
            ("extraFolders codex none", { settings.setExtraFolders([], for: .codex) }),
            ("resources enabled", { stores.resources.setEnabled(true) }),
            ("resources showsInMenu off", { stores.resources.setShowsInMenu(false) }),
            ("resources showsInCard off", { stores.resources.setShowsInCard(false) }),
            ("checksOnLaunch off", { stores.updater.checksOnLaunch = false }),
        ]
        func inode() throws -> Int {
            try XCTUnwrap(
                FileManager.default.attributesOfItem(atPath: stores.file.path)[.systemFileNumber] as? Int)
        }
        var recorded: [Step] = []
        for (id, act) in steps {
            let before = try Data(contentsOf: stores.file)
            let file = try inode()
            act()
            let after = try Data(contentsOf: stores.file)
            recorded.append(
                Step(
                    id: id, wrote: try inode() != file, changed: after != before,
                    file: try JSONDecoder().decode([String: JSONValue].self, from: after)))
        }
        try compare(try Self.encoder.encode(recorded), with: "written.json")
    }

    // MARK: - What a file written by hand reads as

    private struct Point: Codable, Equatable {
        let x: Double
        let y: Double
    }

    private struct Size: Codable, Equatable {
        let width: Double
        let height: Double
    }

    /// Every setting this app reads from the file, as it read it. Sets are written in the
    /// order the icon reads them.
    private struct Reading: Codable, Equatable {
        let locksPosition: Bool
        let locksSize: Bool
        /// The text stored for the shortcut, as the core passes it on; what it means is a macOS
        /// key code, which the shell reads.
        let toggleShortcutText: String?
        let closedSessionRetentionSeconds: Double
        let transcriptPollInterval: Double?
        let scale: Double
        let menuBarIconStyle: String
        let showsWidget: Bool
        let showsFullScreenDot: Bool
        let waitingBeaconScope: String
        let showsHeadlessRuns: Bool
        let menuBarIconAttentions: [String]
        let showsUsageLimitsInMenu: Bool
        let showsMachineResourcesInMenu: Bool
        let listsSessionsInMenu: Bool
        let menuSessionAttentions: [String]
        let menuSessionsBeforeScrolling: Int
        let sessionOrder: String
        let sessionBlockOrder: [String]
        let claudeFolders: [String]
        let codexFolders: [String]
        let resourcesEnabled: Bool
        let resourcesShowsInMenu: Bool
        let resourcesShowsInCard: Bool
        let checksOnLaunch: Bool
        let widgetOrigin: Point?
        let widgetSize: Size
        let widgetSizeFollowsSessions: Bool
    }

    private struct Read: Codable {
        let name: String
        /// The file's bytes as written by hand.
        let text: String
        /// `nil` when the file did not read as a settings file at all.
        let read: Reading?
        /// What the app reads once a launch has seeded the file, which it does before anything
        /// reads it: a file that did not read is kept aside and the seeded one is fresh.
        let seeded: Reading
    }

    private static func reading(_ stores: Stores) -> Reading {
        let settings = stores.settings
        func names(_ attentions: Set<SessionAttention>) -> [String] {
            SessionAttention.counted.filter(attentions.contains).map(\.rawValue)
        }
        let folders = settings.extraAgentFolders
        return Reading(
            locksPosition: settings.locksPosition, locksSize: settings.locksSize,
            toggleShortcutText: stores.preferences.string(forKey: "toggleWidgetShortcut"),
            closedSessionRetentionSeconds: settings.closedSessionRetention.seconds,
            transcriptPollInterval: settings.transcriptPollInterval, scale: Double(settings.scale),
            menuBarIconStyle: settings.menuBarIconStyle.rawValue, showsWidget: settings.showsWidget,
            showsFullScreenDot: settings.showsFullScreenDot, waitingBeaconScope: settings.waitingBeaconScope.rawValue,
            showsHeadlessRuns: settings.showsHeadlessRuns, menuBarIconAttentions: names(settings.menuBarIconAttentions),
            showsUsageLimitsInMenu: settings.showsUsageLimitsInMenu,
            showsMachineResourcesInMenu: settings.showsMachineResourcesInMenu,
            listsSessionsInMenu: settings.listsSessionsInMenu,
            menuSessionAttentions: names(settings.menuSessionAttentions),
            menuSessionsBeforeScrolling: settings.menuSessionsBeforeScrolling,
            sessionOrder: settings.sessionOrder.rawValue, sessionBlockOrder: settings.sessionBlockOrder.map(\.rawValue),
            claudeFolders: folders[.claude] ?? [], codexFolders: folders[.codex] ?? [],
            resourcesEnabled: stores.resources.isEnabled, resourcesShowsInMenu: stores.resources.showsInMenu,
            resourcesShowsInCard: stores.resources.showsInCard, checksOnLaunch: stores.updater.checksOnLaunch,
            widgetOrigin: stores.frame.savedOrigin.map { Point(x: $0.x, y: $0.y) },
            widgetSize: Size(width: stores.frame.size.width, height: stores.frame.size.height),
            widgetSizeFollowsSessions: stores.frame.sizeFollowsSessions)
    }

    /// Files a person could have written, each on one of the rules a reader turns on.
    private static let handWritten: [(String, String)] = [
        ("an empty object", "{}"),
        ("an empty file", ""),
        ("not JSON", "settings"),
        ("JSON that is not one object", "[1, 2]"),
        (
            "every choice off its default",
            #"{"menuBarIconStyle": "counts", "sessionOrder": "attention", "waitingBeaconScope": "allModes"}"#
        ),
        ("the other order", #"{"sessionOrder": "recentActivity"}"#),
        ("a shortcut written as a number", #"{"toggleWidgetShortcut": 13}"#),
        ("no shortcut", #"{"toggleWidgetShortcut": ""}"#),
        ("half a file", #"{"widgetScale": 1.5"#),
        ("a scale between stops", #"{"widgetScale": 1.07}"#),
        ("a scale halfway between stops", #"{"widgetScale": 1.075}"#),
        ("a scale below the smallest", #"{"widgetScale": 0.49}"#),
        ("a scale above the largest", #"{"widgetScale": 2.6}"#),
        ("a scale written as text", #"{"widgetScale": "1.5"}"#),
        ("a scale written as a flag", #"{"widgetScale": false}"#),
        ("menu rows below the range", #"{"menuSessionsBeforeScrolling": 2}"#),
        ("menu rows above the range", #"{"menuSessionsBeforeScrolling": 21}"#),
        ("menu rows halfway", #"{"menuSessionsBeforeScrolling": 8.5}"#),
        ("menu rows just under halfway", #"{"menuSessionsBeforeScrolling": 8.499}"#),
        ("menu rows huge", #"{"menuSessionsBeforeScrolling": 1e300}"#),
        ("menu rows negative", #"{"menuSessionsBeforeScrolling": -5}"#),
        ("an unknown icon style", #"{"menuBarIconStyle": "pie"}"#),
        ("an unknown order", #"{"sessionOrder": "random"}"#),
        ("an unknown beacon scope", #"{"waitingBeaconScope": "never"}"#),
        (
            "unknown and closed state names",
            #"{"menuBarIconAttentions": ["closed", "waiting", "done"], "menuSessionAttentions": ["closed", "quiet", "quiet"]}"#
        ),
        ("an empty icon list and menu list", #"{"menuBarIconAttentions": [], "menuSessionAttentions": []}"#),
        ("only a closed state for the icon", #"{"menuBarIconAttentions": ["closed"]}"#),
        ("a state as one word, not a list", #"{"menuBarIconAttentions": "done", "menuSessionAttentions": "done"}"#),
        ("a list with things that are not words", #"{"claudeFolders": ["/a", 1, null, ["/b"], "/c"]}"#),
        ("a block order with repeats and unknowns", #"{"sessionBlockOrder": ["broken", "nowhere", "broken"]}"#),
        ("transcripts read every second", #"{"transcriptPollIntervalSeconds": 1}"#),
        ("transcripts read faster than a second", #"{"transcriptPollIntervalSeconds": 0.999}"#),
        ("transcripts read every minute", #"{"transcriptPollIntervalSeconds": 60}"#),
        ("transcripts read slower than a minute", #"{"transcriptPollIntervalSeconds": 60.001}"#),
        ("transcripts off", #"{"transcriptPollIntervalSeconds": 0}"#),
        ("a negative retention", #"{"closedSessionRetentionSeconds": -5}"#),
        ("a fractional retention", #"{"closedSessionRetentionSeconds": 0.5}"#),
        ("flags written as numbers", #"{"lockWidgetPosition": 1, "showsWidget": 0, "resources.enabled": 1}"#),
        ("flags written as text", #"{"lockWidgetSize": "true", "checkForUpdatesOnLaunch": "false"}"#),
        ("updates off", #"{"checkForUpdatesOnLaunch": false}"#),
        ("a key written twice", #"{"widgetScale": 1.5, "widgetScale": 0.5}"#),
        ("a size with no following key", #"{"widgetWidth": 500, "widgetHeight": 300}"#),
        ("half a size", #"{"widgetWidth": 500}"#),
        ("half a size, following off", #"{"widgetHeight": 300, "widgetSizeFollowsSessions": false}"#),
        ("a size below the minimum", #"{"widgetWidth": 150, "widgetHeight": 40, "widgetSizeFollowsSessions": true}"#),
        ("a size written as text", #"{"widgetWidth": "500", "widgetHeight": 300}"#),
        ("one coordinate of the place", #"{"widgetOriginX": 10}"#),
        ("a place off every screen", #"{"widgetOriginX": -99999.5, "widgetOriginY": 1e6}"#),
        ("only lockWidgetPosition off its default", #"{"lockWidgetPosition": true}"#),
        ("only lockWidgetSize off its default", #"{"lockWidgetSize": true}"#),
        ("only showsWidget off its default", #"{"showsWidget": false}"#),
        ("only showsFullScreenDot off its default", #"{"showsFullScreenDot": true}"#),
        ("only showsHeadlessRuns off its default", #"{"showsHeadlessRuns": true}"#),
        ("only listsSessionsInMenu off its default", #"{"listsSessionsInMenu": false}"#),
        ("only showsUsageLimitsInMenu off its default", #"{"showsUsageLimitsInMenu": true}"#),
        ("only showsMachineResourcesInMenu off its default", #"{"showsMachineResourcesInMenu": true}"#),
        ("only resources.enabled off its default", #"{"resources.enabled": true}"#),
        ("only resources.showsInMenu off its default", #"{"resources.showsInMenu": false}"#),
        ("only resources.showsInCard off its default", #"{"resources.showsInCard": false}"#),
        ("only widgetSizeFollowsSessions off its default", #"{"widgetSizeFollowsSessions": false}"#),
        (
            "a seeded file of an older version",
            #"{"widgetScale": 1, "showsWidget": true, "widgetWidth": 340, "widgetHeight": 84}"#
        ),
    ]

    func testFilesWrittenByHandReadAsRecorded() throws {
        var reads: [Read] = []
        for (name, text) in Self.handWritten {
            let stores = try stores(holding: text)
            let readable = (try? JSONDecoder().decode([String: JSONValue].self, from: Data(text.utf8))) != nil
            let read = readable ? Self.reading(stores) : nil
            stores.seed()
            reads.append(Read(name: name, text: text, read: read, seeded: Self.reading(stores)))
        }
        try compare(try Self.encoder.encode(reads), with: "reads.json")
    }

    // MARK: - Key order

    /// Measured on macOS 27.2: `JSONEncoder`'s `.sortedKeys` writes keys by Unicode scalar, which is byte order in
    /// UTF-8 — not UTF-16, not ignoring case, not by the numbers inside, not composed first. The
    /// keys differ by case, by a number inside, by an accent composed and decomposed, by
    /// punctuation and by plane, and are written through `PreferenceFile` as the app writes them.
    func testKeysAreWrittenInTheRecordedOrder() throws {
        let keys = [
            "b", "B", "a", "A", "key10", "key2", "key1", "Key1", "key01", "é", "e", "f", "z", "Z", "_x", "-x", ".x",
            "1", "10", "9", "a.b", "a-b", "a_b", "ab", "aB", "Ab", "ä", "ß", "ss", "日本", "😀", "~", "～", "\u{E000}",
            "o\u{308}", "p", "o",
        ]
        let stores = try stores()
        stores.preferences.replace(Dictionary(uniqueKeysWithValues: keys.map { ($0, JSONValue.bool(true)) }))
        // `"o\u{308}"` is `ö` decomposed: by bytes it goes before `p`, composed after it.
        let text = String(decoding: try Data(contentsOf: stores.file), as: UTF8.self)
        let written = text.split(separator: "\n").compactMap { line -> String? in
            guard let open = line.firstIndex(of: "\""),
                let close = line[line.index(after: open)...].firstIndex(of: "\"")
            else { return nil }
            return String(line[line.index(after: open)..<close])
        }
        XCTAssertEqual(Set(written), Set(keys))
        struct Order: Codable {
            let keys: [String]
            let written: [String]
        }
        try compare(try Self.encoder.encode(Order(keys: keys, written: written)), with: "key-order.json")
    }
}
