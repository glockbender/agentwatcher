//! Which block a session is in, and the order a list shows sessions in.
//!
//! The cases of `SessionOrderingTests` on the Swift side, under the same names. Three are in
//! `reducer.rs`: `a_session_that_has_only_started_has_not_worked` and
//! `a_turn_marks_a_session_as_having_worked_for_good`, which only the core has now, and
//! `every_phase_says_whether_a_session_in_it_has_worked`. Two are not here at all, because each
//! writes a session as JSON and reads it back, and this crate has no such form of a session:
//! `testARememberedSessionFromBeforeThisFieldDecodes` and
//! `testAConfirmedWaitFromOldHistoryProvesTheSessionHasWorked`. The second has its rule in
//! `remembered_wait.rs`, as `a_wait_that_comes_back_proves_the_session_has_worked`.
//!
//! Six cases before the last one have no twin on the Swift side: each is for a rule of the
//! order that no case there tells apart.

mod support;

use agent_watch_core::presence::RowDismissal;
use agent_watch_core::{
    AgentSource, Moment, SessionBlock, SessionMode, SessionOrder, SessionOrdering, SessionPhase,
    SessionSnapshot, presence,
};
use support::{claude_session, moment, seconds, session_at_index};

fn start() -> Moment {
    moment(10_000)
}

/// `count` seconds after the start.
fn later(count: u64) -> Moment {
    start().after(seconds(count))
}

/// The session `index`, last heard from as many seconds after the start as its index.
fn session(index: u32, phase: SessionPhase) -> SessionSnapshot {
    session_at(index, phase, later(u64::from(index)))
}

/// The session `index`, last heard from at `observed`.
fn session_at(index: u32, phase: SessionPhase, observed: Moment) -> SessionSnapshot {
    session_at_index(
        i64::from(index),
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        observed,
    )
}

fn worked(snapshot: SessionSnapshot) -> SessionSnapshot {
    let mut worked = snapshot;
    worked.worked_once = Some(true);
    worked
}

fn arrival_indexes(ordered: &[&SessionSnapshot]) -> Vec<i64> {
    ordered
        .iter()
        .map(|snapshot| snapshot.arrival_index)
        .collect()
}

/// The arrival indexes of `sessions` as `mode` orders them, with the blocks in `blocks`, at
/// `now`.
fn order_in_at<'a>(
    ordering: &mut SessionOrdering,
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    mode: SessionOrder,
    blocks: &[SessionBlock],
    now: Moment,
) -> Vec<i64> {
    arrival_indexes(&ordering.order(sessions, mode, blocks, now))
}

/// The same with the blocks in the order a fresh install shows them, at the start.
fn order<'a>(
    ordering: &mut SessionOrdering,
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    mode: SessionOrder,
) -> Vec<i64> {
    order_in_at(
        ordering,
        sessions,
        mode,
        &SessionBlock::DEFAULT_ORDER,
        start(),
    )
}

/// The same with the blocks in `blocks`, at the start.
fn order_in<'a>(
    ordering: &mut SessionOrdering,
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    mode: SessionOrder,
    blocks: &[SessionBlock],
) -> Vec<i64> {
    order_in_at(ordering, sessions, mode, blocks, start())
}

/// The same with the blocks in the order a fresh install shows them, at `now`.
fn order_at<'a>(
    ordering: &mut SessionOrdering,
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    mode: SessionOrder,
    now: Moment,
) -> Vec<i64> {
    order_in_at(ordering, sessions, mode, &SessionBlock::DEFAULT_ORDER, now)
}

// MARK: - Blocks

#[test]
fn each_session_is_in_the_block_its_state_names() {
    let expected = [
        (SessionPhase::Planning, SessionBlock::Active),
        (SessionPhase::Executing, SessionBlock::Active),
        (SessionPhase::WaitingForChildren, SessionBlock::Active),
        (SessionPhase::WaitingForUser, SessionBlock::Active),
        (SessionPhase::Completed, SessionBlock::Active),
        (SessionPhase::Idle, SessionBlock::Active),
        (SessionPhase::Failed, SessionBlock::Broken),
        (SessionPhase::Disconnected, SessionBlock::Inactive),
        (SessionPhase::TerminalClosed, SessionBlock::Broken),
        (SessionPhase::SessionClosed, SessionBlock::Closed),
        (SessionPhase::RateLimited, SessionBlock::Inactive),
    ];
    assert_eq!(
        expected.len(),
        SessionPhase::ALL.len(),
        "a new phase needs a block"
    );
    for (phase, block) in expected {
        let session = worked(claude_session(phase, start()));
        assert_eq!(SessionBlock::of(&session, start()), block, "{phase:?}");
    }
}

