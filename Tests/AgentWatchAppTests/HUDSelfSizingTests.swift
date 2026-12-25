import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// The widget grows with the number of sessions until someone gives it a size of their own.
///
/// Only the height calculation was tested before, never the window actually following it —
/// and the rule moved from "no size has been saved" to a setting of its own, so this is the
/// seam that had to be measured rather than reasoned about.
@MainActor
final class HUDSelfSizingTests: XCTestCase {
    func testTheHeightFollowsTheSessionCount() throws {
        let (controller, _) = try makeController()

        controller.render(WidgetState(sessions: sessions(1)))
        let withOne = try height(of: controller)
        controller.render(WidgetState(sessions: sessions(5)))
        let withFive = try height(of: controller)

        XCTAssertGreaterThan(withFive, withOne, "five rows need more room than one")
    }

    func testASizeChosenByHandStopsTheHeightFromMoving() throws {
        let (controller, frameStore) = try makeController()
        controller.render(WidgetState(sessions: sessions(5)))

        // The order a finished drag happens in: the window is already the new size, and the
        // store is told about it afterwards. `save` records a size, it does not apply one.
        try XCTUnwrap(controller.window).setContentSize(NSSize(width: 380, height: 300))
        frameStore.save(NSSize(width: 380, height: 300))
        controller.render(WidgetState(sessions: sessions(1)))

        XCTAssertEqual(try height(of: controller), 300, accuracy: 0.5)
    }

    /// A press on an edge that moves nothing chose no size.
    func testAPressOnAnEdgeWithoutAMoveKeepsTheHeightFollowing() throws {
        let (controller, frameStore) = try makeController()
        controller.render(WidgetState(sessions: sessions(1)))
        let panel = try XCTUnwrap(controller.window)
        let container = try XCTUnwrap(panel.contentView as? HUDContentContainer)

        container.onResizeBegan()
        controller.render(WidgetState(sessions: sessions(5)))
        let held = try height(of: controller)
        container.onResizeEnded()

        XCTAssertTrue(frameStore.sizeFollowsSessions)
        XCTAssertGreaterThan(try height(of: controller), held, "the session that came during the press")

        container.onResizeBegan()
        panel.setContentSize(NSSize(width: 400, height: 300))
        container.onResizeEnded()
        XCTAssertFalse(frameStore.sizeFollowsSessions)
        XCTAssertEqual(frameStore.size, NSSize(width: 400, height: 300))
    }

    /// The settings file opened late: the widget goes where it says, and nothing the widget did
    /// meanwhile is written over the person's own place and size.
    func testAFileThatOpensLateGivesItsPlaceAndSizeBack() throws {
        // The smaller scale allows a widget that the standard one would grow.
        for (scale, size) in [(1.5, NSSize(width: 420, height: 310)), (0.5, NSSize(width: 120, height: 60))] {
            let directory = FileManager.default.temporaryDirectory
                .appendingPathComponent("AgentWatchLateFile.\(UUID().uuidString)", isDirectory: true)
            addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
            // A folder in the file's place does not open as a file.
            let file = directory.appendingPathComponent("settings.json", isDirectory: false)
            try FileManager.default.createDirectory(at: file, withIntermediateDirectories: true)
            let preferences = PreferenceFile(directoryURL: directory)
            let (controller, frameStore) = try makeController(preferences)
            defer { controller.shutdown() }
            controller.render(WidgetState(sessions: sessions(1)))
            let screen = try XCTUnwrap(NSScreen.screens.first).visibleFrame
            let origin = NSPoint(x: screen.minX + 40, y: screen.minY + 50)
            let panel = try XCTUnwrap(controller.window)
            XCTAssertNotEqual(panel.frame.origin, origin)

            let floor = WidgetStyle(scale: scale).minimumWindowSize
            let form = { (size: NSSize) in WidgetSettingsCore.Frame.Size(width: size.width, height: size.height) }
            XCTAssertTrue(size.width >= floor.width && size.height >= floor.height, "\(floor)")
            let person = try XCTUnwrap(WidgetSettingsCore.writes(.origin(x: origin.x, y: origin.y)))
                .merging(try XCTUnwrap(WidgetSettingsCore.writes(.size(form(size), minimum: form(floor))))) { $1 }
            try FileManager.default.removeItem(at: file)
            try XCTUnwrap(WidgetSettingsCore.file(holding: person)).write(to: file)
            // Moved and grown by itself between the repair and the person's coming to the window.
            controller.render(WidgetState(sessions: sessions(3)))
            XCTAssertTrue(preferences.openAgain())
            controller.returnToSavedFrame(scale: scale)
            controller.render(WidgetState(sessions: sessions(5)))

            XCTAssertEqual(panel.frame, NSRect(origin: origin, size: size))
            XCTAssertEqual(frameStore.savedOrigin, origin)
            XCTAssertEqual(frameStore.size, size)
            XCTAssertFalse(frameStore.sizeFollowsSessions)
        }
    }

    /// A reset goes back to the size a fresh install has, not to the size the widget had
    /// before it was resized by hand — and from there the height follows the sessions again.
    func testResettingTheSizeStartsItFollowingAgain() throws {
        let (controller, frameStore) = try makeController()
        try XCTUnwrap(controller.window).setContentSize(NSSize(width: 380, height: 300))
        frameStore.save(NSSize(width: 380, height: 300))
        controller.render(WidgetState(sessions: sessions(1)))

        controller.resetSize()
        let withOne = try height(of: controller)
        controller.render(WidgetState(sessions: sessions(6)))

        XCTAssertLessThan(withOne, 300, "the reset drops the size that was chosen by hand")
        XCTAssertGreaterThan(try height(of: controller), withOne, "and the height follows again")
    }

    /// The frame, which for this panel is the content: it is `.fullSizeContentView`, so
    /// `setContentSize` sets the frame height and `contentLayoutRect` is 28 points shorter —
    /// the title bar the widget draws over. The frame is what `resizeIfSelfSizing` compares.
    private func height(of controller: HUDPanelController) throws -> CGFloat {
        try XCTUnwrap(controller.window).frame.height
    }

    private func sessions(_ count: Int) -> [SessionSnapshot] {
        (0..<count).map { index in
            testSession(index: index, title: "session \(index)", phase: .executing, lastObservedAt: Date())
        }
    }

    private func makeController(
        _ given: PreferenceFile? = nil
    ) throws -> (HUDPanelController, HUDFrameStore) {
        let preferences = try given ?? isolatedPreferences()
        let frameStore = HUDFrameStore(preferences: preferences)
        preferences.seed(frameStore.defaultValues)
        let controller = HUDPanelController(
            reach: { _ in .nowhere },
            focus: { _ in .nothingRaised },
            remove: { _ in },
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            frameStore: frameStore,
            settings: WidgetSettingsStore(preferences: preferences),
            rowLayouts: RowLayoutStore(preferences: preferences)
        )
        controller.showWindow(nil)
        return (controller, frameStore)
    }
}
