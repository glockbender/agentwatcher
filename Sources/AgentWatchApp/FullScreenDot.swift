import AgentWatchCoreBridge
import AppKit

@MainActor
final class FullScreenDot: NSObject {
    private var panels: [WaitingBeaconPanel] = []
    private let openWaiting: (NSScreen?) -> Void
    private let menu: WaitingBeaconMenu
    private var waitingCount = 0
    private var isEnabled = false
    private var scope = WaitingBeaconScope.fullScreenOnly

    init(menu: WaitingBeaconMenu, openWaiting: @escaping (NSScreen?) -> Void) {
        self.menu = menu
        self.openWaiting = openWaiting
        super.init()
        let workspace = NSWorkspace.shared.notificationCenter
        for name in [NSWorkspace.activeSpaceDidChangeNotification, NSWorkspace.didActivateApplicationNotification] {
            workspace.addObserver(self, selector: #selector(spaceChanged(_:)), name: name, object: nil)
        }
        workspace.addObserver(
            self, selector: #selector(displayChanged(_:)),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        NotificationCenter.default.addObserver(
            self, selector: #selector(displayChanged(_:)),
            name: NSApplication.didChangeScreenParametersNotification, object: nil)
    }

    func show(waitingCount: Int, enabled: Bool, scope: WaitingBeaconScope) {
        self.waitingCount = waitingCount
        isEnabled = enabled
        self.scope = scope
        refresh()
    }

    func refresh() {
        let screens = Self.targetScreens(
            waitingCount: waitingCount, enabled: isEnabled, scope: scope, screens: NSScreen.screens,
            fullScreen: Self.fullScreenDisplays)
        while panels.count > screens.count {
            let panel = panels.removeLast()
            panel.button.setRotating(false)
            panel.orderOut(nil)
        }
        for (index, screen) in screens.enumerated() {
            if index == panels.count {
                panels.append(WaitingBeaconPanel(menu: menu, openWaiting: openWaiting))
            }
            panels[index].show(waitingCount: waitingCount, on: screen)
        }
    }

    static func targetScreens<Screen>(
        waitingCount: Int, enabled: Bool, scope: WaitingBeaconScope, screens: [Screen],
        fullScreen: ([Screen]) -> [Screen]
    ) -> [Screen] {
        if !WindowRules.usesSwiftRules,
            let answer = WindowCore.beaconScreens(waitingCount: waitingCount, enabled: enabled, scope: scope.rawValue)
        {
            return switch answer {
            case .none: []
            case .all: screens
            case .fullScreen: fullScreen(screens)
            }
        }
        guard enabled, waitingCount > 0 else { return [] }
        return scope == .allModes ? screens : fullScreen(screens)
    }

    @objc private func displayChanged(_ notification: Notification) { refresh() }

    @objc private func spaceChanged(_ notification: Notification) {
        guard isEnabled, waitingCount > 0 else { return }
        refresh()
        // The system announces a space change before its windows reach their final positions.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.refresh() }
    }

    static func frame(on screen: NSRect, menuHeight: CGFloat, right: Bool, inset: CGFloat) -> NSRect {
        if !WindowRules.usesSwiftRules,
            let frame = WindowCore.beaconFrame(on: screen, menuHeight: menuHeight, right: right, inset: inset)
        {
            return frame
        }
        let side = WaitingBeaconButton.side
        return NSRect(
            x: right ? screen.maxX - inset - side : screen.minX + inset,
            y: screen.maxY - menuHeight - 4 - side, width: side, height: side)
    }

    /// The screen another application's windows cover edge to edge, which is what a full-screen
    /// space looks like from outside. Window bounds are readable without screen-recording rights.
    static func fullScreenDisplays(_ screens: [NSScreen]) -> [NSScreen] {
        guard
            let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]],
            let primaryHeight = screens.first?.frame.height
        else {
            return []
        }
        let ownProcess = ProcessInfo.processInfo.processIdentifier
        let others: [(owner: pid_t, bounds: CGRect)] = windows.compactMap { window in
            guard
                window[kCGWindowLayer as String] as? Int == 0,
                let owner = window[kCGWindowOwnerPID as String] as? pid_t, owner != ownProcess,
                let bounds = window[kCGWindowBounds as String] as? [String: CGFloat],
                let rect = CGRect(dictionaryRepresentation: bounds as CFDictionary)
            else {
                return nil
            }
            return (owner, rect)
        }
        return screens.filter { screen in
            isCovered(screen.frame, topInset: screen.safeAreaInsets.top, primaryHeight: primaryHeight, by: others)
        }
    }

    /// Whether a window shown on this screen now has to join another app's full screen, one shared
    /// by two apps included. A desktop has two windows of the system's that a full screen lacks:
    /// Finder's icons and a strip just above them. Either is enough: measured on macOS 26.6.2,
    /// there are no icons when Finder is told not to draw them. The menu bar tells nothing: it is
    /// gone from the desktop while the app in front has none, as this one, and there on a full
    /// screen when macOS is set to keep it.
    static func isFullScreen(_ screen: NSScreen) -> Bool {
        guard let primary = NSScreen.screens.first else { return false }
        let isOwn = NSApplication.shared.windows.contains {
            $0.styleMask.contains(.fullScreen) && $0.isOnActiveSpace && $0.screen == screen
        }
        guard !isOwn else { return false }
        let windows =
            CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        // Displays that share their Spaces go to a full screen together.
        let asked = NSScreen.screensHaveSeparateSpaces ? screen : primary
        return !isDesktop(
            asked.frame, primaryHeight: primary.frame.height,
            windows: windows.compactMap { window in
                guard let layer = window[kCGWindowLayer as String] as? Int,
                    let bounds = window[kCGWindowBounds as String] as? [String: CGFloat],
                    let rect = CGRect(dictionaryRepresentation: bounds as CFDictionary)
                else { return nil }
                return (layer, rect)
            })
    }

    /// Each of the system's windows starts at the top of its screen and is as wide. Other windows
    /// say nothing, however large: with the Dock hidden, one zoomed on the desktop covers it just as
    /// a full screen does (measured on macOS 27.2).
    static func isDesktop(
        _ frame: CGRect, primaryHeight: CGFloat, windows: [(layer: Int, bounds: CGRect)]
    ) -> Bool {
        let icons = Int(CGWindowLevelForKey(.desktopIconWindow))
        return windows.contains { layer, bounds in
            (layer == icons || layer == icons + 1)
                && abs(bounds.minX - frame.minX) < 1 && abs(bounds.width - frame.width) < 1
                && abs(bounds.minY - (primaryHeight - frame.maxY)) < 1
        }
    }

    /// Whether one application's windows, taken together, cover the screen edge to edge and top
    /// to bottom — below the notch where the screen has one: measured on macOS 26.5, a
    /// full-screen window there starts under the 33-point band. Together, because a full-screen
    /// window with tabs or a toolbar is two: measured on macOS 15.7.7 with Ghostty 1.3.1, the tab
    /// bar was a window 72 points tall at the top and the terminal another from 28 points down,
    /// and neither covered the screen alone. `frame` is in AppKit's coordinates, the windows'
    /// bounds in the window server's, from the top left of the primary screen.
    static func isCovered(
        _ frame: CGRect, topInset: CGFloat, primaryHeight: CGFloat, by windows: [(owner: pid_t, bounds: CGRect)]
    ) -> Bool {
        if !WindowRules.usesSwiftRules,
            let covered = WindowCore.isCovered(
                frame, topInset: topInset, primaryHeight: primaryHeight,
                by: windows.map { WindowCore.OtherWindow(owner: Int64($0.owner), bounds: $0.bounds) })
        {
            return covered
        }
        let top = primaryHeight - frame.maxY
        let bottom = primaryHeight - frame.minY
        let spanning = windows.filter { window in
            abs(window.bounds.minX - frame.minX) < 1 && abs(window.bounds.width - frame.width) < 1
                && window.bounds.minY >= top - 1 && window.bounds.maxY <= bottom + 1
        }
        return Set(spanning.map(\.owner)).contains { owner in
            // How far down the screen is covered so far; above the notch's band it need not be.
            var reach = top + topInset
            for window in spanning.filter({ $0.owner == owner }).sorted(by: { $0.bounds.minY < $1.bounds.minY }) {
                guard window.bounds.minY <= reach + 1 else {
                    break
                }
                reach = max(reach, window.bounds.maxY)
            }
            return reach >= bottom - 1
        }
    }
}