/// When a session that has no `×` yet gets one.
fn wakes(session: &SessionSnapshot) -> Moment {
    match presence::dismissal(session, start()) {
        RowDismissal::NotOffered { until } => until,
        other => panic!("no button until a moment: {other:?}"),
    }
}

/// A session opened a moment ago is not forgotten yet: it stays among the active until it has
/// been silent as long as it takes for its `×` to start working.
#[test]
fn a_session_that_never_worked_drops_down_when_its_dismiss_button_wakes_up() {
    let session = claude_session(SessionPhase::Idle, start());
    let wakes = wakes(&session);

    assert_eq!(
        SessionBlock::of(&session, wakes.before(seconds(1))),
        SessionBlock::Active
    );
    assert_eq!(SessionBlock::of(&session, wakes), SessionBlock::Inactive);
    assert_eq!(
        SessionBlock::of(&worked(session), wakes.after(seconds(3_600))),
        SessionBlock::Active,
        "a session that has worked is never counted as one that never started"
    );
}

/// Every block, once each, whatever the file said — a block left out would take its sessions
/// out of the widget with it.
#[test]
fn a_stored_block_order_always_holds_every_block_once() {
    assert_eq!(
        SessionBlock::normalized(&["closed", "sleeping", "closed", "active"]),
        [
            SessionBlock::Closed,
            SessionBlock::Active,
            SessionBlock::Inactive,
            SessionBlock::Broken,
        ]
    );
    assert_eq!(
        SessionBlock::normalized::<&str>(&[]),
        SessionBlock::DEFAULT_ORDER
    );
}

// MARK: - Order

#[test]
fn arrival_keeps_the_order_sessions_came_in_and_sinks_the_closed() {
    let mut ordering = SessionOrdering::new();
    let sessions = [
        session(2, SessionPhase::Executing),
        session(0, SessionPhase::SessionClosed),
        session(1, SessionPhase::Idle),
    ];

    let ordered = ordering.order(
        &sessions,
        SessionOrder::Arrival,
        &SessionBlock::DEFAULT_ORDER,
        start(),
    );

    assert_eq!(arrival_indexes(&ordered), [1, 2, 0]);
}

#[test]
fn recent_activity_puts_whatever_spoke_last_first_and_sinks_the_closed() {
    let mut ordering = SessionOrdering::new();
    let sessions = [
        session_at(0, SessionPhase::Idle, later(1)),
        session_at(1, SessionPhase::Executing, later(3)),
        session_at(2, SessionPhase::SessionClosed, later(9)),
        session_at(3, SessionPhase::Completed, later(2)),
    ];

    let ordered = ordering.order(
        &sessions,
        SessionOrder::RecentActivity,
        &SessionBlock::DEFAULT_ORDER,
        start(),
    );

    assert_eq!(arrival_indexes(&ordered), [1, 3, 0, 2]);
}

/// Groups in the icon's reading order, closed last, and in each group the session that joined
/// it last comes first.
#[test]
fn attention_groups_sessions_and_puts_the_latest_to_join_a_group_first() {
    let mut ordering = SessionOrdering::new();
    let mut sessions = [
        session(0, SessionPhase::Executing),
        session(1, SessionPhase::Executing),
        session(2, SessionPhase::WaitingForUser),
    ];
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [2, 1, 0],
        "the newer arrival is first"
    );

    sessions[0] = session_at(0, SessionPhase::Completed, later(5));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [2, 1, 0]
    );

    sessions[1] = session_at(1, SessionPhase::Completed, later(6));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [2, 1, 0],
        "1 finished after 0"
    );

    sessions[0] = session_at(0, SessionPhase::Executing, later(7));
    sessions[0] = session_at(0, SessionPhase::Completed, later(8));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [2, 1, 0],
        "a group change the list never saw is no change"
    );
}

/// Not a case of `SessionOrderingTests`: no case there orders a closed session by state.
/// Closed is the last group, whenever the session closed.
#[test]
fn attention_puts_the_closed_after_every_other_group() {
    let mut ordering = SessionOrdering::new();
    let sessions = [
        session_at(0, SessionPhase::SessionClosed, later(9)),
        session(1, SessionPhase::Idle),
        session(2, SessionPhase::Completed),
        session(3, SessionPhase::Executing),
        session(4, SessionPhase::WaitingForUser),
    ];

    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [4, 3, 2, 1, 0]
    );
}

