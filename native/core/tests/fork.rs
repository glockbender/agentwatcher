//! `/bg` and `/fork` continue a conversation in a new process under a new session identifier.
//!
//! Claude Code 2.1.269 starts the copy as `claude --fork-session --resume <the original's
//! transcript>`; the copy sends `SessionStart` under its own identifier, and the original
//! process stays alive but silent. One conversation, and the widget drew two rows for it.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::history;
use agent_watch_core::{
    AgentSource, DepartureReason, DiscoveredAgentProcess, EventEnvelope, EventKind, IngestNote,
    Moment, SessionClientKind, SessionMode, SessionPhase, SessionSnapshot, SessionStateEngine,
};
use support::{ingest, moment, seconds};

const CLI: Option<SessionClientKind> = Some(SessionClientKind::Cli);
const BACKGROUND: Option<SessionClientKind> = Some(SessionClientKind::Background);

/// `offset` seconds after the moment every scenario here starts at.
fn at(offset: u64) -> Moment {
    moment(3_000).after(seconds(offset))
}

/// One event of a Claude session in standard mode, with what the sender puts beside it: the
/// process, the kind of place it runs in and the session it was copied from.
fn event(
    label: &str,
    kind: EventKind,
    observed_at: Moment,
    process_id: Option<i32>,
    client_kind: Option<SessionClientKind>,
    forked_from: Option<&str>,
) -> EventEnvelope {
    let mut event = EventEnvelope::new(AgentSource::Claude, label, kind, observed_at);
    event.mode = Some(SessionMode::Standard);
    event.agent_process_id = process_id;
    event.client_kind = client_kind;
    event.forked_from_session_id = forked_from.map(str::to_owned);
    event
}

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn row_ids(engine: &SessionStateEngine) -> BTreeSet<&str> {
    engine.snapshots().keys().map(String::as_str).collect()
}

fn ids<'a>(rows: &[&'a SessionSnapshot]) -> Vec<&'a str> {
    rows.iter().map(|row| row.id()).collect()
}

/// The fork's first event lands on the original's row, which becomes the fork's: the process
/// number and the kind of place it runs in move over, and no second row appears.
#[test]
fn a_fork_continues_the_row_of_the_session_it_was_copied_from() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );

    let continued = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );

    assert_eq!(continued.id(), "claude:alpha");
    assert_eq!(engine.snapshots().len(), 1, "one conversation, one row");
    assert_eq!(continued.agent_process_id, Some(502));
    assert_eq!(continued.client_kind, BACKGROUND);
}

/// Everything the copy does from then on is the row's: its turns move the row's lamp.
#[test]
fn the_forks_later_events_move_the_originals_row() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            Some("alpha"),
        ),
    );

    let working = ingest(
        &mut engine,
        &event("beta", EventKind::TurnStarted, at(20), None, None, None),
    );

    assert_eq!(working.id(), "claude:alpha");
    assert_eq!(working.phase, SessionPhase::Executing);
    assert_eq!(engine.snapshots().len(), 1);
}

/// A copy of a session this app never saw is a session like any other: there is no row to
/// continue, so it gets one of its own rather than none.
#[test]
fn a_fork_of_an_unknown_session_is_a_row_of_its_own() {
    let mut engine = SessionStateEngine::new();

    let fork = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(0),
            Some(502),
            None,
            Some("nobody"),
        ),
    );

    assert_eq!(fork.id(), "claude:beta");
    assert_eq!(engine.snapshots().len(), 1);
}

/// The alias is written to the file with the row, so a restart does not split the
/// conversation back into two: the copy's next event finds its row through the memory.
#[test]
fn the_continuation_survives_a_restart() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            Some("alpha"),
        ),
    );

    let mut relaunched = SessionStateEngine::new();
    relaunched.restore(&history::records(
        engine.snapshots().values(),
        &BTreeMap::new(),
    ));
    let heard_again = ingest(
        &mut relaunched,
        &event("beta", EventKind::TurnStarted, at(3_600), None, None, None),
    );

    assert_eq!(heard_again.id(), "claude:alpha");
    assert_eq!(relaunched.snapshots().len(), 1);
}

