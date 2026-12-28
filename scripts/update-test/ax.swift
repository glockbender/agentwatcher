// ax windows <pid> | ax text <pid> | ax press <pid> <button title | identifier>
// ax switch <pid> <label>   turn the switch of a settings row
// ax switched <pid> <label> whether it is on: 1 or 0
// ax close <pid>            close the front window
// ax focused <pid>          the title of the window the keyboard goes to, if it is this app's
// ax badge <title>          what stands on an icon in the Dock; its title is the bundle's file name
// ax fit <pid>              make the front window as large as the screen allows
// ax click <pid> <label> [below]            a real mouse click on it, the first one under `below`
// ax page <pid> <title>     the same on a row of the sidebar
// ax choose <pid> <item> <below>            the same on a pop-up button under `below`, then on its item
// ax value <pid> <label> [below]            the value of a button or a pop-up button
// ax menu <title> <item>    right-click an icon in the Dock and click an item of its menu
// Reads and presses an app's windows through Accessibility, for the checks in the machine.
import AppKit
import ApplicationServices

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

/// Whether a question to the app went without an answer: it was too busy, or Accessibility is off.
/// What was read then says nothing about what is not in it.
var unanswered = false

/// Ends with what is missing, unless a part of the app was never read.
func missing(_ what: String) -> Never {
    fail(unanswered ? "the app did not answer, so it is not known: \(what)" : what)
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    let result = AXUIElementCopyAttributeValue(element, name as CFString, &value)
    if [.cannotComplete, .apiDisabled].contains(result) { unanswered = true }
    return result == .success ? value : nil
}

func walk(_ element: AXUIElement, depth: Int = 0, _ visit: (AXUIElement) -> Bool) -> Bool {
    if visit(element) { return true }
    guard depth < 40 else { return false }
    for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if walk(child, depth: depth + 1, visit) { return true }
    }
    return false
}

/// An app answers a press only once it has done what the press asks.
func press(_ element: AXUIElement) {
    let enabled = (attribute(element, kAXEnabledAttribute) as? Bool) ?? true
    let result = AXUIElementPerformAction(element, kAXPressAction as CFString)
    guard result == .success else { fail("press failed: AXError \(result.rawValue), enabled=\(enabled)") }
}

func frame(_ element: AXUIElement) -> CGRect? {
    guard let p = attribute(element, kAXPositionAttribute), let s = attribute(element, kAXSizeAttribute) else {
        return nil
    }
    var point = CGPoint.zero
    var size = CGSize.zero
    AXValueGetValue(p as! AXValue, .cgPoint, &point)
    AXValueGetValue(s as! AXValue, .cgSize, &size)
    return CGRect(origin: point, size: size)
}

/// SwiftUI gives a control's words as its title or its description, and a text's as its value.
func says(_ element: AXUIElement, _ words: String) -> Bool {
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].contains {
        attribute(element, $0) as? String == words
    }
}

func role(_ element: AXUIElement) -> String { attribute(element, kAXRoleAttribute) as? String ?? "" }

func windows(_ app: AXUIElement) -> [AXUIElement] {
    attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
}

func titledWindow(_ app: AXUIElement) -> AXUIElement? {
    windows(app).first { !(attribute($0, kAXTitleAttribute) as? String ?? "").isEmpty }
}

/// The same window, waited for: on a busy Mac an app can be too slow to answer about its windows.
/// `orAny` takes the widget, which has no title, once the app has said that no other window is open.
func openWindow(_ app: AXUIElement, orAny: Bool = false) -> AXUIElement? {
    let deadline = Date(timeIntervalSinceNow: 10)
    repeat {
        unanswered = false
        if let window = titledWindow(app) { return window }
        if orAny, let window = windows(app).first, !unanswered { return window }
        usleep(200_000)
    } while Date() < deadline
    return nil
}

