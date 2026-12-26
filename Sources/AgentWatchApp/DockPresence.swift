import AppKit

/// The app's place in the Dock and in ⌘Tab: there while one of its ordinary windows is open, so a
/// window sent behind others has something to bring it back with, and gone with the last of them.
/// The widget, the beacon and the menu bar icon alone keep the app out of the Dock.
///
/// A window shown over another app's full screen waits with it until the person goes to another app:
/// for an app in the Dock macOS switches to the desktop instead of showing the window there
/// (measured on macOS 26.6.2).
@MainActor
final class DockPresence: NSObject {
    private let isActive: @MainActor () -> Bool
    private let apply: @MainActor (NSApplication.ActivationPolicy) -> Void
    /// The open windows, the one used last at the end. An update offer or the event log joins them
    /// when it is used while one of the others is open.
    private(set) var open: [NSWindow] = []
    /// The window over another app's full screen, and whether the app is still out of the Dock for
    /// it. The second outlives the first: back in the Dock while it is active, the app would take
    /// the person to the desktop.
    private weak var overlay: NSWindow?
    private var staysOut = false
    private var inDock = false
    /// Said a moment after the last of the windows has closed, with the app out of the Dock again.
    var onEmpty: (@MainActor () -> Void)?
    /// The person went to another app from a window over a full screen.
    var onLeft: (@MainActor () -> Void)?
    private var returning: (window: NSWindow, until: Date)?

    init(
        apply: @escaping @MainActor (NSApplication.ActivationPolicy) -> Void = DockPresence.applyToTheApp,
        isActive: @escaping @MainActor () -> Bool = { NSApplication.shared.isActive }
    ) {
        self.isActive = isActive
        self.apply = apply
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(used), name: NSWindow.didBecomeKeyNotification, object: nil)
        center.addObserver(
            self, selector: #selector(left), name: NSApplication.didResignActiveNotification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(spaceChanged), name: NSWorkspace.activeSpaceDidChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(closed), name: NSWindow.willCloseNotification, object: nil)
    }

    private static func applyToTheApp(_ policy: NSApplication.ActivationPolicy) {
        NSApplication.shared.setActivationPolicy(policy)
        if policy == .regular {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { takeMenuBar() }
        }
    }

    /// An app that has just become an ordinary one is activated without its menu bar: the one of
    /// the app before stays, whatever the order and the pauses between the calls (measured on
    /// macOS 26.6.2). Only a second activation, coming from another app, brings it, and the Dock is
    /// the one with no window to flash and no other Space to switch to.
    private static func takeMenuBar() {
        guard NSApplication.shared.isActive,
            NSWorkspace.shared.menuBarOwningApplication?.processIdentifier != ProcessInfo.processInfo.processIdentifier
        else { return }
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first?.activate()
        DispatchQueue.main.async { NSApplication.shared.activate(ignoringOtherApps: true) }
    }

    /// Before the window is shown, so that the app is an ordinary one by the time it is activated.
    func willShow(_ window: NSWindow, overFullScreen: Bool = false) {
        open.removeAll { $0 === window }
        open.append(window)
        overlay = overFullScreen ? window : nil
        staysOut = overFullScreen
        update()
    }

    private func update() {
        let wanted = !open.isEmpty && !staysOut
        guard wanted != inDock else { return }
        inDock = wanted
        apply(wanted ? .regular : .accessory)
    }

    /// A chat was chosen in this window. Over a full screen the window would keep covering it: it is
    /// closed, and the answer says so.
    func finished(_ window: NSWindow?) -> Bool {
        guard let overlay, overlay === window else { return false }
        overlay.close()
        return true
    }

    /// Whether this request to quit came from the Dock: Quit in the icon's menu, or Q in ⌘Tab. The
    /// request names the program that sent it (measured on macOS 26.6.2 for the Dock's own request).
    /// Any other sender is obeyed, the log-out among them.
    static func isAskedByTheDock(_ event: NSAppleEventDescriptor?) -> Bool {
        guard let event else { return false }
        let sender = event.attributeDescriptor(forKeyword: AEKeyword(keySenderPIDAttr))?.int32Value
        return isTheDocksQuit(
            event.eventClass, event.eventID,
            from: sender.flatMap { NSRunningApplication(processIdentifier: $0)?.bundleIdentifier })
    }

    static func isTheDocksQuit(_ kind: AEEventClass, _ id: AEEventID, from sender: String?) -> Bool {
        kind == kCoreEventClass && id == kAEQuitApplication && sender == "com.apple.dock"
    }

    /// Closes the windows the icon stands for. One that offers no close button, such as an update
    /// being installed, is left to finish. Each window is asked first, as its own close button does:
    /// Sparkle ends an offer in that question, and unasked it would never check for updates again.
    func closeWindows() {
        for window in open where window.styleMask.contains(.closable) {
            if window.delegate?.windowShouldClose?(window) ?? true { window.close() }
        }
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
        guard let window = notification.object as? NSWindow, !open.isEmpty else { return }
        let isOrdinary =
            window.styleMask.contains(.titled) && !(window is NSPanel) && window.sheetParent == nil
        guard isOrdinary || open.contains(where: { $0 === window }) else { return }
        open.removeAll { $0 === window }
        open.append(window)
    }

    /// Asked again a moment later: becoming an accessory app deactivates it for an instant, while the
    /// window is still on its way.
    @objc private func left() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
            guard let self, staysOut, !isActive() else { return }
            overlay = nil
            staysOut = false
            update()
            onLeft?()
        }
    }

    @objc private func closed(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, open.contains(where: { $0 === window }) else { return }
        open.removeAll { $0 === window }
        update()
        left()
        // Said by the last of them alone: Quit in the Dock closes several at once.
        guard open.isEmpty else { return }
        // Later, for the reason `left` gives: a window shown for it now would lose the focus.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
            if let self, open.isEmpty {
                onEmpty?()
            }
        }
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
        app.addItem(
            withTitle: "Quit Agent Watch Completely", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")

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
