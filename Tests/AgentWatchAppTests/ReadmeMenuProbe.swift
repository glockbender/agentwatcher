import AgentWatchCore
import AgentWatchCoreBridge
import AppKit
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchLookup

/// The README's picture of the menu, taken from a real menu: the system draws most of a menu,
/// so no offscreen drawing can stand in for it.
///
///     MENU_RENDER_DIR=docs/images swift test --filter ReadmeMenuProbe
///
/// Puts an item in the menu bar, opens its menu over the sessions of `ReadmeShowcase` for
/// about a second, and takes only the menu's own window with `screencapture -l`, so nothing
/// else on the screen gets in. Keep the pointer away from where the menu opens: a line under it
/// is drawn highlighted. macOS asks once for Screen Recording permission for the app the
/// command runs from.
@MainActor
final class ReadmeMenuProbe: XCTestCase {
    func testTakeTheMenu() throws {
        guard let directory = ProcessInfo.processInfo.environment["MENU_RENDER_DIR"] else {
            throw XCTSkip("Set MENU_RENDER_DIR to take the README's picture of the menu")
        }
        // The menu opens on the display with the menu bar and is taken at that display's scale.
        guard NSScreen.main?.backingScaleFactor == 2 else {
            return XCTFail(
                "the main display draws at \(NSScreen.main?.backingScaleFactor ?? 0)x; make a Retina one main")
        }
        startApp()

        let settings = WidgetSettingsStore(preferences: try isolatedPreferences())
        for attention in SessionAttention.counted {
            settings.setMenuLists(attention, true)
        }
        var ordering = SessionOrdering()
        let host = FakeAppHost()
        host.sessions = ordering.order(
            ReadmeShowcase.sessions(), mode: .attention, blocks: SessionBlock.defaultOrder, now: ReadmeShowcase.now)
        host.attentionCounts = SessionAttentionCounts(sessions: host.sessions)
        settings.setShowsUsageLimitsInMenu(true)
        settings.setShowsMachineResourcesInMenu(true)
        host.usageLimits = ReadmeShowcase.usageLimits + [ReadmeShowcase.codexLimits]
        host.resourceReport = ReadmeShowcase.menuResourceReport
        let menu = StatusMenu(settings: settings, host: host, now: { ReadmeShowcase.now })
        // The icon installed the way `AppDelegate.applyMenuBarIcon` installs it.
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        let icon = MenuBarIconView()
        icon.onLengthChange = { item.length = $0 }
        let button = try XCTUnwrap(item.button)
        XCTAssertTrue(icon.show(MenuBarIconCell.cells(for: host.attentionCounts), as: .counts))
        button.addSubview(icon)
        if let length = icon.itemLength {
            item.length = length
        }
        icon.fill(button)
        item.menu = menu.menu
        defer { NSStatusBar.system.removeStatusItem(item) }

        let file = URL(fileURLWithPath: directory).appendingPathComponent("menu.png")
        var status: Int32?
        // In the common modes, because the open menu runs the loop in its tracking mode.
        let take = Timer(timeInterval: 1, repeats: false) { _ in
            MainActor.assumeIsolated {
                status = Self.capture(menuWindowOf: getpid(), to: file)
                menu.menu.cancelTracking()
            }
        }
        RunLoop.main.add(take, forMode: .common)
        item.button?.performClick(nil)
        XCTAssertEqual(status, 0, "screencapture failed; is Screen Recording allowed for this terminal?")
        try cropToTheMenu(file)
        print("took \(file.path)")
    }

