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
struct SessionOrderDemo {
    private(set) var sessions: [SessionSnapshot]
    private(set) var now: Date
    private(set) var step = 0
    /// The core's own count of the clock and the sessions' moments, kept to hand back.
    private var exact: SettingsWindowCore.Demo.Exact?

    /// How far the demo's clock moves each step. Also what the window waits between steps.
    @MainActor static var stepInterval: TimeInterval { ThemeInUse.timing.widget.orderExampleStep }

    /// Who changes, and into what — eight steps that bring every session back where it began.
    static let script: [(index: Int, phase: SessionPhase)] = [
        (2, .executing),
        (0, .completed),
        (1, .executing),
        (4, .executing),
        (2, .completed),
        (1, .waitingForUser),
        (0, .executing),
        (4, .failed),
    ]

    /// Whether the window plays the list for this order. Only where rows move by themselves:
    /// in the arrival order nothing does.
    static func plays(_ order: SessionOrder) -> Bool {
        SettingsWindowCore.orderDemoPlays(order: order.rawValue) ?? unansweredPlays(order)
    }

    static func unansweredPlays(_ order: SessionOrder) -> Bool {
        switch order {
        case .recentActivity, .attention: true
        case .arrival, .blocks: false
        }
    }

    /// The list as the core starts it (`SettingsWindowCore`), else as the Swift rules below do;
    /// `SettingsDecisionsTests` holds the two equal.
    init(now: Date = Date(timeIntervalSince1970: 1_000_000)) {
        if let demo = SettingsWindowCore.orderDemoStart(now: now) {
            self.init(demo)
        } else {
            self.init(unansweredAt: now)
        }
    }

    init(unansweredAt now: Date) {
        self.now = now
        sessions = Self.cast(at: now)
    }

    private init(_ demo: SettingsWindowCore.Demo) {
        sessions = demo.sessions
        now = Date(timeIntervalSinceReferenceDate: demo.now)
        step = demo.step
        exact = demo.exact
    }

    /// The list as the core is asked about it. A list the Swift rules played has no count of the
    /// core's: its moments are taken to the nearest nanosecond.
    var asked: SettingsWindowCore.Demo {
        // A moment no Int64 holds becomes 0, which the core refuses as not the list's own, and
        // the Swift rules play the step.
        let nanoseconds = { (date: Date) -> Int64 in Int64(exactly: (date.timeIntervalSince1970 * 1e9).rounded()) ?? 0 }
        return SettingsWindowCore.Demo(
            sessions: sessions, now: now.timeIntervalSinceReferenceDate, step: step,
            exact: exact ?? .init(now: nanoseconds(now), heard: sessions.map { nanoseconds($0.lastObservedAt) }))
    }

    /// The next step, and the clock moves on with it: the session that changed is the one
    /// heard from last.
    @MainActor mutating func advance() {
        advance(by: Self.stepInterval)
    }

    /// The next step, `interval` later: the core's, else the Swift rule's.
    mutating func advance(by interval: TimeInterval) {
        if let demo = SettingsWindowCore.orderDemoAdvance(asked, step: interval) {
            self = Self(demo)
        } else {
            unansweredAdvance(by: interval)
        }
    }

    mutating func unansweredAdvance(by interval: TimeInterval) {
        exact = nil
        let (index, phase) = Self.script[step % Self.script.count]
        now += interval
        sessions[index].phase = phase
        sessions[index].lastObservedAt = now
        if phase.meansTheSessionHasWorked {
            sessions[index].workedOnce = true
        }
        step += 1
    }

    private static func cast(at now: Date) -> [SessionSnapshot] {
        [
            session(0, "Fix the flaky login test", .executing, heard: now - 4, worked: true),
            session(1, "Port the probe to the new API", .waitingForUser, heard: now - 30, worked: true),
            session(2, "Review the release notes", .completed, heard: now - 90, worked: true),
            // Opened long enough ago to have dropped out of the active ones, and never asked a
            // thing — the row names its project, the way a real one does.
            session(3, nil, .idle, heard: now - 7_200, worked: false),
            session(4, "Refactor the ingress", .failed, heard: now - 240, worked: true),
            session(5, "Update the dependencies", .sessionClosed, heard: now - 600, worked: true),
            session(6, "Tidy the changelog", .disconnected, heard: now - 2_400, worked: true),
        ]
    }

    private static func session(
        _ index: Int,
        _ title: String?,
        _ phase: SessionPhase,
        heard: Date,
        worked: Bool
    ) -> SessionSnapshot {
        var session = SessionSnapshot(
            id: "demo:session-\(index)",
            source: index.isMultiple(of: 2) ? .claude : .codex,
            arrivalIndex: index,
            title: title,
            projectName: "agent-watch",
            phase: phase,
            lastObservedAt: heard,
            clientKind: .cli
        )
        session.workedOnce = worked
        return session
    }
}
