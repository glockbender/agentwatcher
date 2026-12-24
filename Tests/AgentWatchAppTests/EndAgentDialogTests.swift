import AgentWatchCore
import AgentWatchTestSupport
import AppKit
import XCTest

@testable import AgentWatchApp

/// The question a click on a broken session puts over the widget, and the two answers: one
/// click, one question, and nothing ends unless the answer is yes (ADR-0013).
@MainActor
final class EndAgentDialogTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_700_000_000)
    private let ending = AgentEnding.discardOutput(devicePath: "/dev/ttys012")

    func testAClickOnABrokenSessionAsksOverTheWholeWidget() throws {
        var ended: [String] = []
        let (controller, broken) = try makeController(ended: { ended.append($0) })

        try click(broken, in: controller)

        let dialog = try XCTUnwrap(controller.visibleDialog, "the click asked nothing")
        XCTAssertEqual(dialog.sessionID, broken.id)
        let widget = try XCTUnwrap(dialog.superview)
        widget.layoutSubtreeIfNeeded()
        XCTAssertEqual(dialog.frame, widget.bounds, "the question covers the whole widget")
        XCTAssertEqual(ended, [], "a click alone ends nothing")
        controller.shutdown()
    }

    func testNoLeavesEverythingAsItWas() throws {
        var ended: [String] = []
        let (controller, broken) = try makeController(ended: { ended.append($0) })
        try click(broken, in: controller)

        try XCTUnwrap(controller.visibleDialog).cancelButton.performClick(nil)

        XCTAssertNil(controller.visibleDialog)
        XCTAssertEqual(ended, [])
        XCTAssertNotNil(controller.currentRow(for: broken.id), "the row is still there")
        controller.shutdown()
    }

    func testYesEndsTheAgentOfTheSessionThatWasClicked() throws {
        var ended: [String] = []
        let (controller, broken) = try makeController(ended: { ended.append($0) })
        try click(broken, in: controller)

        try XCTUnwrap(controller.visibleDialog).endButton.performClick(nil)

        XCTAssertEqual(ended, [broken.id])
        XCTAssertNil(controller.visibleDialog)
        controller.shutdown()
    }

    func testClickingTheSameSessionAgainAsksAgain() throws {
        let (controller, broken) = try makeController(ended: { _ in })
        try click(broken, in: controller)
        try XCTUnwrap(controller.visibleDialog).cancelButton.performClick(nil)

        try click(broken, in: controller)

        XCTAssertEqual(controller.visibleDialog?.sessionID, broken.id)
        controller.shutdown()
    }

    /// A question whose yes could no longer do anything closes the next time the widget is
    /// drawn, as the menu's does: the session is still broken, but nothing here can end it.
    func testTheQuestionClosesWhenNothingCanEndTheAgentAnyMore() throws {
        var ending: AgentEnding? = self.ending
        let (controller, broken) = try makeController(ended: { _ in }, reach: { _ in .closedTerminal(ending) })
        try click(broken, in: controller)
        XCTAssertNotNil(controller.visibleDialog)

        ending = nil
        let other = testSession(index: 1, title: "Another", phase: .executing, lastObservedAt: now)
        controller.render(WidgetState(sessions: [broken, other]))

        XCTAssertNil(controller.visibleDialog)
        controller.shutdown()
    }

    /// One answer per question. The buttons stay on screen while the question fades, and a
    /// second press there would end the agent twice.
    func testOnlyTheFirstAnswerCounts() throws {
        var ended: [String] = []
        let (controller, broken) = try makeController(ended: { ended.append($0) })
        try click(broken, in: controller)
        let dialog = try XCTUnwrap(controller.visibleDialog)

        dialog.endButton.performClick(nil)
        dialog.endButton.performClick(nil)
        dialog.cancelButton.performClick(nil)

        XCTAssertEqual(ended, [broken.id])

        try click(broken, in: controller)
        let next = try XCTUnwrap(controller.visibleDialog)
        next.cancelButton.performClick(nil)
        next.endButton.performClick(nil)

        XCTAssertEqual(ended, [broken.id], "a no is an answer too")
        controller.shutdown()
    }

    /// A new size reaches an open question as well as the rows under it.
    func testAnOpenQuestionTakesANewSize() throws {
        let (controller, broken) = try makeController(ended: { _ in })
        try click(broken, in: controller)

        controller.setScale(1.5)

        let dialog = try XCTUnwrap(controller.visibleDialog)
        XCTAssertEqual(dialog.style.scale, 1.5)
        XCTAssertEqual(dialog.sessionID, broken.id)
        controller.shutdown()
    }

    /// A question about a session that has since gone, or come back to its terminal, is no
    /// longer the question.
    func testTheQuestionClosesWhenItsSessionIsNoLongerBroken() throws {
        let (controller, broken) = try makeController(ended: { _ in })
        try click(broken, in: controller)

        var recovered = broken
        recovered.phase = .idle
        controller.render(WidgetState(sessions: [recovered]))
        XCTAssertNil(controller.visibleDialog, "it came back to its terminal")

        controller.render(WidgetState(sessions: [broken]))
        try click(broken, in: controller)
        controller.render(WidgetState(sessions: []))
        XCTAssertNil(controller.visibleDialog, "it went")
        controller.shutdown()
    }

    /// The rows' own tracking goes on under the dialog; a card over it would read as part of
    /// the question.
    func testNoHoverCardOpensOverTheQuestion() throws {
        let (controller, broken) = try makeController(ended: { _ in })
        try click(broken, in: controller)
        let row = try XCTUnwrap(controller.currentRow(for: broken.id))

        controller.hoverChanged(row, isInside: true)
        controller.showHoverCard(for: broken.id)

        XCTAssertNil(controller.visibleHoverCardText)
        controller.shutdown()
    }

    /// A press anywhere on the widget but a button belongs to the dialog, so it can reach
    /// neither the row under it nor the start of a move.
    func testOnlyTheButtonsTakeAPress() throws {
        let dialog = try laidOutDialog(size: NSSize(width: 420, height: 300))

        XCTAssertTrue(dialog.hitTest(NSPoint(x: 5, y: 5)) === dialog)
        let end = dialog.endButton.convert(
            NSPoint(x: dialog.endButton.bounds.midX, y: dialog.endButton.bounds.midY), to: dialog)
        XCTAssertTrue(dialog.hitTest(end) === dialog.endButton)
        XCTAssertFalse(dialog.mouseDownCanMoveWindow)
        XCTAssertTrue(dialog.endButton.acceptsFirstMouse(for: nil), "the panel is never key")
    }

    /// The smallest widget, at every size on offer, takes the one line over the buttons, and
    /// everything in it stays inside the widget and clear of everything else.
    func testTheQuestionFitsTheSmallestWidgetAtEverySize() throws {
        for scale in WidgetSettingsStore.offeredScales {
            let style = WidgetStyle(scale: scale)
            let dialog = try laidOutDialog(size: style.minimumWindowSize, style: style)
            let percent = Int(scale * 100)

            XCTAssertTrue(dialog.isCompact, "at \(percent)%")
            let parts = visibleParts(of: dialog)
            for (index, part) in parts.enumerated() {
                XCTAssertTrue(dialog.bounds.contains(part), "at \(percent)% \(part) leaves the widget")
                for other in parts[(index + 1)...] {
                    XCTAssertFalse(part.intersects(other), "at \(percent)% \(part) and \(other) meet")
                }
            }
        }
    }

    /// Reported on 2026-09-30 from a screen of one pixel per point, measured on macOS 15.3.1:
    /// the question's text was soft. Centring by halves put the card, and everything on it,
    /// between two pixels; a line of text that starts half a pixel off is drawn across both.
    func testEveryPartOfTheQuestionStandsOnWholePoints() throws {
        for size in [NSSize(width: 331, height: 173), NSSize(width: 340, height: 200), NSSize(width: 207, height: 57)] {
            for scale in WidgetSettingsStore.offeredScales {
                let dialog = try laidOutDialog(size: size, style: WidgetStyle(scale: scale))
                for part in visibleParts(of: dialog) {
                    XCTAssertEqual(part, part.integral, "at \(Int(scale * 100))% in \(size), \(part) is between pixels")
                }
            }
        }
    }

    func testARoomyWidgetExplainsAndNamesTheSession() throws {
        let dialog = try laidOutDialog(size: NSSize(width: 420, height: 300))

        XCTAssertFalse(dialog.isCompact)
        XCTAssertEqual(visibleParts(of: dialog).count, 4, "a heading, a sentence and two buttons")
        XCTAssertTrue(EndAgentDialog.explanation(naming: "Документация проекта").contains("“Документация проекта”"))
        XCTAssertTrue(EndAgentDialog.explanation(naming: nil).hasPrefix("This session"))
    }

    /// A headless run is at work, not broken, and its click puts the same question about it.
    func testAClickOnAHeadlessRunAsksAndYesEndsIt() throws {
        var ended: [String] = []
        let ending = AgentEnding.terminate(processID: 7220)
        let run = testSession(
            index: 0, title: "Nightly check", phase: .executing, clientKind: .headless, lastObservedAt: now)
        let (controller, _) = try makeController(
            ended: { ended.append($0) }, reach: { _ in .headlessRun(ending) }, session: run,
            focus: { _ in .asksToEndAgent(ending) })

        try click(run, in: controller)
        let dialog = try XCTUnwrap(controller.visibleDialog, "the click asked nothing")
        XCTAssertEqual(dialog.sessionID, run.id)
        XCTAssertEqual(ended, [])

        dialog.endButton.performClick(nil)

        XCTAssertEqual(ended, [run.id])
        controller.shutdown()
    }

    // MARK: - Scaffolding

    private func click(_ session: SessionSnapshot, in controller: HUDPanelController) throws {
        XCTAssertTrue(try XCTUnwrap(controller.currentRow(for: session.id)).accessibilityPerformPress())
    }

    private func makeController(
        ended: @escaping (String) -> Void,
        reach: ((SessionSnapshot) -> SessionReach)? = nil,
        session: SessionSnapshot? = nil,
        focus: ((SessionSnapshot) -> SessionClick)? = nil
    ) throws -> (HUDPanelController, SessionSnapshot) {
        let preferences = try isolatedPreferences()
        let frameStore = HUDFrameStore(preferences: preferences)
        preferences.seed(frameStore.defaultValues)
        let controller = HUDPanelController(
            reach: reach ?? { [ending] _ in .closedTerminal(ending) },
            focus: focus ?? { [ending] snapshot in snapshot.phase == .terminalClosed ? .asksToEndAgent(ending) : .raised
            },
            remove: { _ in },
            endAgent: ended,
            background: .graphite,
            lampScheme: LampScheme(),
            backgroundOpacity: 1,
            frameStore: frameStore,
            settings: WidgetSettingsStore(preferences: preferences),
            rowLayouts: RowLayoutStore(preferences: preferences)
        )
        // Where the supervisor would ask the core: something can still end the agent.
        controller.questionHolds = { [ending] session in
            guard let session else { return false }
            switch reach?(session) ?? .closedTerminal(ending) {
            case .closedTerminal(.some): return session.phase == .terminalClosed
            case .headlessRun(.some): return session.phase != .sessionClosed
            default: return false
            }
        }
        controller.showWindow(nil)
        let broken =
            session ?? testSession(index: 0, title: "Документация проекта", phase: .terminalClosed, lastObservedAt: now)
        controller.render(WidgetState(sessions: [broken]))
        return (controller, broken)
    }

    private func laidOutDialog(size: NSSize, style: WidgetStyle = .standard) throws -> EndAgentDialog {
        let dialog = EndAgentDialog(
            sessionID: "claude:session-0", sessionName: "Документация проекта", style: style,
            onCancel: {}, onEnd: {})
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = dialog
        dialog.layoutSubtreeIfNeeded()
        return dialog
    }

    /// The frame of every label and button showing, in the dialog's own coordinates.
    private func visibleParts(of dialog: EndAgentDialog) -> [NSRect] {
        func leaves(_ view: NSView) -> [NSView] {
            view.subviews.filter { !$0.isHidden }.flatMap { $0 is NSTextField || $0 is NSButton ? [$0] : leaves($0) }
        }
        return leaves(dialog).map { $0.convert($0.bounds, to: dialog) }
    }
}