/// The first element, from the top, that says `words` and stands under the text `below`. A control
/// goes before a text of the same words.
func find(_ words: String, below: String?, in roots: [AXUIElement], roles: Set<String>? = nil) -> AXUIElement? {
    let controls: Set<String> = [
        kAXButtonRole, kAXCheckBoxRole, kAXPopUpButtonRole, kAXRadioButtonRole, kAXMenuItemRole,
    ]
    var top: CGFloat?
    var found: [(element: AXUIElement, y: CGFloat, isControl: Bool)] = []
    for root in roots {
        _ = walk(root) { element in
            guard let box = frame(element), box.width > 0 else { return false }
            let kind = role(element)
            if let below, !controls.contains(kind), says(element, below) { top = min(top ?? box.midY, box.midY) }
            if let roles {
                if roles.contains(kind), words.isEmpty || says(element, words) {
                    found.append((element, box.midY, true))
                }
            } else if says(element, words) {
                found.append((element, box.midY, controls.contains(kind)))
            }
            return false
        }
    }
    if below != nil, top == nil { return nil }
    let rest = found.filter { $0.y >= (top ?? -.infinity) - 14 }
    let wanted = rest.contains { $0.isControl } ? rest.filter(\.isControl) : rest
    return wanted.min { $0.y < $1.y }?.element
}

let source = CGEventSource(stateID: .hidSystemState)

func post(_ type: CGEventType, _ point: CGPoint, _ button: CGMouseButton = .left) {
    let event = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: button)
    event?.setIntegerValueField(.mouseEventClickState, value: 1)
    event?.post(tap: .cghidEventTap)
    usleep(60_000)
}

/// The pointer comes to the place first, as a hand's does: a control that lights up under it, and
/// the Dock, look at where it was.
func glide(to point: CGPoint) {
    let from = CGEvent(source: nil)?.location ?? .zero
    for step in 1...20 {
        let part = Double(step) / 20
        CGEvent(
            mouseEventSource: source, mouseType: .mouseMoved,
            mouseCursorPosition: CGPoint(x: from.x + (point.x - from.x) * part, y: from.y + (point.y - from.y) * part),
            mouseButton: .left)?.post(tap: .cghidEventTap)
        usleep(12_000)
    }
}

func click(_ element: AXUIElement) {
    guard var box = frame(element) else { fail("it has no place on the screen") }
    glide(to: CGPoint(x: box.midX, y: box.midY))
    // A window that has just opened may still be moving it.
    for _ in 0..<20 {
        usleep(200_000)
        guard let now = frame(element) else { fail("it went away") }
        if now == box { break }
        box = now
        glide(to: CGPoint(x: box.midX, y: box.midY))
    }
    let point = CGPoint(x: box.midX, y: box.midY)
    // What is under the pointer must be this app's, or the click goes to something that covers it.
    // A banner over the widget stays while nobody uses the Mac; its program comes back without it.
    var owner = pid_t(0)
    var wanted = pid_t(0)
    AXUIElementGetPid(element, &wanted)
    // Seen twice in a row, because one that is only sliding in is not there yet for the first look.
    var clear = 0
    for _ in 0..<40 {
        var hit: AXUIElement?
        AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit)
        if let hit { AXUIElementGetPid(hit, &owner) }
        clear = owner == wanted ? clear + 1 : 0
        if clear == 2 { break }
        let other = NSRunningApplication(processIdentifier: owner)
        if other?.bundleIdentifier == "com.apple.notificationcenterui" { other?.forceTerminate() }
        usleep(500_000)
    }
    guard clear == 2 else {
        fail("\(NSRunningApplication(processIdentifier: owner)?.localizedName ?? "process \(owner)") covers it")
    }
    post(.leftMouseDown, point)
    post(.leftMouseUp, point)
}

func isInToolbar(_ element: AXUIElement) -> Bool {
    var next: AXUIElement? = element
    while let one = next {
        if role(one) == kAXToolbarRole { return true }
        next = attribute(one, kAXParentAttribute).map { $0 as! AXUIElement }
    }
    return false
}