/// A copy that already has a row of its own — the file of a launch before this rule existed
/// holds both — is folded into the original's row: the row a person saw two of becomes one,
/// and the copy's later events keep landing on it.
#[test]
fn a_fork_that_already_has_a_row_is_folded_into_the_original() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            None,
        ),
    );

    let late = event(
        "beta",
        EventKind::TurnStarted,
        at(20),
        Some(502),
        None,
        Some("alpha"),
    );
    let change = engine
        .receive(&late)
        .expect("an event of the current schema version");
    let row = change.row.as_ref().expect("the event took a row");

    assert_eq!(
        ids(&change.rows_that_left_for(DepartureReason::FoldedIntoTheRowItContinues)),
        ["claude:beta"],
        "the copy's own row is the one that goes"
    );
    assert_eq!(row.id(), "claude:alpha");
    assert_eq!(row.phase, SessionPhase::Executing);
    assert_eq!(row.agent_process_id, Some(502));
    assert_eq!(row_ids(&engine), BTreeSet::from(["claude:alpha"]));
    assert_eq!(
        ingest(
            &mut engine,
            &event("beta", EventKind::TurnCompleted, at(30), None, None, None),
        )
        .id(),
        "claude:alpha",
        "and from then on the copy's identifier is the original's"
    );
}

/// Nothing is folded when there is no original to fold into, and nothing when the event names
/// no original at all.
#[test]
fn nothing_is_folded_without_an_original_row() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(0),
            Some(502),
            None,
            None,
        ),
    );

    assert_eq!(
        engine
            .receive(&event(
                "beta",
                EventKind::TurnStarted,
                at(1),
                None,
                None,
                Some("nobody"),
            ))
            .expect("an event of the current schema version")
            .rows_that_left,
        []
    );
    assert_eq!(
        engine
            .receive(&event(
                "beta",
                EventKind::TurnStarted,
                at(1),
                None,
                None,
                None
            ))
            .expect("an event of the current schema version")
            .rows_that_left,
        []
    );
    assert_eq!(row_ids(&engine), BTreeSet::from(["claude:beta"]));
}

/// A closed row is terminal, and only a start reopens it. A copy heard of mid-conversation
/// whose original has since closed must not disappear into that tombstone: it is a row of its
/// own until a start of its own says otherwise.
#[test]
fn a_fork_does_not_continue_a_closed_row_except_by_starting() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionEnded,
            at(5),
            Some(501),
            None,
            None,
        ),
    );

    let midway = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(10),
            Some(502),
            None,
            Some("alpha"),
        ),
    );
    assert_eq!(
        midway.id(),
        "claude:beta",
        "a turn cannot bring a closed row back, so it gets its own"
    );
    assert_eq!(midway.phase, SessionPhase::Executing);

    let mut again = SessionStateEngine::new();
    ingest(
        &mut again,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut again,
        &event(
            "alpha",
            EventKind::SessionEnded,
            at(5),
            Some(501),
            None,
            None,
        ),
    );
    let reopened = ingest(
        &mut again,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            Some("alpha"),
        ),
    );
    assert_eq!(
        reopened.id(),
        "claude:alpha",
        "a start is the one way back into a closed row"
    );
    assert_eq!(reopened.phase, SessionPhase::Idle);
}

/// The two-second session `--resume` leaves behind on the copy's process is retired as it
/// always was, and the original — live, and now the copy's row — is not touched.
#[test]
fn the_stub_a_resume_leaves_on_the_forks_process_is_retired_and_the_original_is_not() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "stub",
            EventKind::SessionStarted,
            at(8),
            Some(502),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "stub",
            EventKind::SessionEnded,
            at(9),
            Some(502),
            None,
            None,
        ),
    );

    let fork_start = event(
        "beta",
        EventKind::SessionStarted,
        at(10),
        Some(502),
        None,
        Some("alpha"),
    );
    let change = engine
        .receive(&fork_start)
        .expect("an event of the current schema version");
    let retired = change.rows_that_left_for(DepartureReason::ItsProcessNowRunsAnother);

    assert_eq!(ids(&retired), ["claude:stub"]);
    assert_eq!(row_ids(&engine), BTreeSet::from(["claude:alpha"]));
}

