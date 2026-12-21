import AgentWatchCore
import AgentWatchTestSupport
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
/// again. The made-up rows at the top of Widget and Rows are read apart, into `samples`.
///
/// `AGENT_WATCH_RECORD_FIXTURES=SettingsWordsFixtureTests swift test --filter SettingsWordsFixtureTests`
/// writes it again.
@MainActor
final class SettingsWordsFixtureTests: XCTestCase {
    private static let fixture = FixtureFile.url("Settings/pages.json")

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

    /// One made-up row at the top of a page: what a screen reader calls it, the parts it draws in
    /// order (the lamp, the agent's icon and the gap among them, which say nothing), and every
    /// view in it that carries words, left to right.
    private struct SampleRow: Codable {
        let label: String?
        let parts: [String]
        let words: [Word]
    }

    private struct Samples: Codable {
        let page: String
        let state: String
        let rows: [SampleRow]
    }

    private struct Pages: Codable {
        let pages: [Shown]
        let choices: [Choice]
        let samples: [Samples]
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
        read(page, in: window).words
    }

    /// The page's words, and its made-up rows read apart from them.
    private static func read(_ page: SettingsPage, in window: Window) -> (words: [Word], rows: [SampleRow]) {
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
        var rows: [SampleRow] = []
        walk(hosting, parent: nil, into: &words, rows: &rows)
        return (words, rows)
    }

    private static func said(by object: NSObject) -> Word {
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
        return Word(
            role: role.prefix(1).lowercased() + role.dropFirst(),
            label: text("accessibilityLabel") ?? text("accessibilityTitle"), value: text("accessibilityValue"),
            help: text("accessibilityHelp"))
    }

    /// Everything a made-up row shows: each view on screen inside it, in the order it is laid
    /// out, and what its cell says when the view says nothing itself.
    private static func sample(_ row: HUDSessionRowView) -> SampleRow {
        var words: [(x: CGFloat, word: Word)] = []
        func visit(_ view: NSView) {
            for subview in view.subviews where !subview.isHidden && subview.alphaValue > 0 {
                // A control's cell is what a screen reader reads: its role, and its words when
                // the view has none of its own.
                var word = said(by: subview)
                if let cell = (subview as? NSControl)?.cell {
                    let read = said(by: cell)
                    word = Word(
                        role: read.role, label: word.label ?? read.label, value: word.value ?? read.value,
                        help: word.help ?? read.help)
                }
                if word.label != nil || word.value != nil || word.help != nil {
                    words.append((subview.convert(subview.bounds, to: row).minX, word))
                }
                // Once a control's cell has spoken, the views AppKit puts inside it to draw its
                // title are the same mark again.
                if !(subview is NSControl) { visit(subview) }
            }
        }
        row.layoutSubtreeIfNeeded()
        visit(row)
        // Left to right as drawn, whatever order the views were added in; a mark and its number
        // sit side by side, so the sort keeps the order of two at one edge.
        let drawn = words.enumerated().sorted { ($0.element.x, $0.offset) < ($1.element.x, $1.offset) }
        return SampleRow(
            label: row.accessibilityLabel(), parts: row.drawnParts.map(\.rawValue), words: drawn.map(\.element.word))
    }

    private static func walk(_ element: Any, parent: Word?, into words: inout [Word], rows: inout [SampleRow]) {
        guard let object = element as? NSObject else { return }
        if let row = object as? HUDSessionRowView {
            rows.append(sample(row))
            return
        }
        var word = said(by: object)
        // A help that repeats the word just before it says nothing new. SwiftUI gives a slider
        // the help of the field it sits in, after that field's label, on one macOS and not on
        // another, so the recorded words leave it out on both. Measured on macOS 26.7.3 with
        // Xcode 26.6 (the help is there) and macOS 27.2 with Xcode 27.2 (it is not).
        if let help = word.help, let last = words.last, help == last.label || help == last.value {
            word = Word(role: word.role, label: word.label, value: word.value, help: nil)
        }
        let says = word.label != nil || word.value != nil || word.help != nil
        // A text inside a text that says the same is one word on the screen.
        let repeats = parent.map { $0.label == word.label && $0.value == word.value } ?? false
        if says && !repeats { words.append(word) }
        if let outline = object as? NSOutlineView {
            for row in 0..<outline.numberOfRows {
                if let view = outline.rowView(atRow: row, makeIfNecessary: true) {
                    walk(view, parent: nil, into: &words, rows: &rows)
                }
            }
            return
        }
        let children =
            object.responds(to: NSSelectorFromString("accessibilityChildren"))
            ? (object.value(forKey: "accessibilityChildren") as? [Any]) ?? [] : []
        for child in children { walk(child, parent: says ? word : parent, into: &words, rows: &rows) }
        if children.isEmpty, let view = object as? NSView {
            for subview in view.subviews { walk(subview, parent: says ? word : parent, into: &words, rows: &rows) }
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
        (
            .widget,
            [
                unchanged,
                State(name: "one part") { $0.model.setLayout(RowLayout(parts: [.name])) },
            ]
                + SessionOrder.allCases.filter { $0 != .arrival }.map { order in
                    State(name: "ordered by \(order.rawValue)") { $0.settings.setSessionOrder(order) }
                }
        ),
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
        var samples: [Samples] = []
        for (page, states) in Self.pages {
            for state in states {
                let window = try window(version: state.version)
                state.change(window)
                let read = Self.read(page, in: window)
                shown.append(Shown(page: page.rawValue, title: page.title, state: state.name, words: read.words))
                // The made-up rows of the pages that show the pair: a working one and a finished one.
                if [.widget, .rows].contains(page) {
                    XCTAssertEqual(read.rows.count, 2, "\(page) \(state.name)")
                    samples.append(Samples(page: page.rawValue, state: state.name, rows: read.rows))
                }
            }
        }
        let data = try FixtureFile.encoder().encode(Pages(pages: shown, choices: try choices(), samples: samples))
        try FixtureFile.assertRecorded(data, at: Self.fixture, of: Self.self)
    }
}