/// Finds an element and scrolls the page until it can be clicked.
func reach(_ look: () -> AXUIElement?, _ name: String, in window: AXUIElement) -> AXUIElement {
    guard let area = frame(window) else { fail("the window has no place on the screen") }
    // A page goes under the title bar; the widget has none, and nothing of it to scroll.
    let seen = area.height > 300 ? area.insetBy(dx: 0, dy: 30).offsetBy(dx: 0, dy: 24) : area
    for _ in 0..<40 {
        let element = look()
        if let element, isInToolbar(element) { return element }
        let y = element.flatMap(frame)?.midY
        if let element, let y, y > seen.minY, y < seen.maxY { return element }
        glide(to: CGPoint(x: area.maxX - 120, y: area.midY))
        let up = y.map { $0 < seen.midY } ?? false
        CGEvent(
            scrollWheelEvent2Source: source, units: .pixel, wheelCount: 1, wheel1: up ? 90 : -90, wheel2: 0, wheel3: 0)?
            .post(tap: .cghidEventTap)
        usleep(150_000)
    }
    fail("not found: \(name)")
}

// Measured on macOS 27.3.1: by itself Accessibility waits 1.5 seconds for an answer. On a busy Mac an app
// needs more, since reading a menu opens it for the app. This sets the wait for every question here.
AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 20)

let args = Array(CommandLine.arguments.dropFirst())
if args.count == 3, args[0] == "menu" {
    let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first
    guard let dock else { fail("no Dock") }
    let root = AXUIElementCreateApplication(dock.processIdentifier)
    guard let icon = find(args[1], below: nil, in: [root]), let box = frame(icon) else {
        fail("not in the Dock: \(args[1])")
    }
    let point = CGPoint(x: box.midX, y: box.midY)
    glide(to: point)
    post(.rightMouseDown, point, .right)
    post(.rightMouseUp, point, .right)
    for _ in 0..<30 {
        usleep(100_000)
        if let item = find(args[2], below: nil, in: [root], roles: [kAXMenuItemRole]) {
            usleep(300_000)
            click(item)
            exit(0)
        }
    }
    fail("no such item in the Dock's menu: \(args[2])")
}
if args.count == 2, args[0] == "badge" {
    let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first
    guard let dock else { fail("no Dock") }
    let found = walk(AXUIElementCreateApplication(dock.processIdentifier)) { element in
        guard attribute(element, kAXTitleAttribute) as? String == args[1] else { return false }
        print(attribute(element, "AXStatusLabel") as? String ?? "")
        return true
    }
    if !found { fail("not in the Dock: \(args[1])") }
    exit(0)
}
guard args.count >= 2, let pid = pid_t(args[1]) else {
    fail("ax windows|text|press|switch|switched|close|focused|fit|click|page|choose|value <pid> …")
}
let app = AXUIElementCreateApplication(pid)

