import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp
@testable import AgentWatchCore
@testable import AgentWatchLookup

@MainActor
final class FullScreenDotTests: XCTestCase {
    func testAllModesIncludesWindowedDisplaysOnlyWhileWaiting() {
        let screens = ["Laptop", "External display"]
        let display = screens[1]
        var checks = 0
        func targets(_ scope: WaitingBeaconScope, _ count: Int, enabled: Bool = true) -> [String] {
            FullScreenDot.targetScreens(waitingCount: count, enabled: enabled, scope: scope, screens: screens) { _ in
                checks += 1
                return []
            }
        }
        XCTAssertEqual(targets(.allModes, 2), screens)
        XCTAssertTrue(targets(.allModes, 0).isEmpty)
        XCTAssertTrue(targets(.allModes, 2, enabled: false).isEmpty)
        XCTAssertTrue(targets(.fullScreenOnly, 0).isEmpty)
        XCTAssertEqual(checks, 0)
        XCTAssertTrue(targets(.fullScreenOnly, 1).isEmpty)
        XCTAssertEqual(checks, 1)
        XCTAssertEqual(
            FullScreenDot.targetScreens(waitingCount: 1, enabled: true, scope: .fullScreenOnly, screens: screens) { _ in
                [display]
            }, [display])
    }

    func testBeaconBelowMenuHasRoomForTheWholeTargetInEitherCorner() throws {
        let display = CGRect(x: -1512, y: 250, width: 1512, height: 982)
        let right = try XCTUnwrap(FullScreenDot.frame(on: display, menuHeight: 37, right: true, inset: 12))
        let left = try XCTUnwrap(FullScreenDot.frame(on: display, menuHeight: 37, right: false, inset: 12))
        XCTAssertEqual(right.size, NSSize(width: 44, height: 44))
        XCTAssertEqual(right.maxY, display.maxY - 37 - 4)
        XCTAssertEqual(right.maxX, display.maxX - 12)
        XCTAssertEqual(left.minX, display.minX + 12)
        XCTAssertEqual(left.maxY, right.maxY)
    }

    func testBeaconIsAnActionWithAnAccessibleExactCountEvenWhenTheNumberIsAbbreviated() {
        var opened = 0
        let beacon = WaitingBeaconButton { _ in opened += 1 }
        beacon.showCount(126)
        XCTAssertEqual(beacon.title, "99+")
        XCTAssertEqual(beacon.accessibilityLabel(), "126 chats waiting for a reply")
        beacon.performClick(nil)
        XCTAssertEqual(opened, 1)
    }

    func testBeaconSizeKeepsTheClickTargetAndItsContextMenuOpensSettings() throws {
        var settingsOpened = false
        var chatsOpened = false
        let options = WaitingBeaconMenu(canReset: { false }, reset: {}, settings: { settingsOpened = true })
        let beacon = WaitingBeaconButton(menu: options) { _ in chatsOpened = true }
        XCTAssertEqual(beacon.diameter, 24)
        beacon.setDiameter(30)
        XCTAssertEqual(beacon.diameter, 30)
        XCTAssertEqual(beacon.bounds.size, NSSize(width: 44, height: 44))
        let menu = try XCTUnwrap(beacon.menu)
        XCTAssertEqual(menu.items.map(\.title), ["Reset Beacon: No Codex Questions", "Waiting Beacon Settings…"])
        XCTAssertEqual(menu.items.map(\.isEnabled), [false, true])
        menu.performActionForItem(at: 1)
        XCTAssertTrue(settingsOpened)
        XCTAssertFalse(chatsOpened)
    }

    func testTheContextMenuResetsTheBeaconOnlyWhileACodexQuestionIsOpen() {
        _ = NSApplication.shared  // A menu item does nothing without it, and this test may run alone.
        var question = testSession(index: 1, source: .codex, phase: .executing, lastObservedAt: .now)
        question.pendingCodexQuestions = ["q1": .now]
        var another = testSession(index: 2, source: .codex, phase: .executing, lastObservedAt: .now)
        another.pendingCodexQuestions = ["q2": .now]
        let permission = testSession(index: 3, source: .codex, phase: .waitingForUser, lastObservedAt: .now)
        let claude = testSession(index: 4, source: .claude, phase: .waitingForUser, lastObservedAt: .now)
        var reset: Set<String> = []
        let chats = WaitingChatsModel(focus: { _ in .raised }, resetBeacon: { reset.insert($0) })
        let menu = WaitingBeaconMenu(
            canReset: { chats.canResetBeacon }, reset: { chats.resetEveryBeacon() }, settings: {})

        chats.update([question, another, permission, claude])
        menu.menuNeedsUpdate(menu)
        XCTAssertEqual(menu.items[0].title, "Reset Beacon")
        XCTAssertTrue(menu.items[0].isEnabled)
        menu.performActionForItem(at: 0)
        XCTAssertEqual(reset, [question.id, another.id])

        chats.update([permission, claude])
        menu.menuNeedsUpdate(menu)
        XCTAssertFalse(menu.items[0].isEnabled)
    }