/// A closed row whose process has moved on is retired when another session starts there — the
/// rule for the stub `--resume` leaves behind. A copy's own late event must not turn that rule
/// against the row it continues: the copy ended the row, and a `Stop` of its own straggling in
/// after the end arrives under the copy's identifier on the same process.
#[test]
fn a_copys_own_late_event_does_not_retire_the_row_it_continues() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            Some("alpha"),
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionEnded,
            at(20),
            Some(502),
            None,
            None,
        ),
    );

    let straggler = event(
        "beta",
        EventKind::TurnCompleted,
        at(21),
        Some(502),
        None,
        None,
    );
    let change = engine
        .receive(&straggler)
        .expect("an event of the current schema version");
    assert_eq!(
        change.rows_that_left_for(DepartureReason::ItsProcessNowRunsAnother),
        Vec::<&SessionSnapshot>::new()
    );
    assert_eq!(
        engine.snapshot("claude:alpha").map(|row| row.phase),
        Some(SessionPhase::SessionClosed),
        "closed it stays; retired it is not"
    );
}

/// After `/bg` the original process lives on, idle, until its terminal is closed — and then it
/// says `SessionEnd`. The conversation did not end; it moved. An end from a process that is
/// not the row's current one closes nothing.
#[test]
fn the_original_process_ending_does_not_close_a_row_the_copy_runs_now() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(20),
            Some(502),
            None,
            None,
        ),
    );

    let row = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionEnded,
            at(30),
            Some(501),
            None,
            None,
        ),
    );

    assert_eq!(
        row.phase,
        SessionPhase::Executing,
        "the copy is still working"
    );
    assert_eq!(
        row.agent_process_id,
        Some(502),
        "and the row stays on the copy's process"
    );
    assert_eq!(row.client_kind, BACKGROUND);

    let ended = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionEnded,
            at(40),
            Some(502),
            None,
            None,
        ),
    );
    assert_eq!(
        ended.phase,
        SessionPhase::SessionClosed,
        "the copy's own end is the conversation's end"
    );
}

/// `/fork` is the other way a copy comes about, and there the original keeps working. Two live
/// sessions are two rows, whatever the copy's arguments say: the moment the original takes a
/// turn or a call of its own after the copy joined, the copy is let go — its next event is a
/// row of its own, and the original's row is the original's again.
#[test]
fn an_original_that_keeps_working_lets_the_copy_go() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(1),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );

    let original = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::ActivityStarted,
            at(12),
            Some(501),
            CLI,
            None,
        ),
    );
    assert_eq!(original.id(), "claude:alpha");
    assert_eq!(original.agent_process_id, Some(501));
    assert_eq!(
        original.continued_by, None,
        "the copy is no longer a name for this row"
    );

    let copy = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(15),
            Some(502),
            None,
            None,
        ),
    );
    assert_eq!(copy.id(), "claude:beta", "a row of its own from here on");
    assert_eq!(
        row_ids(&engine),
        BTreeSet::from(["claude:alpha", "claude:beta"])
    );
}

/// The original's trailing words are not signs of life. After `/bg` the turn the original was
/// in the middle of ends in the copy, and the original may still report its own end of turn;
/// that is not a turn of its own, and it does not let the copy go.
#[test]
fn the_originals_trailing_end_of_turn_does_not_let_the_copy_go() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(1),
            Some(501),
            None,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );

    let row = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnCompleted,
            at(11),
            Some(501),
            None,
            None,
        ),
    );

    assert_eq!(
        row.continued_by,
        Some(labels(&["beta"])),
        "still one conversation"
    );
    assert_eq!(
        ingest(
            &mut engine,
            &event("beta", EventKind::TurnStarted, at(15), None, None, None),
        )
        .id(),
        "claude:alpha"
    );
}