switch args[0] {
case "windows":
    for window in windows(app) {
        print((attribute(window, kAXTitleAttribute) as? String) ?? "")
    }
    if unanswered { fail("the app did not answer") }
case "text":
    for window in windows(app) {
        print("== \((attribute(window, kAXTitleAttribute) as? String) ?? "")")
        _ = walk(window) { element in
            for name in [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute] {
                if let text = attribute(element, name) as? String, !text.isEmpty {
                    print(text)
                }
            }
            return false
        }
    }
    if unanswered { fail("the app did not answer") }
case "press":
    guard args.count == 3 else { fail("ax press <pid> <title>") }
    var found: AXUIElement?
    _ = walk(app) { element in
        let isButton = [kAXButtonRole, kAXMenuItemRole].contains(role(element))
        guard
            isButton && attribute(element, kAXTitleAttribute) as? String == args[2]
                || attribute(element, kAXIdentifierAttribute) as? String == args[2]
        else { return false }
        found = element
        return true
    }
    guard let button = found else { missing("no button: \(args[2])") }
    press(button)
case "switch", "switched":
    guard args.count == 3 else { fail("ax \(args[0]) <pid> <label>") }
    // Sparkle shows an offer at once when nobody has touched the Mac for a while, as here.
    CGEvent(
        mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: 40, y: 400), mouseButton: .left
    )?.post(tap: .cghidEventTap)
    var line: CGFloat?
    var rows: [(element: AXUIElement, y: CGFloat)] = []
    _ = walk(app) { element in
        guard let y = frame(element)?.midY else { return false }
        if attribute(element, kAXRoleAttribute) as? String == kAXCheckBoxRole { rows.append((element, y)) }
        if attribute(element, kAXValueAttribute) as? String == args[2] { line = y }
        return false
    }
    guard let line, let row = rows.min(by: { abs($0.y - line) < abs($1.y - line) }), abs(row.y - line) < 12 else {
        missing("no switch: \(args[2])")
    }
    if args[0] == "switched" {
        guard let on = attribute(row.element, kAXValueAttribute) else { fail("the switch says nothing") }
        print(on)
    } else {
        press(row.element)
    }
case "close":
    guard let window = openWindow(app), let button = attribute(window, kAXCloseButtonAttribute) else {
        fail("no window to close")
    }
    press(button as! AXUIElement)
case "fit":
    guard let window = openWindow(app), let screen = NSScreen.main else { fail("no window") }
    let area = screen.visibleFrame
    var origin = CGPoint(x: area.minX, y: screen.frame.maxY - area.maxY)
    var size = area.size
    AXUIElementSetAttributeValue(window, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &origin)!)
    AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
case "click":
    guard args.count == 3 || args.count == 4 else { fail("ax click <pid> <label> [below]") }
    guard let window = openWindow(app, orAny: true) else { fail("no window") }
    click(
        reach({ find(args[2], below: args.count == 4 ? args[3] : nil, in: [window]) }, args[2], in: window))
case "page":
    guard args.count == 3, let window = openWindow(app) else { fail("no window, or not ax page <pid> <title>") }
    var sidebar: AXUIElement?
    _ = walk(window) { element in
        if role(element) == kAXOutlineRole { sidebar = element }
        return sidebar != nil
    }
    guard let sidebar else { fail("no sidebar") }
    click(reach({ find(args[2], below: nil, in: [sidebar]) }, args[2], in: window))
case "choose":
    guard args.count == 4, let window = openWindow(app) else { fail("ax choose <pid> <item> <below>") }
    click(reach({ find("", below: args[3], in: [window], roles: [kAXPopUpButtonRole]) }, args[3], in: window))
    // Looked up again once the menu has settled: a menu still opening may put other items in place of
    // the first ones, which then have no frame.
    let item = { find(args[2], below: nil, in: [app], roles: [kAXMenuItemRole]) }
    for _ in 0..<30 {
        usleep(100_000)
        guard item() != nil else { continue }
        usleep(300_000)
        if let settled = item(), frame(settled) != nil {
            click(settled)
            exit(0)
        }
    }
    fail("no such item: \(args[2])")
case "value":
    guard args.count == 3 || args.count == 4, let window = openWindow(app) else { fail("no window") }
    guard
        let element = find(
            args[2], below: args.count == 4 ? args[3] : nil, in: [window],
            roles: args[2].isEmpty ? [kAXPopUpButtonRole] : nil)
    else { fail("not found: \(args[2])") }
    print(attribute(element, kAXValueAttribute).map { "\($0)" } ?? "")
    if unanswered { fail("the app did not answer") }
case "focused":
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { fail("another app is in front") }
    guard let window = attribute(app, kAXFocusedWindowAttribute) else { fail("no focused window") }
    print(attribute(window as! AXUIElement, kAXTitleAttribute) as? String ?? "")
default:
    fail("unknown command \(args[0])")
}
