import AppKit

/// The app's place in the Dock and in ⌘Tab: there while one of its ordinary windows is open, so a
/// window sent behind others has something to bring it back with, and gone with the last of them.
/// The widget, the beacon and the menu bar icon alone keep the app out of the Dock.
///
/// A window shown over another app's full screen waits with it until the person leaves that window:
/// for an app in the Dock macOS switches to the desktop instead of showing the window there
/// (measured on macOS 26.6.2).
@MainActor
final class DockPresence: NSObject {
    private let apply: (NSApplication.ActivationPolicy) -> Void
    /// The open windows, the one used last at the end.
    private(set) var open: [NSWindow] = []
    /// The window closed last: what a click on an icon kept in the Dock opens when none is open.
    private(set) weak var closedLast: NSWindow?
    private weak var overlay: NSWindow?
    private var inDock = false
    private var returning: (window: NSWindow, until: Date)?

    init(apply: @escaping (NSApplication.ActivationPolicy) -> Void = { NSApplication.shared.setActivationPolicy($0) }) {
        self.apply = apply
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(used), name: NSWindow.didBecomeKeyNotification, object: nil)
        center.addObserver(self, selector: #selector(left), name: NSWindow.didResignKeyNotification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(spaceChanged), name: NSWorkspace.activeSpaceDidChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(closed), name: NSWindow.willCloseNotification, object: nil)
    }

    /// Before the window is shown: the app has to be an ordinary one by the time it is activated,
    /// or the menu bar stays with the app that was active.
    func willShow(_ window: NSWindow, overFullScreen: Bool = false) {
        open.removeAll { $0 === window }
        open.append(window)
        overlay = overFullScreen ? window : nil
        update()
    }

    private func update() {
        let wanted = !open.isEmpty && overlay == nil
        guard wanted != inDock else { return }
        inDock = wanted
        apply(wanted ? .regular : .accessory)
    }

    /// A click on the Dock icon. Brings the window used last forward as it was left, and says
    /// whether there was one.
    func bringBack() -> Bool {
        guard let window = open.last else {
            return false
        }
        if window.isMiniaturized {
            window.deminiaturize(nil)
        }
        window.makeKeyAndOrderFront(nil)
        returning = (window, Date().addingTimeInterval(2))
        return true
    }

    /// A window left on another app's full screen stays there while macOS, for the click on the
    /// Dock icon, switches to the desktop: fetch it. Only right after the click, or the window
    /// would follow the person from one desktop to the next.
    @objc private func spaceChanged(_ notification: Notification) {
        guard let (window, until) = returning else { return }
        returning = nil
        if Date() < until, window.isVisible, !window.isOnActiveSpace {
            window.makeKeyAndOrderFront(nil)
        }
    }

    @objc private func used(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, let index = open.firstIndex(where: { $0 === window })
        else { return }
        open.append(open.remove(at: index))
    }

    @objc private func left(_ notification: Notification) {
        guard let overlay, notification.object as? NSWindow === overlay else { return }
        self.overlay = nil
        update()
    }

    @objc private func closed(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, open.contains(where: { $0 === window }) else { return }
        open.removeAll { $0 === window }
        closedLast = window
        if overlay === window {
            overlay = nil
        }
        update()
    }
}

/// The menus an app in the Dock has in the menu bar. Quit has no shortcut on purpose: ⌘Q meant for
/// a window would take the widget and the watching away with it. There is no Hide either, which
/// would leave the window as hard to find as before.
@MainActor
enum MainMenu {
    static func make(settings: Selector, target: AnyObject) -> NSMenu {
        let bar = NSMenu()
        let app = submenu("Agent Watch", in: bar)
        app.addItem(withTitle: "Settings…", action: settings, keyEquivalent: ",").target = target
        app.addItem(.separator())
        app.addItem(withTitle: "Quit Agent Watch", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")

        let edit = submenu("Edit", in: bar)
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")

        let window = submenu("Window", in: bar)
        window.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        window.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        return bar
    }

    private static func submenu(_ title: String, in bar: NSMenu) -> NSMenu {
        let menu = NSMenu(title: title)
        bar.addItem(withTitle: title, action: nil, keyEquivalent: "").submenu = menu
        return menu
    }
}