/// And the trailing words change nothing else either. The sender puts the process and the kind
/// of place it runs in on every hook, so the original's trailing end of turn says "process
/// 501, a terminal" — and taking that at its word would move the row's life to a process that
/// is only idling, drop the terminal showing the copy, and end a turn the copy is in the
/// middle of. Until the original takes a turn of its own, the row is the copy's, whatever the
/// original's process says.
#[test]
fn the_originals_trailing_end_of_turn_changes_nothing_on_the_row() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event("alpha", EventKind::TurnStarted, at(1), Some(501), CLI, None),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");
    let working = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(11),
            Some(502),
            BACKGROUND,
            None,
        ),
    );

    let row = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnCompleted,
            at(12),
            Some(501),
            CLI,
            None,
        ),
    );

    assert_eq!(
        row.agent_process_id,
        Some(502),
        "the copy is still what the row lives and dies with"
    );
    assert_eq!(row.client_kind, BACKGROUND);
    assert_eq!(
        row.viewer_process_id,
        Some(501),
        "the terminal still shows it"
    );
    assert_eq!(
        row.phase, working.phase,
        "the copy's turn is not ended by the original's"
    );
    assert_eq!(row.continued_by, Some(labels(&["beta"])));
}

/// Every hook of the copy names the original — the sender reads it from the copy's own
/// arguments — so the name alone cannot be what joins a copy to a row: a copy that was let go
/// would join again on its next hook, and the row would merge and split on every turn. Let go
/// is remembered on the original's row, and the file keeps it with the row, so a restart does
/// not fold the two back into one either.
#[test]
fn a_let_go_copy_stays_a_row_of_its_own_whatever_its_hooks_name() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(12),
            Some(501),
            CLI,
            None,
        ),
    );

    let copy = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(15),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );

    assert_eq!(
        copy.id(),
        "claude:beta",
        "a row of its own, although its hook names the original"
    );
    let original = engine.snapshot("claude:alpha").expect("the original's row");
    assert_eq!(original.continued_by, None);
    assert_eq!(original.agent_process_id, Some(501));

    let mut relaunched = SessionStateEngine::new();
    relaunched.restore(&history::records(
        engine.snapshots().values(),
        &BTreeMap::new(),
    ));
    let later = event(
        "beta",
        EventKind::TurnStarted,
        at(3_600),
        Some(502),
        BACKGROUND,
        Some("alpha"),
    );
    let after = relaunched
        .receive(&later)
        .expect("an event of the current schema version");
    assert_eq!(after.rows_that_left, [], "not folded back after a restart");
    assert_eq!(
        after.row.as_ref().map(SessionSnapshot::id),
        Some("claude:beta")
    );
    assert_eq!(relaunched.snapshots().len(), 2);
}

/// A copy can be copied in turn — `/fork` inside a copy while the original never speaks again
/// — and then three sessions name one row, in the order they joined. The rule for the original
/// holds at every link of that chain: a copy that takes a turn of its own beside copies that
/// joined after it lets those go, and keeps the row for itself and for the copies before it. A
/// let-go copy's hooks name a session still on the row, and that joins it no more than naming
/// the original would.
#[test]
fn a_copy_that_keeps_working_lets_the_copies_after_it_go() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    ingest(
        &mut engine,
        &event(
            "gamma",
            EventKind::SessionStarted,
            at(20),
            Some(503),
            BACKGROUND,
            Some("beta"),
        ),
    );
    assert_eq!(
        engine
            .snapshot("claude:alpha")
            .and_then(|row| row.continued_by.as_deref()),
        Some(labels(&["beta", "gamma"]).as_slice()),
        "one row for the three"
    );

    let spoke = engine
        .receive(&event(
            "beta",
            EventKind::TurnStarted,
            at(30),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ))
        .expect("an event of the current schema version");
    let middle = spoke.row.as_ref().expect("the event took a row");

    assert_eq!(middle.id(), "claude:alpha");
    assert_eq!(
        middle.agent_process_id,
        Some(502),
        "the row is the speaking copy's again"
    );
    assert_eq!(middle.continued_by, Some(labels(&["beta"])));
    assert_eq!(middle.released_copies, Some(labels(&["gamma"])));
    assert_eq!(
        spoke.note,
        Some(IngestNote::Released {
            copies: vec!["gamma".to_owned()],
            row_was_closed: false,
        })
    );
    let latest = ingest(
        &mut engine,
        &event(
            "gamma",
            EventKind::TurnStarted,
            at(40),
            Some(503),
            BACKGROUND,
            Some("beta"),
        ),
    );
    assert_eq!(
        latest.id(),
        "claude:gamma",
        "a row of its own, although its hook names a session on the row"
    );
    assert_eq!(
        row_ids(&engine),
        BTreeSet::from(["claude:alpha", "claude:gamma"])
    );
}