/// Not a case of `SessionOrderingTests`: the two grouped orders remember a closed session
/// under one word, so switching the order does not count it as closing anew.
#[test]
fn a_closed_session_keeps_its_place_when_the_order_is_switched() {
    let mut ordering = SessionOrdering::new();
    let mut sessions = [
        worked(session_at(0, SessionPhase::SessionClosed, later(9))),
        worked(session_at(1, SessionPhase::Executing, later(1))),
    ];
    _ = order(&mut ordering, &sessions, SessionOrder::Attention);
    // Heard from earlier than the other, and seen closing after it.
    sessions[1] = worked(session_at(1, SessionPhase::SessionClosed, later(3)));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Attention),
        [1, 0],
        "1 was seen closing last"
    );

    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Blocks),
        [1, 0],
        "and by block it still is the one that closed last"
    );
    assert_eq!(
        order(&mut SessionOrdering::new(), &sessions, SessionOrder::Blocks),
        [0, 1],
        "an order that never saw them close goes by when each was last heard from"
    );
}

#[test]
fn blocks_follow_the_chosen_order_and_put_the_latest_to_join_a_block_first() {
    let mut ordering = SessionOrdering::new();
    let mut sessions = [
        worked(session(0, SessionPhase::Completed)),
        worked(session(1, SessionPhase::Executing)),
        worked(session(2, SessionPhase::SessionClosed)),
        worked(session(3, SessionPhase::Failed)),
    ];
    let chosen = [
        SessionBlock::Broken,
        SessionBlock::Active,
        SessionBlock::Closed,
        SessionBlock::Inactive,
    ];

    assert_eq!(
        order_in(&mut ordering, &sessions, SessionOrder::Blocks, &chosen),
        [3, 1, 0, 2]
    );

    sessions[1] = worked(session_at(1, SessionPhase::Failed, later(5)));
    assert_eq!(
        order_in(&mut ordering, &sessions, SessionOrder::Blocks, &chosen),
        [1, 3, 0, 2],
        "1 joined the broken last"
    );
}

/// Moving a block moves where its sessions are shown, not when each joined it. Remembered by
/// the block's place, every session would count as joining anew, and the order inside would
/// fall back to their last events — here, the other way round.
#[test]
fn rearranging_the_blocks_keeps_the_order_inside_each() {
    let mut ordering = SessionOrdering::new();
    let mut sessions = [
        worked(session_at(0, SessionPhase::Disconnected, start())),
        worked(session_at(1, SessionPhase::Executing, later(1))),
    ];
    _ = order(&mut ordering, &sessions, SessionOrder::Blocks);
    sessions[0] = worked(session_at(0, SessionPhase::Executing, later(5)));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Blocks),
        [0, 1],
        "0 joined the active last"
    );
    sessions[1] = worked(session_at(1, SessionPhase::Completed, later(10)));
    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Blocks),
        [0, 1],
        "a change inside a block moves nothing"
    );

    assert_eq!(
        order_in(
            &mut ordering,
            &sessions,
            SessionOrder::Blocks,
            &[
                SessionBlock::Closed,
                SessionBlock::Active,
                SessionBlock::Broken,
                SessionBlock::Inactive,
            ]
        ),
        [0, 1]
    );
}

/// The one change no event announces. It is noticed by the next ordering after the moment, and
/// the session is placed as if it had joined the block at that moment.
#[test]
fn a_session_drops_into_never_started_by_time_alone() {
    let mut ordering = SessionOrdering::new();
    let quiet = session(0, SessionPhase::Idle);
    let busy = worked(session_at(1, SessionPhase::Completed, later(60)));
    let wakes = wakes(&quiet);

    assert_eq!(
        order_at(
            &mut ordering,
            [&quiet, &busy],
            SessionOrder::Blocks,
            wakes.before(seconds(1))
        ),
        [1, 0]
    );
    assert_eq!(
        arrival_indexes(&ordering.order(
            [&quiet, &busy],
            SessionOrder::Blocks,
            &[
                SessionBlock::Inactive,
                SessionBlock::Active,
                SessionBlock::Broken,
                SessionBlock::Closed,
            ],
            wakes
        )),
        [0, 1]
    );
}

/// Several sessions found in a new block by one ordering are placed by when each got there,
/// not by where they happened to sit in the list handed over.
#[test]
fn sessions_that_joined_a_block_unseen_are_placed_by_when_they_joined() {
    let mut ordering = SessionOrdering::new();
    let sessions = [
        worked(session_at(0, SessionPhase::Failed, later(30))),
        worked(session_at(1, SessionPhase::Failed, later(10))),
        worked(session_at(2, SessionPhase::Failed, later(20))),
    ];

    assert_eq!(
        order(&mut ordering, &sessions, SessionOrder::Blocks),
        [0, 2, 1]
    );
}

