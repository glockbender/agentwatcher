import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import XCTest

@testable import AgentWatchApp

/// The two tabs of the app's window: what each does when it is opened and when it is left.
@MainActor
final class MainWindowTests: XCTestCase {
    private var refreshed = 0
    private var cameToSettings = 0

    private func makeWindow() throws -> MainWindowController {
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        addTeardownBlock { _ = host }
        let window = MainWindowController(
            settings: SettingsModel(
                themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
                rowLayouts: RowLayoutStore(preferences: preferences),
                shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil),
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }))
        window.refreshProjects = { [weak self] in self?.refreshed += 1 }
        window.cameToSettings = { [weak self] in self?.cameToSettings += 1 }
        return window
    }

    func testAPressOnATabOpensItAndMarksItsButton() throws {
        let window = try makeWindow()
        XCTAssertTrue(window.tabs.isCurrent(.projects).wrappedValue)

        window.tabs.isCurrent(.settings).wrappedValue = true
        XCTAssertTrue(window.tabs.isCurrent(.settings).wrappedValue)
        XCTAssertFalse(window.tabs.isCurrent(.projects).wrappedValue)
        XCTAssertEqual([refreshed, cameToSettings], [0, 1])

        window.tabs.isCurrent(.projects).wrappedValue = true
        XCTAssertEqual(window.tabs.current, .projects)
        XCTAssertEqual([refreshed, cameToSettings], [1, 1])
    }

    /// A toggle asks to be switched off when it is pressed again.
    func testAPressOnTheOpenTabChangesNothing() throws {
        let window = try makeWindow()
        window.tabs.isCurrent(.projects).wrappedValue = false
        XCTAssertEqual(window.tabs.current, .projects)
        XCTAssertEqual([refreshed, cameToSettings], [0, 0])
    }

    /// The pages of the settings that read the disk ask `isShown` first.
    func testTheSettingsAreShownOnlyWhileTheirTabIsOpen() throws {
        let window = try makeWindow()
        XCTAssertFalse(window.settings.isShown)
        window.choose(.settings)
        window.settings.go(.tooling)
        XCTAssertTrue(window.settings.isShowingTooling)
        window.choose(.projects)
        XCTAssertFalse(window.settings.isShown)
        XCTAssertFalse(window.settings.isShowingTooling)
    }

    /// The combination muted for a recording would stay dead behind the other tab.
    func testLeavingTheSettingsEndsARecordingOfTheShortcut() throws {
        let window = try makeWindow()
        window.choose(.settings)
        let recorder = ShortcutRecorderButton()
        window.settings.shortcutRecorder = recorder
        window.settings.startRecordingShortcut()
        XCTAssertTrue(window.settings.shortcuts.isMuted)
        window.choose(.projects)
        XCTAssertFalse(window.settings.shortcuts.isMuted)
    }

    func testEachTabKeepsItsPlace() throws {
        let window = try makeWindow()
        window.projects.scope = .profiles
        window.choose(.settings)
        window.settings.go(.resources)
        window.choose(.projects)
        XCTAssertEqual(window.projects.scope, .profiles)
        window.choose(.settings)
        XCTAssertEqual(window.settings.page, .resources)
        XCTAssertTrue(window.settings.canGoBack)
    }

    /// Behind the settings the chats are neither looked up nor read with Git.
    func testTheChatsAreFollowedOnlyOnTheirTab() throws {
        let window = try makeWindow()
        window.projects.update(
            [], folders: AgentFolders(home: FileManager.default.temporaryDirectory), claudeUsage: nil,
            readsTranscripts: false)
        defer { window.projects.stop() }
        XCTAssertTrue(window.followsProjects)
        window.choose(.settings)
        XCTAssertFalse(window.followsProjects)
    }

    /// The waiting list opens over another app's full screen. Put among ordinary windows there, the
    /// window would leave the screen under the pointer that pressed the tab.
    func testATabPressedOverAFullScreenKeepsTheWindowThereUntilItIsLeft() throws {
        let window = try makeWindow()
        let own = try XCTUnwrap(window.window)
        own.level = .floating
        own.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        window.choose(.settings)
        XCTAssertEqual(own.level, .floating)
        XCTAssertTrue(own.collectionBehavior.contains(.fullScreenAuxiliary))

        window.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification))
        XCTAssertEqual(own.level, .normal)
        XCTAssertEqual(own.collectionBehavior, [.moveToActiveSpace])
    }
}