/// The end that closes the row is the newest copy's, whatever process the row was last heard
/// on: a copy folded in from the old file ends before any other event of its own arrives, and
/// the row is still on the original's process then. The conversation ended all the same.
#[test]
fn the_newest_copys_end_closes_the_row_even_before_the_row_heard_its_process() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            None,
            None,
        ),
    );

    let end = event(
        "beta",
        EventKind::SessionEnded,
        at(20),
        Some(502),
        None,
        Some("alpha"),
    );
    let row = ingest(&mut engine, &end);

    assert_eq!(row.id(), "claude:alpha");
    assert_eq!(
        row.phase,
        SessionPhase::SessionClosed,
        "the copy's own end is the conversation's end"
    );
}

/// The newest copy's end closes the row, and the original may well be alive behind it: after
/// `/fork` the copy is often finished first, and the person then keeps typing in the original.
/// Its turn is proof of life, and closed is not where a live session stays: the row reopens
/// for it, the way a start would reopen it.
#[test]
fn the_original_speaking_again_reopens_a_row_the_copys_end_closed() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    let closed = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionEnded,
            at(20),
            Some(502),
            None,
            None,
        ),
    );
    assert_eq!(closed.phase, SessionPhase::SessionClosed);

    let reopened = engine
        .receive(&event(
            "alpha",
            EventKind::TurnStarted,
            at(30),
            Some(501),
            CLI,
            None,
        ))
        .expect("an event of the current schema version");
    let alive = reopened.row.as_ref().expect("the event took a row");

    assert_eq!(alive.id(), "claude:alpha");
    assert_eq!(
        alive.phase,
        SessionPhase::Executing,
        "a live session working, not a tombstone"
    );
    assert_eq!(alive.agent_process_id, Some(501));
    assert_eq!(alive.client_kind, CLI);
    assert_eq!(alive.continued_by, None);
    assert_eq!(alive.released_copies, Some(labels(&["beta"])));
    assert_eq!(
        reopened.note,
        Some(IngestNote::Released {
            copies: vec!["beta".to_owned()],
            row_was_closed: true,
        })
    );
}

/// `claude --resume <the original's id>` in a fresh terminal is the original coming back, and
/// its turn is what says so. Its `SessionStart` is not: a start under the row's own identifier
/// is also what the parked terminal may say when a person walks back into the session from the
/// agent list — not measured — and reading that as a second live session would split one
/// conversation into two rows, the very thing this rule prevents. So the start changes nothing
/// and the first turn lets the copy go, one event later.
#[test]
fn the_originals_own_start_is_not_what_lets_the_copy_go() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );

    let restart = engine
        .receive(&event(
            "alpha",
            EventKind::SessionStarted,
            at(20),
            Some(601),
            CLI,
            None,
        ))
        .expect("an event of the current schema version");
    let started = restart.row.as_ref().expect("the event took a row");

    assert_eq!(
        started.agent_process_id,
        Some(502),
        "the row is still the copy's"
    );
    assert_eq!(started.continued_by, Some(labels(&["beta"])));
    assert_eq!(started.released_copies, None);
    assert_eq!(restart.note, None);

    let spoke = engine
        .receive(&event(
            "alpha",
            EventKind::TurnStarted,
            at(30),
            Some(601),
            CLI,
            None,
        ))
        .expect("an event of the current schema version");
    let turn = spoke.row.as_ref().expect("the event took a row");

    assert_eq!(turn.id(), "claude:alpha");
    assert_eq!(turn.agent_process_id, Some(601));
    assert_eq!(turn.continued_by, None);
    assert_eq!(turn.released_copies, Some(labels(&["beta"])));
    assert_eq!(
        spoke.note,
        Some(IngestNote::Released {
            copies: vec!["beta".to_owned()],
            row_was_closed: false,
        })
    );
}

