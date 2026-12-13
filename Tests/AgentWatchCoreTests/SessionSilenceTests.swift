import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchCore

/// When there is any point reading a transcript. Whether a session's quiet is a fault is the
/// core's rule, and its cases are in `native/core/tests/session.rs` under the names they had here.
final class SessionSilenceTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 4_000)

    /// Two questions that used to be one. Whether quiet is a fault has not changed: a person
    /// answering a dialog takes as long as they take. Whether quiet is worth reading has — a
    /// dialog dismissed with Esc writes `[Request interrupted by user for tool use]` into the
    /// transcript and fires no hook, so the wait can end with nobody announcing it, and a
    /// reader that skipped the waiting row left it asking for an approval long withdrawn.
    func testAWaitForAPersonIsWorthReadingThoughItsQuietIsNoFault() {
        XCTAssertTrue(SessionSilence.mayEndWithoutAHook(snapshot(phase: .waitingForUser)), "something to look for")

        for phase in [SessionPhase.planning, .executing, .waitingForChildren] {
            XCTAssertTrue(SessionSilence.mayEndWithoutAHook(snapshot(phase: phase)), "\(phase)")
        }
        for phase in [SessionPhase.idle, .completed, .failed, .disconnected, .sessionClosed] {
            XCTAssertFalse(SessionSilence.mayEndWithoutAHook(snapshot(phase: phase)), "\(phase) ends only by a hook")
        }
    }

    // MARK: - Helpers

    private func snapshot(phase: SessionPhase) -> SessionSnapshot {
        testSession(phase: phase, lastObservedAt: start)
    }
}