/// A lost signal and a closed terminal are the app's findings, not the session's events: the
/// reducer dates a lost signal at the last thing heard, and a closed terminal keeps its
/// silence. Placed by that date, a session that has only just lost its signal sank below one
/// that failed long before — the reverse of "the latest to join comes first". They joined when
/// the list first saw them.
#[test]
fn a_finding_joins_its_block_when_the_list_sees_it_not_when_the_session_last_spoke() {
    let mut ordering = SessionOrdering::new();
    let failed = worked(session_at(0, SessionPhase::Failed, later(20)));
    let hung = worked(session_at(2, SessionPhase::TerminalClosed, later(5)));
    let lost = worked(session_at(1, SessionPhase::Disconnected, later(10)));
    let resting = session_at(3, SessionPhase::Idle, start().before(seconds(3_600)));

    assert_eq!(
        order_at(
            &mut ordering,
            [&failed, &hung, &lost, &resting],
            SessionOrder::Blocks,
            later(40)
        ),
        [1, 3, 2, 0],
        "each finding joined at the moment the list saw it, after what came before it"
    );
}

/// By state, silence moves nobody: a session that never worked is quiet from its start, so it
/// joined the quiet group at its last event even once the half hour has run out. Dated by the
/// silence instead — the blocks' rule — it would count as joining after one that really went
/// quiet later, and come first; here it came out as `[0, 1]`.
#[test]
fn by_state_the_silence_does_not_date_a_join() {
    let mut ordering = SessionOrdering::new();
    let long_quiet = session_at(0, SessionPhase::Idle, start());
    let later_quiet = session_at(1, SessionPhase::Idle, later(1_200));

    assert_eq!(
        order_at(
            &mut ordering,
            [&long_quiet, &later_quiet],
            SessionOrder::Attention,
            later(2_400)
        ),
        [1, 0]
    );
}

/// No signal is the app not hearing, and after a restart every remembered session is in it
/// until it speaks. As broken, a restart filled that block with sessions that had never even
/// started.
#[test]
fn no_signal_is_inactive_not_broken() {
    let never_worked = claude_session(SessionPhase::Disconnected, start());

    assert_eq!(
        SessionBlock::of(&never_worked, start()),
        SessionBlock::Inactive
    );
    assert_eq!(
        SessionBlock::of(&worked(never_worked), start()),
        SessionBlock::Inactive
    );
}

#[test]
fn ordering_the_same_sessions_again_changes_nothing() {
    let mut ordering = SessionOrdering::new();
    let sessions = [
        worked(session(0, SessionPhase::Completed)),
        worked(session(1, SessionPhase::Executing)),
        session(2, SessionPhase::Idle),
    ];
    let first = order(&mut ordering, &sessions, SessionOrder::Blocks);

    assert_eq!(order(&mut ordering, &sessions, SessionOrder::Blocks), first);
    assert_eq!(
        order(&mut ordering, sessions.iter().rev(), SessionOrder::Blocks),
        first,
        "the order handed over does not matter"
    );
}

// MARK: - Rules the Swift cases leave open
//
// Each case below breaks when one rule of the order is taken out, and no case of
// `SessionOrderingTests` does. They belong on the Swift side as well.

/// Two sessions heard from at one moment are listed as they arrived, whatever order they are
/// handed over in.
#[test]
fn sessions_heard_from_at_one_moment_are_listed_as_they_arrived() {
    let mut ordering = SessionOrdering::new();
    let first = session_at(0, SessionPhase::Executing, later(5));
    let second = session_at(1, SessionPhase::Executing, later(5));

    assert_eq!(
        order(
            &mut ordering,
            [&second, &first],
            SessionOrder::RecentActivity
        ),
        [0, 1]
    );
}

/// The stored order of blocks is put right before it gets here, but a list that names fewer
/// blocks must still lose no session: one in a block the list leaves out goes last.
#[test]
fn a_session_in_a_block_the_given_order_leaves_out_goes_last() {
    let mut ordering = SessionOrdering::new();
    let closed = session_at(0, SessionPhase::SessionClosed, later(50));
    let busy = session_at(1, SessionPhase::Executing, later(10));

    assert_eq!(
        order_in(
            &mut ordering,
            [&closed, &busy],
            SessionOrder::Blocks,
            &[SessionBlock::Active]
        ),
        [1, 0]
    );
}

