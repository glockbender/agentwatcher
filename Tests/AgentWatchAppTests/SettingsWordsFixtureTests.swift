import AgentWatchCore
import AppKit
import SwiftUI
import XCTest

@testable import AgentWatchApp

/// The Swift side of `Fixtures/Settings/pages.json`: the words the settings window prints on
/// its pages — headings, labels, footnotes, the words in lists and the text a pointer reads on
/// hover — as a screen reader gets them, and what each pop-up shows for every choice it offers.
/// The Rust core holds some of these words and checks them against this file
/// (`tests/settings_words.rs`); `docs/rust-core-settings.md` names the module each of the rest
/// belongs to.
///
/// Read through Accessibility rather than out of the source: the words on a page are what
/// SwiftUI drew, labels joined with their notes and numbers formatted. A pop-up's menu is built
/// only when it opens, so its choices are read one at a time, each picked and the page read
/// again. The made-up rows at the top of a page are the widget's own and are left out.
///
/// `AGENT_WATCH_RECORD_FIXTURES=1 swift test --filter SettingsWordsFixtureTests` writes it again.
@MainActor
final class SettingsWordsFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Settings/pages.json")

    private struct Word: Codable, Equatable {
        let role: String
        let label: String?
        let value: String?
        let help: String?
    }

    private struct Shown: Codable {
        let page: String
        let title: String
        let state: String
        let words: [Word]
    }

    /// What one pop-up shows for each of its choices, in the order it offers them.
    private struct Choice: Codable {
        let page: String
        let control: String
        let shown: [String]
    }

    private struct Pages: Codable {
        let pages: [Shown]
        let choices: [Choice]
    }

    private struct Window {
        let model: SettingsModel
        let settings: WidgetSettingsStore
        let host: FakeAppHost
    }

    override func setUp() async throws {
        // SwiftUI builds its accessibility elements for a client that asks for them; this
        // attribute is what an assistive application sets. The setter is called by name: its
        // Swift spelling is deprecated, and nothing else sets an attribute AppKit does not list.
        await Self.setEnhancedUserInterface(true)
    }

    // Off again, so the tests after these do not run with SwiftUI building elements for nobody.
    override func tearDown() async throws {
        await Self.setEnhancedUserInterface(false)
    }

    private static func setEnhancedUserInterface(_ on: Bool) async {
        await MainActor.run {
            _ = NSApplication.shared.perform(
                NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: NSNumber(value: on),
                with: "AXEnhancedUserInterface")
        }
    }

    private func window(version: String? = "1.2.3") throws -> Window {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("AgentWatchThemes.\(UUID().uuidString)", isDirectory: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let host = FakeAppHost()
        let model = SettingsModel(
            themes: ThemeStore(preferences: preferences, folder: folder), settings: settings,
            rowLayouts: RowLayoutStore(preferences: preferences),
            shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: version)
        return Window(model: model, settings: settings, host: host)
    }

    private static func view(of page: SettingsPage, in window: Window) -> AnyView {
        let model = window.model
        switch page {
        case .general: return AnyView(GeneralPane(model: model))
        case .menuBar: return AnyView(MenuBarPane(model: model))
        case .waitingBeacon: return AnyView(WaitingBeaconPane(model: model))
        case .widget: return AnyView(WidgetPane(model: model))
        case .rows: return AnyView(RowPane(model: model))
        case .order: return AnyView(OrderPane(model: model))
        case .appearance: return AnyView(AppearancePane(model: model))
        default: preconditionFailure("\(page) is not recorded")
        }
    }

    /// Every word on the page, in the order a screen reader walks it.
    private static func words(of page: SettingsPage, in window: Window) -> [Word] {
        let hosting = NSHostingView(rootView: view(of: page, in: window).formStyle(.grouped))
        hosting.frame = NSRect(x: 0, y: 0, width: 570, height: 2400)
        let panel = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        defer { panel.close() }
        panel.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        // SwiftUI fills a form in, and then its accessibility elements, over a few turns of the
        // run loop.
        RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        _ = hosting.accessibilityChildren()
        RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        var words: [Word] = []
        walk(hosting, parent: nil, into: &words)
        return words
    }

    private static func walk(_ element: Any, parent: Word?, into words: inout [Word]) {
        guard let object = element as? NSObject, !(object is HUDSessionRowView) else { return }
        func text(_ name: String) -> String? {
            guard object.responds(to: NSSelectorFromString(name)) else { return nil }
            switch object.value(forKey: name) {
            case let text as String: return text.isEmpty ? nil : text
            case let text as NSAttributedString: return text.string.isEmpty ? nil : text.string
            case let number as NSNumber: return number.stringValue
            default: return nil
            }
        }
        let role = text("accessibilityRole").map { $0.hasPrefix("AX") ? String($0.dropFirst(2)) : $0 } ?? ""
        let word = Word(
            role: role.prefix(1).lowercased() + role.dropFirst(),
            label: text("accessibilityLabel") ?? text("accessibilityTitle"), value: text("accessibilityValue"),
            help: text("accessibilityHelp"))
        let says = word.label != nil || word.value != nil || word.help != nil
        // A text inside a text that says the same is one word on the screen.
        let repeats = parent.map { $0.label == word.label && $0.value == word.value } ?? false
        if says && !repeats { words.append(word) }
        if let outline = object as? NSOutlineView {
            for row in 0..<outline.numberOfRows {
                if let view = outline.rowView(atRow: row, makeIfNecessary: true) {
                    walk(view, parent: nil, into: &words)
                }
            }
            return
        }
        let children =
            object.responds(to: NSSelectorFromString("accessibilityChildren"))
            ? (object.value(forKey: "accessibilityChildren") as? [Any]) ?? [] : []
        for child in children { walk(child, parent: says ? word : parent, into: &words) }
        if children.isEmpty, let view = object as? NSView {
            for subview in view.subviews { walk(subview, parent: says ? word : parent, into: &words) }
        }
    }

    /// What the pop-up `control` shows: the one that carries the name as its own label, else the
    /// first after the caption or switch that names it — the counters' menu has no name of its own.
    private static func shown(_ control: String, in words: [Word]) -> String? {
        let menus = ["popUpButton", "menuButton"]
        if let own = words.first(where: { menus.contains($0.role) && $0.label == control }) {
            return own.value
        }
        guard
            let start = words.firstIndex(where: {
                !menus.contains($0.role) && ($0.label == control || $0.value == control)
            })
        else {
            return nil
        }
        // A pop-up says its choice as its value; a menu button, as its title.
        let control = words[start...].first { menus.contains($0.role) }
        return control?.value ?? control?.label
    }

    // MARK: - The pages

    private struct State {
        let name: String
        var version: String? = "1.2.3"
        var change: (Window) -> Void = { _ in }
    }

    private static let unchanged = State(name: "a fresh file")

    private static let pages: [(SettingsPage, [State])] = [
        (
            .general,
            [
                // Not a development build: the test process is not one, so only the version goes.
                unchanged, State(name: "no version", version: nil),
                State(name: "transcripts not read") { $0.settings.setTranscriptPollInterval(nil) },
            ]
        ),
        (
            .menuBar,
            [
                unchanged,
                State(name: "resource monitoring on") { window in
                    window.host.watchesResources = true
                    window.model.refresh()
                },
            ]
        ),
        (.waitingBeacon, [unchanged]),
        (.widget, [unchanged]),
        (
            .rows,
            [
                unchanged,
                State(name: "one part") { $0.model.setLayout(RowLayout(parts: [.name])) },
                State(name: "resource monitoring on, its part shown") { window in
                    window.host.watchesResources = true
                    window.model.refresh()
                    window.model.setLayout(RowLayout.standard.changing(parts: RowLayout.standard.parts + [.resources]))
                },
            ]
        ),
        (
            .order,
            SessionOrder.allCases.map { order in
                State(name: "ordered by \(order.rawValue)") { $0.settings.setSessionOrder(order) }
            } + [
                State(name: "blocks reversed") {
                    $0.settings.setSessionBlockOrder([.closed, .broken, .inactive, .active])
                }
            ]
        ),
        (.appearance, [unchanged]),
    ]

    /// The standard row with every part that can give way in it, so each can be picked.
    private static let everyPartGivingWay = RowLayout.standard.changing(
        parts: RowLayout.standard.parts + [.project, .branch, .model, .thread])

    private func choices() throws -> [Choice] {
        var choices: [Choice] = []
        func record(_ page: SettingsPage, _ control: String, _ picks: [(Window) -> Void]) throws {
            var shown: [String] = []
            for pick in picks {
                let window = try window()
                pick(window)
                shown.append(try XCTUnwrap(Self.shown(control, in: Self.words(of: page, in: window)), control))
            }
            choices.append(Choice(page: page.rawValue, control: control, shown: shown))
        }
        try record(
            .general, "Closed sessions",
            WidgetSettingsStore.offeredClosedSessionRetentions.map { retention in
                { $0.settings.setClosedSessionRetention(retention) }
            })
        try record(
            .general, "Read transcripts",
            WidgetSettingsStore.offeredTranscriptPollIntervals.map { interval in
                { $0.settings.setTranscriptPollInterval(interval) }
            })
        try record(
            .waitingBeacon, "Show in",
            [WaitingBeaconScope.fullScreenOnly, .allModes].map { scope in
                { $0.settings.setWaitingBeaconScope(scope) }
            })
        try record(
            .waitingBeacon, "Corner",
            ["topLeft", "topRight"].map { corner in
                { $0.model.changeTheme { $0.timing.dot.corner = corner } }
            })
        try record(
            .appearance, "Size",
            WidgetSettingsStore.offeredScales.map { scale in
                { $0.settings.setScale(scale) }
            })
        try record(
            .rows, "When the widget is narrow, shorten",
            Self.everyPartGivingWay.parts.filter(\.canGiveWay).map { part in
                { $0.model.setLayout(Self.everyPartGivingWay.changing(flexible: part)) }
            })
        for part in RowPart.allCases where !part.variantTitles.isEmpty {
            try record(
                .rows, part.settingsName,
                part.variantTitles.indices.map { index in
                    { $0.model.setLayout(RowPartText.layout($0.model.layout, choosing: index, for: part)) }
                })
        }
        try record(
            .rows, "Counters",
            [Set(ActivityKind.allCases), [ActivityKind.allCases[0]], Set(ActivityKind.allCases.prefix(2))].map {
                kinds in
                { $0.model.setLayout($0.model.layout.changing(counterKinds: kinds)) }
            })
        return choices
    }

    func testThePagesSayTheRecordedWords() throws {
        var shown: [Shown] = []
        for (page, states) in Self.pages {
            for state in states {
                let window = try window(version: state.version)
                state.change(window)
                shown.append(
                    Shown(
                        page: page.rawValue, title: page.title, state: state.name,
                        words: Self.words(of: page, in: window)))
            }
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        let data = try encoder.encode(Pages(pages: shown, choices: try choices()))
        if ProcessInfo.processInfo.environment["AGENT_WATCH_RECORD_FIXTURES"] == "1" {
            try data.write(to: Self.fixture)
            return
        }
        XCTAssertEqual(
            String(decoding: data, as: UTF8.self), try String(contentsOf: Self.fixture, encoding: .utf8))
    }
}
