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
        settle()
        XCTAssertEqual(own.level, .normal)
        XCTAssertEqual(own.collectionBehavior, [.moveToActiveSpace])
    }

    /// The editor of a rule takes the focus from the window it belongs to.
    func testAnEditorOfItsOwnKeepsTheWindowOverTheFullScreen() throws {
        let window = try makeWindow()
        let own = WindowWithAnEditor()
        window.window = own
        own.level = .floating
        window.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification))
        settle()
        XCTAssertEqual(own.level, .floating)

        window.joinOrdinaryWindows()
        XCTAssertEqual(own.level, .normal, "the person went to another app")
    }

    /// What was typed in an editor is gone with the page under it.
    func testATabDoesNotTurnUnderAnOpenEditor() throws {
        let window = try makeWindow()
        window.choose(.settings)
        let own = WindowWithAnEditor()
        window.window = own
        window.choose(.projects)
        XCTAssertEqual(window.tabs.current, .settings)
        XCTAssertTrue(window.settings.isShown)
        XCTAssertEqual(refreshed, 0)

        own.editor = nil
        window.choose(.projects)
        XCTAssertEqual(window.tabs.current, .projects)
    }

    /// `Start at Login` in the menu brings the General page when macOS refuses.
    func testAPageDoesNotTurnUnderAnOpenEditor() throws {
        let window = try makeWindow()
        window.settings.go(.gitProtection)
        window.choose(.settings)
        let own = WindowWithAnEditor()
        window.window = own
        window.turn(to: .general)
        XCTAssertEqual(window.settings.page, .gitProtection)

        own.editor = nil
        window.turn(to: .general)
        XCTAssertEqual(window.settings.page, .general)
    }

    /// The scan outlives the page: its report is there on the way back.
    func testTheWorkingCopiesKeepTheirScan() throws {
        let window = try makeWindow()
        window.choose(.settings)
        let folder = FileManager.default.temporaryDirectory
        window.settings.workingCopies.choose(.success(folder))
        window.choose(.projects)
        window.choose(.settings)
        XCTAssertEqual(window.settings.workingCopies.selectedFolder, folder)
    }

    /// The beacon turns the open settings to the waiting chats, and the window closes once one is
    /// chosen.
    func testTheSettingsComeBackAfterAWaitingChatIsChosen() throws {
        _ = NSApplication.shared
        let window = try makeWindow()
        window.window = WindowNeverShown(
            contentRect: NSRect(x: 0, y: 0, width: 840, height: 560), styleMask: [.titled], backing: .buffered,
            defer: true)
        window.choose(.settings)

        window.presentProjects(filter: .waiting, on: nil)
        XCTAssertEqual(window.tabs.current, .projects)
        window.presentProjects(filter: .waiting, on: nil)
        window.returnToSettings()
        XCTAssertEqual(window.tabs.current, .settings, "the beacon pressed twice")

        window.presentProjects(filter: .waiting, on: nil)
        window.choose(.settings)
        window.choose(.projects)
        window.returnToSettings()
        XCTAssertEqual(window.tabs.current, .projects, "the person turned the tab since")

        window.choose(.settings)
        window.presentProjects(filter: .all, on: nil)
        window.returnToSettings()
        XCTAssertEqual(window.tabs.current, .projects, "asked for by the person, not by the beacon")
    }

    /// Until everything the window left for later on the main queue has run. A fixed moment was too
    /// short on a busy machine.
    private func settle() {
        let reached = expectation(description: "the main queue got here")
        DispatchQueue.main.async { reached.fulfill() }
        wait(for: [reached], timeout: 30)
    }
}

/// A window with a sheet on it, without showing either.
private final class WindowWithAnEditor: NSWindow {
    var editor: NSWindow? = NSWindow()
    override var attachedSheet: NSWindow? { editor }
}

/// A window that counts as open and never comes on screen.
private final class WindowNeverShown: NSWindow {
    override var isVisible: Bool { true }
    override func makeKeyAndOrderFront(_ sender: Any?) {}
    override func orderFront(_ sender: Any?) {}
}