/// A session that left the list is forgotten, so one that comes back joins its group anew: it
/// is the latest there, not where it was.
#[test]
fn a_session_that_left_and_came_back_joins_its_group_anew() {
    let mut ordering = SessionOrdering::new();
    let early = session_at(0, SessionPhase::Executing, later(1));
    let late = session_at(1, SessionPhase::Executing, later(2));

    assert_eq!(
        order(&mut ordering, [&early, &late], SessionOrder::Attention),
        [1, 0]
    );
    assert_eq!(order(&mut ordering, [&late], SessionOrder::Attention), [1]);
    assert_eq!(
        order(&mut ordering, [&early, &late], SessionOrder::Attention),
        [0, 1]
    );
}

/// Two sessions found in a group at once, with one date between them, are numbered as they
/// arrived — so the later arrival is the later to join, and comes first.
#[test]
fn sessions_found_in_a_group_at_one_moment_are_numbered_as_they_arrived() {
    let mut ordering = SessionOrdering::new();
    let first = session_at(0, SessionPhase::Executing, later(5));
    let second = session_at(1, SessionPhase::Executing, later(5));

    assert_eq!(
        order(&mut ordering, [&second, &first], SessionOrder::Attention),
        [1, 0]
    );
}

/// Two ways into the inactive block, and each has its own date. A session that never worked
/// got there when its silence ran out, which is later than the last thing it said. A session
/// stopped by a limit got there at the limit, and its silence has nothing to do with it.
#[test]
fn a_silent_session_joined_the_inactive_when_its_silence_ran_out_and_a_limited_one_at_its_limit() {
    let mut ordering = SessionOrdering::new();
    let silent = session_at(0, SessionPhase::Idle, start());
    let limited = worked(session_at(1, SessionPhase::RateLimited, later(60)));
    let silence_ends = presence::silence_ends(&silent);
    assert!(limited.last_observed_at < silence_ends);
    assert!(presence::silence_ends(&limited) > silence_ends);
    let now = presence::silence_ends(&limited).after(seconds(60));
    assert_eq!(SessionBlock::of(&silent, now), SessionBlock::Inactive);
    assert_eq!(SessionBlock::of(&limited, now), SessionBlock::Inactive);

    assert_eq!(
        order_at(
            &mut ordering,
            [&limited, &silent],
            SessionOrder::Blocks,
            now
        ),
        [0, 1],
        "the silence ran out after the limit was reached"
    );
}

/// A session with no signal joined its attention group when the list found it so, not at the
/// last thing it said.
#[test]
fn a_session_found_without_a_signal_joined_its_attention_group_when_it_was_found() {
    let mut ordering = SessionOrdering::new();
    let lost = session_at(0, SessionPhase::Disconnected, start());
    let resting = session_at(1, SessionPhase::Idle, later(100));

    assert_eq!(
        order_at(
            &mut ordering,
            [&resting, &lost],
            SessionOrder::Attention,
            later(200)
        ),
        [0, 1]
    );
}

// MARK: - Holding places

/// While the pointer is over the widget, rows keep the places they have. A new session goes to
/// the end, where it moves nothing; one that is gone simply leaves.
#[test]
fn holding_places_keeps_the_shown_order_and_adds_newcomers_at_the_end() {
    let sessions = [
        session(3, SessionPhase::Idle),
        session(0, SessionPhase::Idle),
        session(2, SessionPhase::Idle),
    ];
    let ordered: Vec<&SessionSnapshot> = sessions.iter().collect();

    let held = SessionOrdering::holding_places(
        &["claude:session-2", "claude:session-1", "claude:session-0"],
        &ordered,
    );

    assert_eq!(arrival_indexes(&held), [2, 0, 3]);
}

// MARK: - Stored words

/// A setting written by one version is read by the next, so the word an order or a block is
/// stored as never changes, and a word this version does not know names nothing. In the Swift
/// app the word is the case's own name.
#[test]
fn an_order_and_a_block_are_stored_as_these_words() {
    assert_eq!(
        SessionOrder::ALL.map(SessionOrder::name),
        ["arrival", "attention", "recentActivity", "blocks"]
    );
    assert_eq!(
        SessionBlock::DEFAULT_ORDER.map(SessionBlock::name),
        ["active", "inactive", "broken", "closed"]
    );
    for order in SessionOrder::ALL {
        assert_eq!(SessionOrder::named(order.name()), Some(order));
    }
    for block in SessionBlock::DEFAULT_ORDER {
        assert_eq!(SessionBlock::named(block.name()), Some(block));
    }
    assert_eq!(SessionOrder::named("recentactivity"), None);
    assert_eq!(SessionBlock::named("archived"), None);
}
