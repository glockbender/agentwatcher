import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

/// A made-up list that plays through the kind of day the widget sees, for the settings window
/// to show what an order does with it.
///
/// A loop: every session ends the eight steps in the phase it started in, so the list can play
/// forever without a jump back to the start. Each step changes one session, which is all a
/// person needs to follow a row: something happened, and it moved or it did not.
///
/// Seven sessions, one per thing an order has to place — at work, waiting, finished, opened and
/// never used, lost, failed, closed — so that every block of `SessionBlock` has something in it.
///
/// The core makes the list and plays it (`SettingsWindowCore`); this keeps what it answered.
struct SessionOrderDemo {
    /// The core's last answer, handed back with the next step.
    private(set) var asked: SettingsWindowCore.Demo

    var sessions: [SessionSnapshot] { asked.sessions }
    var now: Date { Date(timeIntervalSinceReferenceDate: asked.now) }
    var step: Int { asked.step }

    /// How far the demo's clock moves each step. Also what the window waits between steps.
    @MainActor static var stepInterval: TimeInterval { ThemeInUse.timing.widget.orderExampleStep }

    /// Whether the window plays the list for this order. Only where rows move by themselves:
    /// in the arrival order nothing does.
    static func plays(_ order: SessionOrder) -> Bool {
        SettingsWindowCore.orderDemoPlays(order: order.rawValue)
    }

    init(now: Date = Date(timeIntervalSince1970: 1_000_000)) {
        asked = SettingsWindowCore.orderDemoStart(now: now)
    }

    /// The next step, and the clock moves on with it: the session that changed is the one
    /// heard from last.
    @MainActor mutating func advance() {
        advance(by: Self.stepInterval)
    }

    /// The next step, `interval` later. A step the core refuses leaves the list as it stands.
    mutating func advance(by interval: TimeInterval) {
        asked = SettingsWindowCore.orderDemoAdvance(asked, step: interval) ?? asked
    }
}