/// Which session spoke is read from the event's label and the row's chain, not from the
/// process number: an original's word that arrives without one — the sender could not find its
/// process — is still the original's, and still not the row's while a copy holds it. Its end
/// closes nothing; its end of turn ends nothing.
#[test]
fn the_originals_words_without_a_process_number_change_nothing_either() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    let working = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(11),
            Some(502),
            None,
            None,
        ),
    );

    let after_stop = ingest(
        &mut engine,
        &event("alpha", EventKind::TurnCompleted, at(12), None, None, None),
    );
    let after_end = ingest(
        &mut engine,
        &event("alpha", EventKind::SessionEnded, at(13), None, None, None),
    );

    assert_eq!(after_stop.phase, working.phase);
    assert_eq!(after_end.phase, working.phase, "the copy is still working");
    assert_eq!(after_end.continued_by, Some(labels(&["beta"])));
}

// MARK: - The terminal that shows the copy

/// `/bg` leaves the terminal it was typed in showing the session: the interactive process
/// stays alive and attached to the job. The row runs on the copy — that is what closes it and
/// what its hooks name — but a person finds the session in that terminal, so a click and the
/// icon belong to the terminal while it is there.
#[test]
fn a_terminal_showing_the_copy_is_where_the_row_is_reached() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    let unseen = ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    assert_eq!(
        unseen.host_kind(),
        BACKGROUND,
        "with no terminal showing it, the row is a background one"
    );
    assert_eq!(unseen.host_process_id(), Some(502));

    let shown = engine
        .set_viewer(Some(501), "claude:alpha")
        .expect("a live row takes a viewer");

    assert_eq!(shown.viewer_process_id, Some(501));
    assert_eq!(
        shown.client_kind, BACKGROUND,
        "what the process is has not changed"
    );
    assert_eq!(shown.host_kind(), CLI, "where a person finds it has");
    assert_eq!(
        shown.host_process_id(),
        Some(501),
        "the click walks up from the terminal, not from the copy"
    );
    assert_eq!(
        shown.agent_process_id,
        Some(502),
        "the copy is still what the row lives and dies with"
    );
}

/// The terminal closing takes the viewer away, and the row is a background one again: the
/// session runs on, and a click now has to open it.
#[test]
fn the_viewer_leaving_makes_the_row_a_background_one_again() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let alone = engine
        .set_viewer(None, "claude:alpha")
        .expect("a live row gives its viewer up");

    assert_eq!(alone.viewer_process_id, None);
    assert_eq!(alone.host_kind(), BACKGROUND);
    assert_eq!(alone.host_process_id(), Some(502));
}

/// A viewer belongs to a background row only. When the row's session speaks from a terminal of
/// its own again — the original working on beside its `/fork` copy — the terminal *is* the
/// row's process, and a viewer left over from before would point the click at it twice.
#[test]
fn an_event_from_a_terminal_process_drops_the_viewer() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let working = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(20),
            Some(501),
            CLI,
            None,
        ),
    );

    assert_eq!(working.viewer_process_id, None);
    assert_eq!(working.host_kind(), CLI);
    assert_eq!(working.host_process_id(), Some(501));
}

/// The terminal showing the copy is a live `claude` process with no hooks of its own — the
/// original's process, silent since `/bg`. The scan must not build a row for it: it is the
/// window of a row that already exists, not an agent nobody has heard from.
#[test]
fn the_scan_does_not_build_a_row_for_the_terminal_showing_the_copy() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let change = engine.reconcile_discovered_processes(&[DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 501,
        started_at: at(0),
        project_name: Some("agent-watch".to_owned()),
        known_session_label: None,
        client_kind: None,
    }]);

    assert!(
        change.added.is_empty(),
        "{:?}",
        change
            .added
            .iter()
            .map(SessionSnapshot::id)
            .collect::<Vec<_>>()
    );
    assert_eq!(engine.snapshots().len(), 1);
}

