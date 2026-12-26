import AgentWatchCore
import AppKit
import XCTest

@testable import AgentWatchApp

/// The settings window as a whole: what it holds while closed, and what leaving a page ends.
@MainActor
final class SettingsWindowTests: XCTestCase {
    /// The order the owner chose; Diagnostics, which they did not place, stays last.
    func testTheSidebarListsThePagesInTheChosenOrder() {
        XCTAssertEqual(
            SettingsPage.sidebar.map(\.title),
            [
                "General", "Tooling", "Git Protection", "Working Copies", "Appearance", "Menu Bar", "Waiting Beacon",
                "Widget", "Resources", "Diagnostics",
            ]
        )
    }

    /// Closed, the window holds no pages; opened again, it builds them, on the page it was on.
    func testTheSettingsWindowLetsGoOfItsPagesWhenItCloses() throws {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        addTeardownBlock { _ = host }
        let controller = MainWindowController(
            settings: SettingsModel(
                themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
                rowLayouts: RowLayoutStore(preferences: preferences),
                shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil),
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }))
        controller.buildPages()
        controller.settings.go(.theme)
        XCTAssertTrue(controller.hasPages)

        controller.windowWillClose(Notification(name: NSWindow.willCloseNotification))
        nextTurn()

        XCTAssertFalse(controller.hasPages)
        controller.buildPages()
        XCTAssertTrue(controller.hasPages)
        XCTAssertEqual(controller.settings.page, .theme)
    }

    /// Without it, opened once on the desktop, the window takes the person off a full screen.
    func testTheSettingsWindowComesToTheDesktopItIsOpenedFrom() throws {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        addTeardownBlock { _ = host }
        let controller = MainWindowController(
            settings: SettingsModel(
                themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
                rowLayouts: RowLayoutStore(preferences: preferences),
                shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil),
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }))
        XCTAssertEqual(controller.window?.collectionBehavior.contains(.moveToActiveSpace), true)
    }

    /// The settings window lets go of its pages when it closes; a guide followed beside a
    /// terminal is still on its step when the window opens again.
    func testTheGuideOutlivesTheClosedWindow() throws {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        host.toolingReading = ToolingFacts(
            hookState: { _ in .absent }, hooksPath: { _ in "" },
            senderPath: "", senderIsTiedToThisBuild: false)
        addTeardownBlock { _ = host }
        let controller = MainWindowController(
            settings: SettingsModel(
                themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
                rowLayouts: RowLayoutStore(preferences: preferences),
                shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil),
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }))
        controller.buildPages()
        controller.settings.go(.tooling)
        controller.settings.tooling.pageOpened()
        controller.settings.tooling.choose(.claude)

        controller.windowWillClose(Notification(name: NSWindow.willCloseNotification))
        nextTurn()
        XCTAssertFalse(controller.hasPages)
        controller.buildPages()

        XCTAssertEqual(controller.settings.tooling.journey?.step, .connect)
        XCTAssertEqual(controller.settings.tooling.journey?.source, .claude)
    }

    /// The button may go with its page before anything tells it to stop; the combination it
    /// muted is heard again all the same.
    func testARecordingWhoseButtonWentLeavesNothingMuted() throws {
        let (model, shortcuts) = try makeModel()
        model.go(.general)
        // AppKit may hand the button to the autorelease pool while it starts recording; the
        // button is gone only once that pool drains, as it does after each event in the app.
        autoreleasepool {
            let recorder = ShortcutRecorderButton()
            model.shortcutRecorder = recorder
            model.startRecordingShortcut()
        }
        XCTAssertNil(model.shortcutRecorder)
        XCTAssertTrue(shortcuts.isMuted)

        model.go(.widget)

        XCTAssertFalse(shortcuts.isMuted)
    }

    private func makeModel() throws -> (SettingsModel, WidgetShortcutController) {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        addTeardownBlock { _ = host }
        let shortcuts = FakeShortcutRegistrar.controller(for: settings)
        let model = SettingsModel(
            themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
            rowLayouts: RowLayoutStore(preferences: preferences), shortcuts: shortcuts, host: host, version: nil)
        return (model, shortcuts)
    }

    /// A bound on a hang and nothing else: ten seconds ran out on a machine at a load of 45,
    /// where the whole test takes two on its own.
    private func nextTurn() {
        let done = expectation(description: "the main queue has run what it held")
        DispatchQueue.main.async { done.fulfill() }
        wait(for: [done], timeout: 60)
    }
}
