import AgentWatchCoreBridge
import AgentWatchTestSupport
import Foundation
import XCTest

@testable import AgentWatchCore

/// The row's `×` and the silence rule, exercised without the application. The `×` is the Rust
/// core's rule (`presence.rs`), asked here through the bridge the app asks it through; the same
/// cases stand in `native/core/tests/presence.rs`.
final class SessionPresenceTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_700_000_000)

    private func dismissal(
        of snapshot: SessionSnapshot, now: Date, file: StaticString = #filePath, line: UInt = #line
    ) -> RowDismissal {
        guard let dismissal = RowCore.dismissals(of: [snapshot], now: now)?.first ?? nil else {
            XCTFail("The core did not answer for \(snapshot.id)", file: file, line: line)
            return .now
        }
        return dismissal
    }

    /// Two rules answered the same question with their own switch, in opposite directions,
    /// and nothing checked that they agreed. Now one of them is the definition — so this is
    /// what would catch a phase classified one way here and the other way there.
    func testSilenceAndFreshnessAgreeOnEveryPhase() {
        for phase in allPhases {
            var snapshot = snapshot(phase: phase)
            snapshot.phase = phase
            XCTAssertEqual(
                SessionSilence.isExpected(snapshot),
                !SessionFreshnessEvaluator.tracksFreshness(for: phase),
                "\(phase) is classified differently by the two rules"
            )
        }
    }

    func testARowTheAppWillNeverRevisitOnItsOwnCanBeDismissedByHand() {
        XCTAssertEqual(dismissal(of: snapshot(phase: .sessionClosed), now: now), .now)
        XCTAssertEqual(dismissal(of: snapshot(phase: .disconnected), now: now), .now)

        // Waiting for a person is not tracked for freshness — an answer can take an hour — so
        // without the silence rule a session waiting on a completion that never came would
        // blink for attention with nothing able to clear it.
        XCTAssertEqual(
            dismissal(of: snapshot(phase: .waitingForUser), now: now),
            .notOffered(until: now + SessionFreshnessEvaluator.defaultDisconnectAfter))
        var longSilent = snapshot(phase: .waitingForUser)
        longSilent.lastObservedAt = now - SessionFreshnessEvaluator.defaultDisconnectAfter
        XCTAssertEqual(dismissal(of: longSilent, now: now), .now)

        // A fault waits out nothing: every case above waits because the app still believes
        // the row, and a fault is the app saying it does not.
        var faulted = snapshot(phase: .executing)
        faulted.monitoringFault = .transcriptNotFound
        XCTAssertEqual(dismissal(of: faulted, now: now), .now)
    }

    /// The half of the answer the old `Bool` could not carry: a row whose turn has ended
    /// offers its `×` greyed, with the moment it starts working — and a row still live offers
    /// none at all, `idle` included: resting between turns is not finished.
    ///
    /// A limit is an ended turn like the other two, and no more than they are: offered, greyed,
    /// and working only once the same silence has passed.
    func testARowThatIsOverButStillHeldSaysWhenItsButtonStartsWorking() {
        for phase in [SessionPhase.completed, .failed, .rateLimited] {
            XCTAssertEqual(
                dismissal(of: snapshot(phase: phase), now: now),
                .notYet(at: now + SessionFreshnessEvaluator.defaultDisconnectAfter),
                "\(phase) is over, so the button is offered — greyed until then"
            )
        }

        for phase in [SessionPhase.planning, .executing, .waitingForChildren, .waitingForUser, .idle] {
            XCTAssertEqual(
                dismissal(of: snapshot(phase: phase), now: now),
                .notOffered(until: now + SessionFreshnessEvaluator.defaultDisconnectAfter),
                "\(phase) is live work, and a button for it would promise something else"
            )
        }
    }

    /// Reaching a limit says nothing about whether anybody is coming back to the session, so
    /// its row is closed by hand only after the silence every other ended turn waits out.
    func testALimitedRowBecomesDismissibleOnlyAfterTheSilence() {
        let limited = snapshot(phase: .rateLimited)
        let silence = SessionFreshnessEvaluator.defaultDisconnectAfter
        XCTAssertEqual(dismissal(of: limited, now: now), .notYet(at: now + silence))
        XCTAssertEqual(dismissal(of: limited, now: now + silence - 1), .notYet(at: now + silence))
        XCTAssertEqual(dismissal(of: limited, now: now + silence), .now)
    }

    /// Every phase lands in exactly one of the three, and the two that mean "no button now"
    /// are never the same answer — the whole point of splitting the old `Bool` in two.
    func testEveryPhaseGetsOneOfTheThreeAnswers() {
        for phase in allPhases {
            let answer = dismissal(of: snapshot(phase: phase), now: now)
            switch answer {
            case .now:
                XCTAssertNil(answer.becomesDismissibleAt, "\(phase) already offers a working button")
            case .notYet(let at), .notOffered(let at):
                XCTAssertEqual(at, now + SessionFreshnessEvaluator.defaultDisconnectAfter, "\(phase)")
                XCTAssertEqual(answer.becomesDismissibleAt, at, "\(phase)")
            }
        }
    }

    /// Every phase there is, so a phase added later is checked without anybody listing it here.
    private var allPhases: [SessionPhase] {
        SessionPhase.allCases
    }

    private func snapshot(phase: SessionPhase) -> SessionSnapshot {
        testSession(mode: .standard, phase: phase, lastObservedAt: now)
    }
}
