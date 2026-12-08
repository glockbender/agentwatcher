import AgentWatchCoreBridge
import AgentWatchTestSupport
import XCTest

@testable import AgentWatchCore

/// Whether a session has worked, which block it is in, and the order a list shows them in.
final class SessionOrderingTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 10_000)

    // MARK: - Whether a session has worked

    func testASessionThatHasOnlyStartedHasNotWorked() {
        let started = SessionReducer.reduce(
            testSession(phase: .idle, lastObservedAt: start),
            event: .sessionStarted(mode: nil, at: start)
        )

        XCTAssertFalse(started.hasWorked)
    }

    /// Once is enough, and it is never taken back: finishing, resting, losing the signal and
    /// closing all leave a session that has worked.
    func testATurnMarksASessionAsHavingWorkedForGood() {
        var session = testSession(phase: .idle, lastObservedAt: start)
        session = SessionReducer.reduce(session, event: .turnStarted(mode: .standard, at: start))
        XCTAssertTrue(session.hasWorked)

        for event: SessionEvent in [
            .turnCompleted(at: start + 1),
            .sessionStarted(mode: nil, at: start + 2),
            .disconnected(at: start + 3),
            .sessionClosed(at: start + 4),
        ] {
            session = SessionReducer.reduce(session, event: event)
            XCTAssertTrue(session.hasWorked, "\(event) took it back")
        }
    }

    /// The phases a session reaches only once a turn has begun, written out.
    func testEveryPhaseSaysWhetherASessionInItHasWorked() {
        let working: Set<SessionPhase> = [
            .planning, .executing, .waitingForChildren, .waitingForUser, .completed, .failed, .rateLimited,
        ]
        for phase in SessionPhase.allCases {
            XCTAssertEqual(phase.meansTheSessionHasWorked, working.contains(phase), "\(phase)")
        }
    }

    /// A memory file written before this was recorded still decodes, and says "not known to
    /// have worked" rather than failing the whole file.
    func testARememberedSessionFromBeforeThisFieldDecodes() throws {
        var session = testSession(phase: .idle, lastObservedAt: start)
        session.workedOnce = true
        var object = try XCTUnwrap(
            JSONSerialization.jsonObject(with: JSONEncoder().encode(session)) as? [String: Any]
        )
        XCTAssertNotNil(object.removeValue(forKey: "workedOnce"), "the field is not where this test looks")

        let decoded = try JSONDecoder().decode(
            SessionSnapshot.self,
            from: JSONSerialization.data(withJSONObject: object)
        )

        XCTAssertFalse(decoded.hasWorked)
    }

    // MARK: - Blocks

    func testAConfirmedWaitFromOldHistoryProvesTheSessionHasWorked() throws {
        let dialog = AwaitedDialog(agentID: nil, activityID: "tool", kind: .approval)
        var old = testSession(phase: .waitingForUser, lastObservedAt: start)
        old.setAwaitedDialogs([dialog])
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(old)) as? [String: Any])
        object.removeValue(forKey: "workedOnce")
        let decoded = try JSONDecoder().decode(
            SessionSnapshot.self, from: JSONSerialization.data(withJSONObject: object))
        XCTAssertNil(decoded.workedOnce)
        var engine = SessionStateEngine()
        engine.restore([decoded])
        let evidence = SessionHistory.RememberedWaitEvidence(
            dialogs: [.init(dialog: dialog, callEndedAt: nil)], newestInterruptionAt: nil)

        let restored = try XCTUnwrap(engine.confirmRememberedWait(forSessionWithID: old.id, evidence: evidence))

        XCTAssertEqual(restored.phase, .waitingForUser)
        XCTAssertTrue(restored.hasWorked)
        XCTAssertEqual(SessionBlock.of(restored, now: start + 3_600), .active)
        let remembered = try JSONDecoder().decode(
            SessionSnapshot.self, from: JSONEncoder().encode(SessionHistory.remembered(restored)))
        XCTAssertTrue(remembered.hasWorked, "the inferred fact must survive the next restart")
        let idle = SessionReducer.reduce(remembered, event: .sessionStarted(mode: nil, at: start + 4_000))
        XCTAssertTrue(idle.hasWorked)
        XCTAssertEqual(SessionBlock.of(idle, now: start + 8_000), .active)
    }

    func testEachSessionIsInTheBlockItsStateNames() {
        let expected: [(SessionPhase, SessionBlock)] = [
            (.planning, .active), (.executing, .active), (.waitingForChildren, .active),
            (.waitingForUser, .active), (.completed, .active), (.idle, .active),
            (.failed, .broken), (.disconnected, .inactive), (.terminalClosed, .broken),
            (.sessionClosed, .closed), (.rateLimited, .inactive),
        ]
        XCTAssertEqual(expected.count, SessionPhase.allCases.count, "a new phase needs a block")
        for (phase, block) in expected {
            let session = worked(testSession(phase: phase, lastObservedAt: start))
            XCTAssertEqual(SessionBlock.of(session, now: start), block, "\(phase)")
        }
    }

    /// A session opened a moment ago is not forgotten yet: it stays among the active until it
    /// has been silent as long as it takes for its `×` to start working.
    func testASessionThatNeverWorkedDropsDownWhenItsDismissButtonWakesUp() throws {
        let session = testSession(phase: .idle, lastObservedAt: start)
        let wakes = try XCTUnwrap(SessionPresence.dismissal(of: session, now: start).becomesDismissibleAt)

        XCTAssertEqual(SessionBlock.of(session, now: wakes - 1), .active)
        XCTAssertEqual(SessionBlock.of(session, now: wakes), .inactive)
        XCTAssertEqual(
            SessionBlock.of(worked(session), now: wakes + 3_600),
            .active,
            "a session that has worked is never counted as one that never started"
        )
    }

    /// Every block, once each, whatever the file said — a block left out would take its
    /// sessions out of the widget with it.
    func testAStoredBlockOrderAlwaysHoldsEveryBlockOnce() {
        XCTAssertEqual(
            SessionBlock.normalized(["closed", "sleeping", "closed", "active"]),
            [.closed, .active, .inactive, .broken]
        )
        XCTAssertEqual(SessionBlock.normalized([]), SessionBlock.defaultOrder)
    }

    // MARK: - Order

    func testArrivalKeepsTheOrderSessionsCameInAndSinksTheClosed() {
        var ordering = SessionOrdering()
        let sessions = [
            session(2, .executing), session(0, .sessionClosed), session(1, .idle),
        ]

        let ordered = ordering.order(sessions, mode: .arrival, blocks: SessionBlock.defaultOrder, now: start)

        XCTAssertEqual(ordered.map(\.arrivalIndex), [1, 2, 0])
    }

    func testRecentActivityPutsWhateverSpokeLastFirstAndSinksTheClosed() {
        var ordering = SessionOrdering()
        let sessions = [
            session(0, .idle, at: start + 1),
            session(1, .executing, at: start + 3),
            session(2, .sessionClosed, at: start + 9),
            session(3, .completed, at: start + 2),
        ]

        let ordered = ordering.order(sessions, mode: .recentActivity, blocks: SessionBlock.defaultOrder, now: start)

        XCTAssertEqual(ordered.map(\.arrivalIndex), [1, 3, 0, 2])
    }

    /// Groups in the icon's reading order, closed last, and in each group the session that
    /// joined it last comes first.
    func testAttentionGroupsSessionsAndPutsTheLatestToJoinAGroupFirst() {
        var ordering = SessionOrdering()
        var sessions = [session(0, .executing), session(1, .executing), session(2, .waitingForUser)]
        XCTAssertEqual(order(&ordering, sessions, .attention), [2, 1, 0], "the newer arrival is first")

        sessions[0] = session(0, .completed, at: start + 5)
        XCTAssertEqual(order(&ordering, sessions, .attention), [2, 1, 0])

        sessions[1] = session(1, .completed, at: start + 6)
        XCTAssertEqual(order(&ordering, sessions, .attention), [2, 1, 0], "1 finished after 0")

        sessions[0] = session(0, .executing, at: start + 7)
        sessions[0] = session(0, .completed, at: start + 8)
        XCTAssertEqual(
            order(&ordering, sessions, .attention),
            [2, 1, 0],
            "a group change the list never saw is no change"
        )
    }

    func testBlocksFollowTheChosenOrderAndPutTheLatestToJoinABlockFirst() {
        var ordering = SessionOrdering()
        var sessions = [
            worked(session(0, .completed)),
            worked(session(1, .executing)),
            worked(session(2, .sessionClosed)),
            worked(session(3, .failed)),
        ]
        let chosen: [SessionBlock] = [.broken, .active, .closed, .inactive]

        XCTAssertEqual(order(&ordering, sessions, .blocks, chosen), [3, 1, 0, 2])

        sessions[1] = worked(session(1, .failed, at: start + 5))
        XCTAssertEqual(order(&ordering, sessions, .blocks, chosen), [1, 3, 0, 2], "1 joined the broken last")
    }

    /// Moving a block moves where its sessions are shown, not when each joined it. Remembered
    /// by the block's place, every session would count as joining anew, and the order inside
    /// would fall back to their last events — here, the other way round.
    func testRearrangingTheBlocksKeepsTheOrderInsideEach() {
        var ordering = SessionOrdering()
        var sessions = [worked(session(0, .disconnected, at: start)), worked(session(1, .executing, at: start + 1))]
        _ = order(&ordering, sessions, .blocks)
        sessions[0] = worked(session(0, .executing, at: start + 5))
        XCTAssertEqual(order(&ordering, sessions, .blocks), [0, 1], "0 joined the active last")
        sessions[1] = worked(session(1, .completed, at: start + 10))
        XCTAssertEqual(order(&ordering, sessions, .blocks), [0, 1], "a change inside a block moves nothing")

        XCTAssertEqual(order(&ordering, sessions, .blocks, [.closed, .active, .broken, .inactive]), [0, 1])
    }

    /// The one change no event announces. It is noticed by the next ordering after the moment,
    /// and the session is placed as if it had joined the block at that moment.
    func testASessionDropsIntoNeverStartedByTimeAlone() throws {
        var ordering = SessionOrdering()
        let quiet = session(0, .idle)
        let busy = worked(session(1, .completed, at: start + 60))
        let wakes = try XCTUnwrap(SessionPresence.dismissal(of: quiet, now: start).becomesDismissibleAt)

        XCTAssertEqual(order(&ordering, [quiet, busy], .blocks, now: wakes - 1), [1, 0])
        XCTAssertEqual(
            ordering.order(
                [quiet, busy], mode: .blocks, blocks: [.inactive, .active, .broken, .closed], now: wakes
            )
            .map(\.arrivalIndex),
            [0, 1]
        )
    }

    /// Several sessions found in a new block by one ordering are placed by when each got there,
    /// not by where they happened to sit in the list handed over.
    func testSessionsThatJoinedABlockUnseenArePlacedByWhenTheyJoined() {
        var ordering = SessionOrdering()
        let sessions = [
            worked(session(0, .failed, at: start + 30)),
            worked(session(1, .failed, at: start + 10)),
            worked(session(2, .failed, at: start + 20)),
        ]

        XCTAssertEqual(order(&ordering, sessions, .blocks), [0, 2, 1])
    }

    /// A lost signal and a closed terminal are the app's findings, not the session's events:
    /// the reducer dates a lost signal at the last thing heard, and a closed terminal keeps its
    /// silence. Placed by that date, a session that has only just lost its signal sank below
    /// one that failed long before — the reverse of "the latest to join comes first". They
    /// joined when the list first saw them.
    func testAFindingJoinsItsBlockWhenTheListSeesItNotWhenTheSessionLastSpoke() {
        var ordering = SessionOrdering()
        let failed = worked(session(0, .failed, at: start + 20))
        let hung = worked(session(2, .terminalClosed, at: start + 5))
        let lost = worked(session(1, .disconnected, at: start + 10))
        let resting = session(3, .idle, at: start - 3_600)

        XCTAssertEqual(
            order(&ordering, [failed, hung, lost, resting], .blocks, now: start + 40),
            [1, 3, 2, 0],
            "each finding joined at the moment the list saw it, after what came before it"
        )
    }

    /// By state, silence moves nobody: a session that never worked is quiet from its start, so
    /// it joined the quiet group at its last event even once the half hour has run out. Dated
    /// by the silence instead — the blocks' rule — it would count as joining after one that
    /// really went quiet later, and come first; here it came out as `[0, 1]`.
    func testByStateTheSilenceDoesNotDateAJoin() {
        var ordering = SessionOrdering()
        let longQuiet = session(0, .idle, at: start)
        let laterQuiet = session(1, .idle, at: start + 1_200)

        XCTAssertEqual(order(&ordering, [longQuiet, laterQuiet], .attention, now: start + 2_400), [1, 0])
    }

    /// No signal is the app not hearing, and after a restart every remembered session is in it
    /// until it speaks. As broken, a restart filled that block with sessions that had never
    /// even started.
    func testNoSignalIsInactiveNotBroken() {
        let neverWorked = testSession(phase: .disconnected, lastObservedAt: start)

        XCTAssertEqual(SessionBlock.of(neverWorked, now: start), .inactive)
        XCTAssertEqual(SessionBlock.of(worked(neverWorked), now: start), .inactive)
    }

    func testOrderingTheSameSessionsAgainChangesNothing() {
        var ordering = SessionOrdering()
        let sessions = [worked(session(0, .completed)), worked(session(1, .executing)), session(2, .idle)]
        let first = order(&ordering, sessions, .blocks)

        XCTAssertEqual(order(&ordering, sessions, .blocks), first)
        XCTAssertEqual(order(&ordering, sessions.reversed(), .blocks), first, "the order handed over does not matter")
    }

    // MARK: - Rules the other cases leave open

    /// Two sessions heard from at one moment are listed as they arrived, whatever order they are
    /// handed over in.
    func testSessionsHeardFromAtOneMomentAreListedAsTheyArrived() {
        var ordering = SessionOrdering()
        let first = session(0, .executing, at: start + 5)
        let second = session(1, .executing, at: start + 5)

        XCTAssertEqual(order(&ordering, [second, first], .recentActivity), [0, 1])
    }

    /// The stored order of blocks is put right before it gets here, but a list that names fewer
    /// blocks must still lose no session: one in a block the list leaves out goes last.
    func testASessionInABlockTheGivenOrderLeavesOutGoesLast() {
        var ordering = SessionOrdering()
        let closed = session(0, .sessionClosed, at: start + 50)
        let busy = session(1, .executing, at: start + 10)

        XCTAssertEqual(order(&ordering, [closed, busy], .blocks, [.active]), [1, 0])
    }

    /// A session that left the list is forgotten, so one that comes back joins its group anew:
    /// it is the latest there, not where it was.
    func testASessionThatLeftAndCameBackJoinsItsGroupAnew() {
        var ordering = SessionOrdering()
        let early = session(0, .executing, at: start + 1)
        let late = session(1, .executing, at: start + 2)

        XCTAssertEqual(order(&ordering, [early, late], .attention), [1, 0])
        XCTAssertEqual(order(&ordering, [late], .attention), [1])
        XCTAssertEqual(order(&ordering, [early, late], .attention), [0, 1])
    }

    /// Two sessions found in a group at once, with one date between them, are numbered as they
    /// arrived — so the later arrival is the later to join, and comes first.
    func testSessionsFoundInAGroupAtOneMomentAreNumberedAsTheyArrived() {
        var ordering = SessionOrdering()
        let first = session(0, .executing, at: start + 5)
        let second = session(1, .executing, at: start + 5)

        XCTAssertEqual(order(&ordering, [second, first], .attention), [1, 0])
    }

    /// Two ways into the inactive block, and each has its own date. A session that never
    /// worked got there when its silence ran out, which is later than the last thing it said.
    /// A session stopped by a limit got there at the limit, and its silence has nothing to do
    /// with it.
    func testASilentSessionJoinedTheInactiveWhenItsSilenceRanOutAndALimitedOneAtItsLimit() {
        var ordering = SessionOrdering()
        let silent = session(0, .idle, at: start)
        let limited = worked(session(1, .rateLimited, at: start + 60))
        let silenceEnds = SessionPresence.silenceEnds(for: silent)
        XCTAssertLessThan(limited.lastObservedAt, silenceEnds)
        XCTAssertGreaterThan(SessionPresence.silenceEnds(for: limited), silenceEnds)
        let now = SessionPresence.silenceEnds(for: limited) + 60
        XCTAssertEqual(SessionBlock.of(silent, now: now), .inactive)
        XCTAssertEqual(SessionBlock.of(limited, now: now), .inactive)

        XCTAssertEqual(
            order(&ordering, [limited, silent], .blocks, now: now),
            [0, 1],
            "the silence ran out after the limit was reached"
        )
    }

    /// A session with no signal joined its attention group when the list found it so, not at
    /// the last thing it said.
    func testASessionFoundWithoutASignalJoinedItsAttentionGroupWhenItWasFound() {
        var ordering = SessionOrdering()
        let lost = session(0, .disconnected, at: start)
        let resting = session(1, .idle, at: start + 100)

        XCTAssertEqual(order(&ordering, [resting, lost], .attention, now: start + 200), [0, 1])
    }

    // MARK: - Holding places

    /// While the pointer is over the widget, rows keep the places they have. A new session
    /// goes to the end, where it moves nothing; one that is gone simply leaves.
    func testHoldingPlacesKeepsTheShownOrderAndAddsNewcomersAtTheEnd() {
        let ordered = [session(3, .idle), session(0, .idle), session(2, .idle)]

        let held = SessionOrdering.holdingPlaces(
            of: ["claude:session-2", "claude:session-1", "claude:session-0"],
            in: ordered
        )

        XCTAssertEqual(held.map(\.arrivalIndex), [2, 0, 3])
    }

    // MARK: - Helpers

    private func session(_ index: Int, _ phase: SessionPhase, at observed: Date? = nil) -> SessionSnapshot {
        testSession(index: index, phase: phase, lastObservedAt: observed ?? start + TimeInterval(index))
    }

    private func worked(_ snapshot: SessionSnapshot) -> SessionSnapshot {
        var worked = snapshot
        worked.workedOnce = true
        return worked
    }

    private func order(
        _ ordering: inout SessionOrdering,
        _ sessions: [SessionSnapshot],
        _ mode: SessionOrder,
        _ blocks: [SessionBlock] = SessionBlock.defaultOrder,
        now: Date? = nil
    ) -> [Int] {
        ordering.order(sessions, mode: mode, blocks: blocks, now: now ?? start).map(\.arrivalIndex)
    }
}
