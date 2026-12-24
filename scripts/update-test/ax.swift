// ax windows <pid> | ax text <pid> | ax press <pid> <button title | identifier>
// ax switch <pid> <label>   turn the switch of a settings row
// ax close <pid>            close the front window
// ax focused <pid>          the title of the window the keyboard goes to, if it is this app's
// ax badge <title>          what stands on an icon in the Dock; its title is the bundle's file name
// Reads and presses an app's windows through Accessibility, for the update test in the machine.
import AppKit
import ApplicationServices

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func walk(_ element: AXUIElement, depth: Int = 0, _ visit: (AXUIElement) -> Bool) -> Bool {
    if visit(element) { return true }
    guard depth < 40 else { return false }
    for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if walk(child, depth: depth + 1, visit) { return true }
    }
    return false
}

func midY(_ element: AXUIElement) -> CGFloat? {
    guard let p = attribute(element, kAXPositionAttribute), let s = attribute(element, kAXSizeAttribute) else {
        return nil
    }
    var point = CGPoint.zero
    var size = CGSize.zero
    AXValueGetValue(p as! AXValue, .cgPoint, &point)
    AXValueGetValue(s as! AXValue, .cgSize, &size)
    return point.y + size.height / 2
}

func press(_ element: AXUIElement) {
    let enabled = (attribute(element, kAXEnabledAttribute) as? Bool) ?? true
    let result = AXUIElementPerformAction(element, kAXPressAction as CFString)
    guard result == .success else { fail("press failed: AXError \(result.rawValue), enabled=\(enabled)") }
}

let args = Array(CommandLine.arguments.dropFirst())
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
guard args.count >= 2, let pid = pid_t(args[1]) else { fail("ax windows|text|press|switch|close|focused <pid> [title]") }
let app = AXUIElementCreateApplication(pid)
let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []

switch args[0] {
case "windows":
    for window in windows {
        print((attribute(window, kAXTitleAttribute) as? String) ?? "")
    }
case "text":
    for window in windows {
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
case "press":
    guard args.count == 3 else { fail("ax press <pid> <title>") }
    var found: AXUIElement?
    _ = walk(app) { element in
        let isButton = attribute(element, kAXRoleAttribute) as? String == kAXButtonRole
        guard isButton && attribute(element, kAXTitleAttribute) as? String == args[2]
            || attribute(element, kAXIdentifierAttribute) as? String == args[2]
        else { return false }
        found = element
        return true
    }
    guard let button = found else { fail("no button: \(args[2])") }
    press(button)
case "switch":
    guard args.count == 3 else { fail("ax switch <pid> <label>") }
    // Sparkle shows an offer at once when nobody has touched the Mac for a while, as here.
    CGEvent(
        mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: 40, y: 400), mouseButton: .left
    )?.post(tap: .cghidEventTap)
    var line: CGFloat?
    var rows: [(element: AXUIElement, y: CGFloat)] = []
    _ = walk(app) { element in
        guard let y = midY(element) else { return false }
        if attribute(element, kAXRoleAttribute) as? String == kAXCheckBoxRole { rows.append((element, y)) }
        if attribute(element, kAXValueAttribute) as? String == args[2] { line = y }
        return false
    }
    guard let line, let row = rows.min(by: { abs($0.y - line) < abs($1.y - line) }), abs(row.y - line) < 12 else {
        fail("no switch: \(args[2])")
    }
    press(row.element)
case "close":
    guard let window = windows.first(where: { !(attribute($0, kAXTitleAttribute) as? String ?? "").isEmpty }),
        let button = attribute(window, kAXCloseButtonAttribute)
    else { fail("no window to close") }
    press(button as! AXUIElement)
case "focused":
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { fail("another app is in front") }
    guard let window = attribute(app, kAXFocusedWindowAttribute) else { fail("no focused window") }
    print(attribute(window as! AXUIElement, kAXTitleAttribute) as? String ?? "")
default:
    fail("unknown command \(args[0])")
}