/// A viewer shows one job. When a further copy joins the row — `/fork` in the terminal showing
/// the copy — the row is a new job's, and the terminal that parked the old one is not known to
/// show it. The viewer is dropped, so the application asks again.
#[test]
fn a_further_copy_joining_drops_the_viewer_of_the_copy_before() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let further = ingest(
        &mut engine,
        &event(
            "gamma",
            EventKind::SessionStarted,
            at(20),
            Some(503),
            BACKGROUND,
            Some("beta"),
        ),
    );

    assert_eq!(further.id(), "claude:alpha");
    assert_eq!(
        further.viewer_process_id, None,
        "the terminal parked the copy's job, not this one"
    );
    assert_eq!(further.host_kind(), BACKGROUND);
}

/// What the copy's own row knew moves over with it when it folds into the original's: the
/// terminal showing it, and the copies it had let go — which must not join the original's row
/// through the copy's name once the copy's own row is gone.
#[test]
fn a_fold_carries_the_copys_own_viewer_and_let_go_copies_over() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    // A background session earns its row by working — its start alone takes none — so `beta`
    // has to work before there is a row for `gamma` to join and for the fold below to have
    // anything to fold.
    engine
        .receive(&event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            None,
        ))
        .expect("an event of the current schema version");
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(11),
            Some(502),
            BACKGROUND,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "gamma",
            EventKind::SessionStarted,
            at(20),
            Some(503),
            BACKGROUND,
            Some("beta"),
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::TurnStarted,
            at(30),
            Some(502),
            BACKGROUND,
            None,
        ),
    );
    engine.set_viewer(Some(601), "claude:beta");
    assert_eq!(
        engine
            .snapshot("claude:beta")
            .and_then(|row| row.released_copies.as_deref()),
        Some(labels(&["gamma"]).as_slice())
    );

    let late = event(
        "beta",
        EventKind::TurnCompleted,
        at(40),
        Some(502),
        BACKGROUND,
        Some("alpha"),
    );
    let row = ingest(&mut engine, &late);

    assert_eq!(row.id(), "claude:alpha");
    assert_eq!(
        row.viewer_process_id,
        Some(601),
        "the terminal showing the copy shows the row"
    );
    assert_eq!(row.released_copies, Some(labels(&["gamma"])));
    let let_go = ingest(
        &mut engine,
        &event(
            "gamma",
            EventKind::TurnStarted,
            at(50),
            Some(503),
            BACKGROUND,
            Some("beta"),
        ),
    );
    assert_eq!(let_go.id(), "claude:gamma", "let go it stays");
}

/// No Swift case tells this apart from `an_event_from_a_terminal_process_drops_the_viewer`,
/// where the event names a terminal as well: letting a copy go drops the viewer by itself,
/// whatever the event says about where its session runs.
#[test]
fn letting_a_copy_go_drops_the_viewer_when_the_event_names_no_client() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::SessionStarted,
            at(0),
            Some(501),
            CLI,
            None,
        ),
    );
    ingest(
        &mut engine,
        &event(
            "beta",
            EventKind::SessionStarted,
            at(10),
            Some(502),
            BACKGROUND,
            Some("alpha"),
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let working = ingest(
        &mut engine,
        &event("alpha", EventKind::TurnStarted, at(20), None, None, None),
    );

    assert_eq!(working.released_copies, Some(labels(&["beta"])));
    assert_eq!(working.viewer_process_id, None);
}

/// No Swift case reaches this without a copy being let go by the same event: a background
/// session resumed in a terminal has its window in its own process, and one that goes on
/// speaking from the background keeps the terminal that shows it.
#[test]
fn a_viewer_lasts_until_its_session_speaks_from_a_terminal_of_its_own() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(5),
            Some(502),
            BACKGROUND,
            None,
        ),
    );
    engine.set_viewer(Some(501), "claude:alpha");

    let still_shown = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnCompleted,
            at(10),
            Some(502),
            BACKGROUND,
            None,
        ),
    );
    assert_eq!(still_shown.viewer_process_id, Some(501));

    let resumed = ingest(
        &mut engine,
        &event(
            "alpha",
            EventKind::TurnStarted,
            at(20),
            Some(501),
            CLI,
            None,
        ),
    );
    assert_eq!(resumed.viewer_process_id, None);
    assert_eq!(resumed.host_process_id(), Some(501));
}