@MainActor
private final class WaitingBeaconPanel: NSPanel {
    let button: WaitingBeaconButton

    init(menu: WaitingBeaconMenu, openWaiting: @escaping (NSScreen?) -> Void) {
        button = WaitingBeaconButton(menu: menu, openWaiting: openWaiting)
        super.init(
            contentRect: button.bounds, styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered, defer: true)
        level = .statusBar
        collectionBehavior = [
            .canJoinAllSpaces, .canJoinAllApplications, .fullScreenAuxiliary, .stationary, .ignoresCycle,
        ]
        hidesOnDeactivate = false
        canHide = false
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        contentView = button
    }

    func show(waitingCount: Int, on screen: NSScreen) {
        button.showCount(waitingCount)
        button.setRotating(!NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
        let position = ThemeInUse.timing.dot
        button.setDiameter(position.ringDiameter)
        setFrame(
            FullScreenDot.frame(
                on: screen.frame, menuHeight: max(NSStatusBar.system.thickness, screen.safeAreaInsets.top),
                right: position.isOnTheRight, inset: position.inset), display: true)
        orderFrontRegardless()
    }
}

/// The ring's right-click menu. Codex says nothing when a question is skipped, so the ring stays
/// lit until the person puts it out here (`docs/research/codex-question-skip.md`).
@MainActor
final class WaitingBeaconMenu: NSMenu, NSMenuDelegate {
    private let reset = NSMenuItem()
    private let canReset: () -> Bool
    private let onReset: () -> Void
    private let onSettings: () -> Void

