import AppKit
import XCTest

@testable import AgentWatchApp

@MainActor private final class Answer: NSObject, NSWindowDelegate {
    private let mayClose: Bool
    private(set) var asked = 0

    init(_ mayClose: Bool) { self.mayClose = mayClose }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        asked += 1
        return mayClose
    }
}

@MainActor private final class AppState {
    var isActive = true
}

@MainActor
final class DockPresenceTests: XCTestCase {
    private var applied: [NSApplication.ActivationPolicy] = []

    func testTheDockIconComesWithTheFirstWindowAndGoesWithTheLast() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let projects = window()
        let settings = window()

        dock.willShow(projects)
        dock.willShow(settings)
        dock.willShow(projects)
        XCTAssertEqual(applied, [.regular])

        projects.close()
        XCTAssertEqual(applied, [.regular])
        settings.close()
        XCTAssertEqual(applied, [.regular, .accessory])

        dock.willShow(projects)
        XCTAssertEqual(applied, [.regular, .accessory, .regular])
    }

    func testTheWidgetAndOtherPanelsDoNotCount() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let panel = window()
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: panel)
        panel.close()
        XCTAssertEqual(applied, [])
        XCTAssertFalse(dock.bringBack())
    }

    func testTheWindowUsedLastComesBack() {
        let dock = DockPresence { _ in }
        let projects = window()
        let settings = window()
        dock.willShow(projects)
        dock.willShow(settings)
        XCTAssertTrue(dock.open.last === settings)

        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: projects)
        XCTAssertTrue(dock.open.last === projects)

        projects.close()
        XCTAssertTrue(dock.open.last === settings)

        settings.close()
        XCTAssertFalse(dock.bringBack())
    }

    /// An update offer or the event log, opened from the settings.
    func testAnotherWindowUsedBesideTheSettingsKeepsTheIconUntilItCloses() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let settings = window()
        let offer = window()
        dock.willShow(settings)
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: offer)
        XCTAssertTrue(dock.open.last === offer)

        settings.close()
        XCTAssertEqual(applied, [.regular])
        offer.close()
        XCTAssertEqual(applied, [.regular, .accessory])
    }

    /// An app in the Dock cannot put a window over another app's full screen.
    func testAWindowOverAFullScreenTakesTheIconOnlyWhenTheAppIsLeft() async throws {
        let app = AppState()
        let dock = DockPresence(apply: { [weak self] in self?.applied.append($0) }, isActive: { app.isActive })
        let settings = window()
        let waiting = window()
        dock.willShow(settings)
        dock.willShow(waiting, overFullScreen: true)
        XCTAssertEqual(applied, [.regular, .accessory])

        // Going out of the Dock deactivates the app for an instant.
        NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: nil)
        try await Task.sleep(for: .seconds(0.5))
        XCTAssertEqual(applied, [.regular, .accessory])

        var left = 0
        dock.onLeft = { left += 1 }
        app.isActive = false
        NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: nil)
        try await Task.sleep(for: .seconds(0.5))
        XCTAssertEqual(applied, [.regular, .accessory, .regular])
        XCTAssertEqual(left, 1)

        dock.willShow(waiting, overFullScreen: true)
        app.isActive = true
        waiting.close()
        try await Task.sleep(for: .seconds(0.5))
        XCTAssertEqual(applied, [.regular, .accessory, .regular, .accessory], "Settings are on the desktop")
        app.isActive = false
        NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: nil)
        try await Task.sleep(for: .seconds(0.5))
        XCTAssertEqual(applied, [.regular, .accessory, .regular, .accessory, .regular])
        settings.close()
        XCTAssertEqual(applied.last, .accessory)
    }

    func testTheLastWindowClosedIsSaidOnce() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        var said = 0
        dock.onEmpty = { [weak self] in
            XCTAssertEqual(self?.applied.last, .accessory)
            said += 1
        }
        let settings = window()
        let projects = window()
        dock.willShow(settings)
        dock.willShow(projects)
        settings.close()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(said, 0)
        projects.close()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(said, 1)

        let others = [window(), window()]
        others.forEach { dock.willShow($0) }
        dock.closeWindows()
        XCTAssertEqual(dock.open, [])
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(said, 2, "both closed in one go")
    }

    /// Only the Dock's own request closes the windows and leaves the app running: taken for it, a
    /// log-out would be refused, and an update would never be installed.
    func testOnlyTheDocksRequestToQuitIsTakenForTheWindows() {
        func isAsked(_ id: AEEventID = kAEQuitApplication, by sender: String?) -> Bool {
            DockPresence.isTheDocksQuit(kCoreEventClass, id, from: sender)
        }
        XCTAssertTrue(isAsked(by: "com.apple.dock"))
        XCTAssertFalse(isAsked(by: "com.apple.loginwindow"))
        XCTAssertFalse(isAsked(by: nil))
        XCTAssertFalse(isAsked(kAEReopenApplication, by: "com.apple.dock"))
        XCTAssertFalse(DockPresence.isAskedByTheDock(nil), "The app's own menus send no request")
    }

    func testQuitInTheDockClosesTheWindowsAndTakesTheIconAway() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let main = window()
        let log = window()
        dock.willShow(main)
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: log)
        dock.closeWindows()
        XCTAssertEqual(dock.open, [])
        XCTAssertEqual(applied, [.regular, .accessory])
    }

    /// Sparkle's offer ends its update session when the window is asked whether it may close.
    func testQuitInTheDockAsksEachWindowBeforeClosingIt() {
        let dock = DockPresence { _ in }
        let offer = window()
        let busy = window()
        let willing = Answer(true)
        let unwilling = Answer(false)
        offer.delegate = willing
        busy.delegate = unwilling
        dock.willShow(offer)
        dock.willShow(busy)
        dock.closeWindows()
        XCTAssertEqual([willing.asked, unwilling.asked], [1, 1])
        XCTAssertEqual(dock.open, [busy])
    }

    func testTheListGivesWayToAChatChosenOverAFullScreenOnly() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let list = window()
        dock.willShow(list)
        XCTAssertFalse(dock.finished(list))
        XCTAssertEqual(dock.open, [list])

        dock.willShow(list, overFullScreen: true)
        XCTAssertFalse(dock.finished(nil))
        XCTAssertEqual(dock.open, [list])
        XCTAssertTrue(dock.finished(list))
        XCTAssertEqual(dock.open, [])
    }

    /// ⌘Q pressed for a window must not end the watching.
    func testQuitHasNoShortcut() throws {
        let menu = MainMenu.make(settings: #selector(NSText.copy(_:)), target: self)
        let app = try XCTUnwrap(menu.items.first?.submenu)
        let quit = try XCTUnwrap(app.items.first { $0.action == #selector(NSApplication.terminate(_:)) })
        XCTAssertEqual(quit.keyEquivalent, "")
    }

    private func window() -> NSWindow {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled, .closable],
            backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        return window
    }
}
