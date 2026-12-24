import AppKit
import XCTest

@testable import AgentWatchApp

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
        XCTAssertTrue(dock.closedLast === settings)
    }

    /// An app in the Dock cannot put a window over another app's full screen.
    func testAWindowOverAFullScreenTakesTheIconOnlyWhenItIsLeft() {
        let dock = DockPresence { [weak self] in self?.applied.append($0) }
        let settings = window()
        let waiting = window()
        dock.willShow(settings)
        dock.willShow(waiting, overFullScreen: true)
        XCTAssertEqual(applied, [.regular, .accessory])

        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: waiting)
        XCTAssertEqual(applied, [.regular, .accessory, .regular])

        dock.willShow(waiting, overFullScreen: true)
        waiting.close()
        XCTAssertEqual(applied, [.regular, .accessory, .regular, .accessory, .regular])
        settings.close()
        XCTAssertEqual(applied.last, .accessory)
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