    /// Projects & Recent in dark mode, over invented desktop chats. From a real window, because the
    /// sidebar is a material, which no offscreen drawing shows. The window stands past the edge of
    /// the screen and never takes the focus.
    func testTakeProjectsAndRecent() async throws {
        guard let directory = ProcessInfo.processInfo.environment["MENU_RENDER_DIR"] else {
            throw XCTSkip("Set MENU_RENDER_DIR to take the README's picture of Projects & Recent")
        }
        startApp()
        let preferences = try isolatedPreferences()
        let settings = WidgetSettingsStore(preferences: preferences)
        let host = FakeAppHost()
        let browser = MainWindowController(
            settings: SettingsModel(
                themes: ThemeStore(preferences: preferences, folder: nil), settings: settings,
                rowLayouts: RowLayoutStore(preferences: preferences),
                shortcuts: FakeShortcutRegistrar.controller(for: settings), host: host, version: nil),
            waitingChats: WaitingChatsModel(focus: { _ in .nothingRaised }, resetBeacon: { _ in }))
        browser.buildPages()
        let model = browser.projects
        defer { model.stop() }
        let chats = ReadmeShowcase.desktopChats()
        let folders = Dictionary(uniqueKeysWithValues: chats.map { ($0.session.id, $0.copy) })
        let copies = Dictionary(chats.map { ($0.copy.root, $0.copy) }, uniquingKeysWith: { first, _ in first })
        let link = try XCTUnwrap(URL(string: "claude://"))
        model.locateAll = { sessions, _, _ -> [String: ProjectSessionLocation] in
            Dictionary(
                uniqueKeysWithValues: sessions.map {
                    ($0.id, ProjectSessionLocation(link: link, directory: folders[$0.id]?.root))
                })
        }
        model.readCopy = { copies[$0] }
        model.update(
            chats.map(\.session), folders: AgentFolders(home: URL(fileURLWithPath: "/Users/someone")),
            claudeUsage: nil, readsTranscripts: false)
        let window = try XCTUnwrap(browser.window)
        // Drawn as the window in use, though it never takes the focus.
        Self.drawWindowsAsInUse()
        window.appearance = NSAppearance(named: .darkAqua)
        window.setContentSize(NSSize(width: 840, height: 400))
        let screen = try XCTUnwrap(NSScreen.screens.first { $0.backingScaleFactor == 2 }, "no Retina display")
        window.orderBack(nil)
        window.setFrameOrigin(NSPoint(x: screen.frame.maxX - 1, y: screen.frame.minY))
        defer { window.close() }
        // SwiftUI and the lookup of the chats only need the loop to turn.
        try await Task.sleep(for: .seconds(2))
        XCTAssertEqual(model.entries.count, chats.count)
        let file = URL(fileURLWithPath: directory).appendingPathComponent("projects.png")
        XCTAssertEqual(
            Self.capture(window: window.windowNumber, to: file), 0,
            "screencapture failed; is Screen Recording allowed for this terminal?")
        print("took \(file.path)")
    }

    /// For the rest of this process, which takes pictures and ends.
    private static func drawWindowsAsInUse() {
        let yes: @convention(block) (AnyObject) -> Bool = { _ in true }
        for name in ["isKeyWindow", "isMainWindow", "_hasActiveAppearance", "_hasKeyAppearance"] {
            if let method = class_getInstanceMethod(NSWindow.self, Selector((name))) {
                method_setImplementation(method, imp_implementationWithBlock(yes))
            }
        }
    }

    private func startApp() {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.finishLaunching()
    }

    /// The menu's window also holds a copy of the status item above the menu, drawn for a dark
    /// menu bar: white numbers that vanish on a light page. The README shows the icon on its
    /// own, so the picture starts where the menu does — the first opaque row down its middle.
    private func cropToTheMenu(_ file: URL) throws {
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(file as CFURL, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        let rep = NSBitmapImageRep(cgImage: image)
        let top = try XCTUnwrap(
            (0..<rep.pixelsHigh).first { (rep.colorAt(x: rep.pixelsWide / 2, y: $0)?.alphaComponent ?? 0) > 0.9 },
            "no opaque row: the capture holds no menu")
        let menu = try XCTUnwrap(
            image.cropping(to: CGRect(x: 0, y: top, width: image.width, height: image.height - top)))
        try XCTUnwrap(NSBitmapImageRep(cgImage: menu).representation(using: .png, properties: [:])).write(to: file)
    }

    /// The exit status of `screencapture` for this process's menu window, or -1 when no such
    /// window is on screen.
    private static func capture(menuWindowOf pid: pid_t, to file: URL) -> Int32 {
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        let menuLevel = Int(CGWindowLevelForKey(.popUpMenuWindow))
        guard
            let window = windows.first(where: {
                ($0[kCGWindowOwnerPID as String] as? pid_t) == pid
                    && ($0[kCGWindowLayer as String] as? Int) == menuLevel
            }),
            let number = window[kCGWindowNumber as String] as? Int
        else {
            return -1
        }
        return capture(window: number, to: file)
    }

    /// `-o` leaves the shadow out, so the corners stay transparent.
    private static func capture(window number: Int, to file: URL) -> Int32 {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        process.arguments = ["-x", "-o", "-l", String(number), file.path]
        let errors = Pipe()
        process.standardError = errors
        do {
            try process.run()
        } catch {
            return -1
        }
        process.waitUntilExit()
        if process.terminationStatus != 0 {
            print(
                "screencapture: \(String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self))")
        }
        return process.terminationStatus
    }
}