    /// Bounds measured on macOS 26.6.2: a desktop has Finder's icons over the whole screen or a
    /// strip at its top, and a full screen has neither.
    func testTheSystemsWindowsTellADesktopFromAFullScreen() {
        let main = CGRect(x: 0, y: 0, width: 1024, height: 768)
        let above = CGRect(x: 0, y: 768, width: 1920, height: 1080)
        for (layer, height) in [(strip, 65), (icons, 768)] {
            let sign = (layer: layer, bounds: CGRect(x: 0, y: 0, width: 1024, height: height))
            XCTAssertTrue(FullScreenDot.isDesktop(main, primaryHeight: 768, windows: [sign]))
            XCTAssertFalse(FullScreenDot.isDesktop(above, primaryHeight: 768, windows: [sign]))
        }
        let signAbove = (layer: strip, bounds: CGRect(x: 0, y: -1080, width: 1920, height: 65))
        XCTAssertTrue(FullScreenDot.isDesktop(above, primaryHeight: 768, windows: [signAbove]))
        XCTAssertFalse(FullScreenDot.isDesktop(main, primaryHeight: 768, windows: []))
    }

    /// Bounds measured on macOS 27.2 with the Dock hidden: a window zoomed on the desktop covers all
    /// of it below the notch. It was taken for a full screen, and the Dock icon did not come.
    func testAWindowZoomedOverTheWholeDesktopIsNoFullScreen() {
        let zoomed = (layer: 0, bounds: CGRect(x: 0, y: 33, width: 1728, height: 1084))
        let sign = (layer: strip, bounds: CGRect(x: 0, y: 0, width: 1728, height: 94))
        XCTAssertTrue(FullScreenDot.isDesktop(screen, primaryHeight: 1117, windows: [zoomed, sign]))
        XCTAssertFalse(FullScreenDot.isDesktop(screen, primaryHeight: 1117, windows: [zoomed]))
        XCTAssertFalse(FullScreenDot.isDesktop(screen, primaryHeight: 1117, windows: [(layer: 0, bounds: screen)]))
    }

    func testReduceMotionStopsTheOrbitAndKeepsTheCount() {
        let beacon = WaitingBeaconButton { _ in }
        beacon.showCount(3)
        beacon.setRotating(true)
        XCTAssertTrue(beacon.isRotating)
        beacon.setRotating(false)
        XCTAssertFalse(beacon.isRotating)
        XCTAssertEqual(beacon.title, "3")
    }

    /// A full-screen window with tabs or a toolbar is two windows. Measured on macOS 15.7.7 with
    /// Ghostty 1.3.1 and three tabs: the tab bar 72 points tall at the top, the terminal from 28
    /// points down to the bottom. Neither covers the screen alone, and the dot never showed.
    func testAFullScreenWindowWithItsTabBarAsASecondWindowCoversTheScreen() {
        XCTAssertTrue(
            FullScreenDot.isCovered(
                screen, topInset: 0, primaryHeight: 1117,
                by: [
                    (owner: 7, bounds: CGRect(x: 0, y: 0, width: 1728, height: 72)),
                    (owner: 7, bounds: CGRect(x: 0, y: 28, width: 1728, height: 1089)),
                ]))
    }

    func testOneWindowEdgeToEdgeCoversTheScreen() {
        XCTAssertTrue(
            FullScreenDot.isCovered(
                screen, topInset: 0, primaryHeight: 1117,
                by: [(owner: 7, bounds: CGRect(x: 0, y: 0, width: 1728, height: 1117))]))
    }

    /// Measured on macOS 26.5: under a notch a full-screen window starts below the 33-point band.
    func testUnderANotchTheWindowMayStartBelowIt() {
        XCTAssertTrue(
            FullScreenDot.isCovered(
                screen, topInset: 33, primaryHeight: 1117,
                by: [(owner: 7, bounds: CGRect(x: 0, y: 33, width: 1728, height: 1084))]))
    }

    /// A zoomed window stops at the menu bar, which is on screen: no reason for the dot.
    func testAWindowZoomedUnderTheMenuBarDoesNotCoverTheScreen() {
        XCTAssertFalse(
            FullScreenDot.isCovered(
                screen, topInset: 0, primaryHeight: 1117,
                by: [(owner: 7, bounds: CGRect(x: 0, y: 25, width: 1728, height: 1092))]))
    }

    func testTwoApplicationsDoNotAddUpToAFullScreenWindow() {
        XCTAssertFalse(
            FullScreenDot.isCovered(
                screen, topInset: 0, primaryHeight: 1117,
                by: [
                    (owner: 7, bounds: CGRect(x: 0, y: 0, width: 1728, height: 72)),
                    (owner: 8, bounds: CGRect(x: 0, y: 28, width: 1728, height: 1089)),
                ]))
    }

    func testAGapBetweenTheWindowsIsNoCover() {
        XCTAssertFalse(
            FullScreenDot.isCovered(
                screen, topInset: 0, primaryHeight: 1117,
                by: [
                    (owner: 7, bounds: CGRect(x: 0, y: 0, width: 1728, height: 72)),
                    (owner: 7, bounds: CGRect(x: 0, y: 100, width: 1728, height: 1017)),
                ]))
    }

    private let screen = CGRect(x: 0, y: 0, width: 1728, height: 1117)
    private let icons = Int(CGWindowLevelForKey(.desktopIconWindow))
    private var strip: Int { icons + 1 }
}