    init(canReset: @escaping () -> Bool, reset onReset: @escaping () -> Void, settings: @escaping () -> Void) {
        self.canReset = canReset
        self.onReset = onReset
        onSettings = settings
        super.init(title: "")
        autoenablesItems = false
        delegate = self
        reset.target = self
        reset.action = #selector(resetChosen)
        addItem(reset)
        let configure = addItem(
            withTitle: "Waiting Beacon Settings…", action: #selector(settingsChosen), keyEquivalent: "")
        configure.target = self
        menuNeedsUpdate(self)
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError() }

    func menuNeedsUpdate(_ menu: NSMenu) {
        reset.isEnabled = canReset()
        reset.title = reset.isEnabled ? "Reset Beacon" : "Reset Beacon: No Codex Questions"
    }

    @objc private func resetChosen() { onReset() }

    @objc private func settingsChosen() { onSettings() }
}

/// A native button so the whole target can be clicked on the first press or activated with VoiceOver.
@MainActor
final class WaitingBeaconButton: NSButton {
    static let side: CGFloat = 44
    private let orbit = CALayer()
    private let light = CALayer()
    private(set) var diameter: CGFloat = WidgetTheme.Timing.Dot().ringDiameter
    private let openWaiting: (NSScreen?) -> Void

    init(menu: NSMenu? = nil, openWaiting: @escaping (NSScreen?) -> Void) {
        self.openWaiting = openWaiting
        super.init(frame: NSRect(x: 0, y: 0, width: Self.side, height: Self.side))
        isBordered = false
        target = self
        action = #selector(openList)
        wantsLayer = true
        orbit.frame = bounds
        light.backgroundColor = NSColor.systemOrange.cgColor
        orbit.addSublayer(light)
        layer?.addSublayer(orbit)
        setDiameter(diameter)
        self.menu = menu
        toolTip = "Click to open waiting chats. Right-click to reset the beacon or change its settings."
    }

    func setDiameter(_ value: CGFloat) {
        diameter = value
        let lightSize = value * 7 / 30
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        light.bounds.size = CGSize(width: lightSize, height: lightSize)
        light.cornerRadius = lightSize / 2
        light.position = CGPoint(x: bounds.midX, y: bounds.midY + value / 2)
        CATransaction.commit()
        needsDisplay = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @objc private func openList() { openWaiting(window?.screen) }

    /// What the beacon shows for a count, and what it says to a screen reader: the exact count.
    static func countWords(_ count: Int) -> (title: String, accessibilityLabel: String) {
        if !WindowRules.usesSwiftRules, let words = WindowCore.beaconCount(count) {
            return (words.title, words.accessibilityLabel)
        }
        return (
            count > 99 ? "99+" : String(count),
            count == 1 ? "1 chat waiting for a reply" : "\(count) chats waiting for a reply"
        )
    }

    func showCount(_ count: Int) {
        let words = Self.countWords(count)
        title = words.title
        setAccessibilityLabel(words.accessibilityLabel)
        needsDisplay = true
    }

    var isRotating: Bool { orbit.animation(forKey: "beacon") != nil }

    func setRotating(_ rotate: Bool) {
        guard rotate != isRotating else { return }
        if rotate {
            let turn = CABasicAnimation(keyPath: "transform.rotation.z")
            turn.fromValue = 0
            turn.toValue = -2 * Double.pi
            turn.duration = 2
            turn.repeatCount = .infinity
            turn.timingFunction = CAMediaTimingFunction(name: .linear)
            orbit.add(turn, forKey: "beacon")
        } else {
            orbit.removeAnimation(forKey: "beacon")
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        // A transparent window passes clicks through its clear pixels. Keep the full target hittable.
        NSColor.black.withAlphaComponent(0.02).setFill()
        bounds.fill()
        let face = NSBezierPath(
            ovalIn: bounds.insetBy(dx: (bounds.width - diameter) / 2, dy: (bounds.height - diameter) / 2))
        NSColor(white: isHighlighted ? 0.22 : 0.12, alpha: 1).setFill()
        face.fill()
        NSColor.systemOrange.withAlphaComponent(0.85).setStroke()
        face.lineWidth = diameter / 15
        face.stroke()
        let number = NSAttributedString(
            string: title,
            attributes: [
                .font: NSFont.monospacedDigitSystemFont(
                    ofSize: min(title.count > 2 ? 10 : 13, diameter * (title.count > 2 ? 0.34 : 0.5)), weight: .semibold
                ),
                .foregroundColor: NSColor.white,
            ])
        let size = number.size()
        number.draw(at: NSPoint(x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2))
    }
}
