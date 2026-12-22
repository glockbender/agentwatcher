import AgentWatchCore
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchApp

/// The order the rows stand in.
@MainActor
final class WidgetLayoutTests: XCTestCase {
    func testLiveSessionsKeepTheOrderTheyArrivedIn() {
        let sessions = [session(arrivalIndex: 2), session(arrivalIndex: 0), session(arrivalIndex: 1)]

        XCTAssertEqual(orderedForDisplay(sessions).map(\.arrivalIndex), [0, 1, 2])
    }

    /// The complaint this answers: sorting by the most recent event kept lifting whichever
    /// session had just spoken to the top, so rows moved under the pointer.
    func testTheMostRecentEventDoesNotChangeTheOrder() {
        var older = session(arrivalIndex: 0)
        older.lastObservedAt = Date(timeIntervalSince1970: 0)
        var newer = session(arrivalIndex: 1)
        newer.lastObservedAt = Date(timeIntervalSince1970: 10_000)

        XCTAssertEqual(orderedForDisplay([older, newer]).map(\.arrivalIndex), [0, 1])
        XCTAssertEqual(orderedForDisplay([newer, older]).map(\.arrivalIndex), [0, 1])
    }

    func testClosedSessionsSinkBelowTheLiveOnesAndKeepTheirOwnOrder() {
        var firstClosed = session(arrivalIndex: 0)
        firstClosed.phase = .sessionClosed
        var secondClosed = session(arrivalIndex: 1)
        secondClosed.phase = .sessionClosed
        let live = session(arrivalIndex: 2)

        XCTAssertEqual(
            orderedForDisplay([firstClosed, secondClosed, live]).map(\.arrivalIndex),
            [2, 0, 1]
        )
    }

    /// `no signal` is reversible: one event brings the session back. Sinking it would move
    /// the row twice for a state that may not last a minute.
    func testADisconnectedSessionStaysWhereItIs() {
        var disconnected = session(arrivalIndex: 0)
        disconnected.phase = .disconnected

        XCTAssertEqual(orderedForDisplay([session(arrivalIndex: 1), disconnected]).map(\.arrivalIndex), [0, 1])
    }

    private func session(arrivalIndex: Int) -> SessionSnapshot {
        testSession(index: arrivalIndex, lastObservedAt: Date(timeIntervalSince1970: 1_000))
    }
}
