//! A session whose terminal was closed while its agent stayed behind.
//!
//! Seen with Claude Code 2.1.270 and 2.1.280 in a `JetBrains` terminal tab: the agent does not
//! exit, it hangs on its way out, and nothing can reach it any more. The row has to say so —
//! before this it said `idle`, or `no signal` after a restart, and a click raised the IDE,
//! which had no tab left to show.

mod support;

use agent_watch_core::presence;
use agent_watch_core::{
    AgentSource, DiscoveredAgentProcess, EventEnvelope, EventKind, Moment, RowDismissal,
    SessionAttention, SessionClientKind, SessionPhase, SessionSnapshot, SessionStateEngine,
    Withholding,
};
use support::{claude_event, claude_session, event, ingest, moment, seconds};

fn started() -> Moment {
    moment(1_700_000_000)
}

fn terminal_event(kind: EventKind, observed_at: Moment) -> EventEnvelope {
    let mut event = claude_event("devx", kind, observed_at);
    event.agent_process_id = Some(5_929);
    event.client_kind = Some(SessionClientKind::Cli);
    event
}

#[test]
fn a_terminal_session_whose_terminal_was_closed_waits_for_a_person() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    let waiting = ingest(
        &mut engine,
        &terminal_event(EventKind::UserInputRequired, started().after(seconds(5))),
    );
    assert!(waiting.is_awaiting_answer());

    let row = engine
        .mark_terminal_closed(waiting.id())
        .expect("a terminal row loses its terminal");

    assert_eq!(row.phase, SessionPhase::TerminalClosed);
    assert_eq!(
        row.phase.attention(),
        SessionAttention::NeedsPerson,
        "only a person can end what is left"
    );
    // The dialog was on the screen that went away; nobody can answer it now.
    assert!(!row.is_awaiting_answer());
    // The mark is the app's own finding, not something the session did: the row's age keeps
    // saying how long the session has been silent.
    assert_eq!(row.last_observed_at, started().after(seconds(5)));
    assert_eq!(engine.snapshot(waiting.id()), Some(&row));
}

#[test]
fn marking_a_row_again_changes_nothing() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    assert!(engine.mark_terminal_closed(row.id()).is_some());

    assert_eq!(engine.mark_terminal_closed(row.id()), None);
}

/// A background session runs in the agent's own pty and a desktop one in an application:
/// neither was ever in a terminal a person could close.
#[test]
fn only_a_terminal_session_can_lose_its_terminal() {
    let mut engine = SessionStateEngine::new();
    // Its start takes no row — a background session gets one on its first turn.
    let mut announced = claude_event("background", EventKind::SessionStarted, started());
    announced.agent_process_id = Some(7);
    announced.client_kind = Some(SessionClientKind::Background);
    engine
        .receive(&announced)
        .expect("an event of the current schema version");
    let mut turn = claude_event(
        "background",
        EventKind::TurnStarted,
        started().after(seconds(1)),
    );
    turn.agent_process_id = Some(7);
    turn.client_kind = Some(SessionClientKind::Background);
    let background = ingest(&mut engine, &turn);
    let mut desktop_start = event(
        AgentSource::Codex,
        "desktop",
        EventKind::SessionStarted,
        started(),
    );
    desktop_start.client_kind = Some(SessionClientKind::Desktop);
    let desktop = ingest(&mut engine, &desktop_start);
    // Its client may have quit in the middle of a turn that goes on in the server.
    let mut served_start = event(
        AgentSource::Codex,
        "served",
        EventKind::SessionStarted,
        started(),
    );
    served_start.client_kind = Some(SessionClientKind::Cli);
    served_start.shared_host_process_id = Some(897);
    let served = ingest(&mut engine, &served_start);

    assert_eq!(engine.mark_terminal_closed(served.id()), None);
    assert_eq!(engine.mark_terminal_closed(background.id()), None);
    assert_eq!(engine.mark_terminal_closed(desktop.id()), None);
}

#[test]
fn a_session_that_ended_is_left_alone() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    let closed = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionEnded, started().after(seconds(1))),
    );

    assert_eq!(engine.mark_terminal_closed(closed.id()), None);
    assert_eq!(
        engine.snapshot(closed.id()).map(|row| row.phase),
        Some(SessionPhase::SessionClosed)
    );
}

/// The row built from a process is the case that was reported: the app restarted and found
/// the agent still running, with nothing ever heard from it.
#[test]
fn a_row_built_from_a_process_keeps_the_mark_through_the_next_scan() {
    let mut engine = SessionStateEngine::new();
    let processes = [DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 5_929,
        started_at: started(),
        project_name: Some("devx".to_owned()),
        known_session_label: None,
        client_kind: None,
    }];
    let row = engine
        .reconcile_discovered_processes(&processes)
        .added
        .into_iter()
        .next()
        .expect("a process nobody speaks for becomes a row");
    assert!(engine.mark_terminal_closed(row.id()).is_some());

    assert!(engine.reconcile_discovered_processes(&processes).is_empty());
    assert_eq!(
        engine.snapshot(row.id()).map(|row| row.phase),
        Some(SessionPhase::TerminalClosed)
    );
}

// MARK: - Rows a person took away

/// The case reported on the owner's machine: a row dismissed by hand, and its agent's last
/// hook arriving afterwards. It brings no closed row back, and says why.
#[test]
fn the_end_of_a_dismissed_row_makes_no_row_again() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    engine.dismiss_session(row.id());

    let change = engine
        .receive(&terminal_event(
            EventKind::SessionEnded,
            started().after(seconds(5)),
        ))
        .expect("an event of the current schema version");

    assert_eq!(change.row, None);
    assert_eq!(
        change.withheld,
        Some(Withholding::EndedAfterItsRowWasDismissed)
    );
    assert_eq!(engine.snapshot(row.id()), None);
    assert!(engine.was_dismissed(row.id()));
}

/// The session was copied (`/bg`, `/fork`) and went on in the same row. The copy's end is the
/// row's too.
#[test]
fn the_end_of_a_copy_that_continued_a_dismissed_row_makes_no_row_again() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    let mut copied = claude_event(
        "copy",
        EventKind::SessionStarted,
        started().after(seconds(1)),
    );
    copied.forked_from_session_id = Some("devx".to_owned());
    assert_eq!(ingest(&mut engine, &copied).id(), row.id());
    engine.dismiss_session(row.id());

    let change = engine
        .receive(&claude_event(
            "copy",
            EventKind::SessionEnded,
            started().after(seconds(5)),
        ))
        .expect("an event of the current schema version");

    assert_eq!(change.row, None);
    assert_eq!(
        change.withheld,
        Some(Withholding::EndedAfterItsRowWasDismissed)
    );
    assert!(engine.snapshots().is_empty());
}

/// The row was dismissed, its session was resumed and got a new row, and the copy, still running,
/// joined that row again: its end is news of a row on the widget.
#[test]
fn the_end_of_a_copy_that_joined_a_row_again_closes_it() {
    let mut engine = SessionStateEngine::new();
    let copied = |kind, at| {
        let mut event = claude_event("copy", kind, started().after(seconds(at)));
        event.forked_from_session_id = Some("devx".to_owned());
        event
    };
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    ingest(&mut engine, &copied(EventKind::SessionStarted, 1));
    engine.dismiss_session(row.id());
    ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started().after(seconds(2))),
    );
    let joined = ingest(&mut engine, &copied(EventKind::SessionStarted, 3));
    assert_eq!(joined.id(), row.id());

    let change = engine
        .receive(&copied(EventKind::SessionEnded, 5))
        .expect("an event of the current schema version");

    assert_eq!(change.withheld, None);
    assert_eq!(
        change.row.map(|row| row.id().to_owned()),
        Some(row.id().to_owned())
    );
}

/// The next scan finds the same agent still running.
#[test]
fn a_dismissed_row_built_from_a_process_does_not_come_back_with_the_next_scan() {
    let mut engine = SessionStateEngine::new();
    let processes = [DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 5_929,
        started_at: started(),
        project_name: Some("devx".to_owned()),
        known_session_label: None,
        client_kind: None,
    }];
    let added = engine.reconcile_discovered_processes(&processes).added;
    engine.dismiss_session(added[0].id());

    assert!(engine.reconcile_discovered_processes(&processes).is_empty());
    assert!(engine.snapshots().is_empty());
}

/// Only a person's dismissal counts: a row taken away for any other reason — a process row
/// whose agent ended — does not silence the session's end.
#[test]
fn a_row_removed_for_another_reason_is_not_a_dismissal() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    engine.remove_session(row.id());

    let change = engine
        .receive(&terminal_event(
            EventKind::SessionEnded,
            started().after(seconds(5)),
        ))
        .expect("an event of the current schema version");

    assert_eq!(change.withheld, None);
    assert!(!engine.was_dismissed(row.id()));
}

/// Asked to end its agent, a row goes when its session closes — not at the answer, and not
/// while it is still without its terminal.
#[test]
fn a_row_asked_to_end_goes_when_its_session_closes() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    engine
        .mark_terminal_closed(row.id())
        .expect("a terminal row loses its terminal");
    engine.remove_when_closed(row.id());

    assert_eq!(
        engine.take_rows_ended_as_asked(),
        [],
        "the agent has not ended yet"
    );
    assert!(engine.snapshot(row.id()).is_some());

    ingest(
        &mut engine,
        &terminal_event(EventKind::SessionEnded, started().after(seconds(5))),
    );
    let taken = engine.take_rows_ended_as_asked();

    assert_eq!(
        taken.iter().map(SessionSnapshot::id).collect::<Vec<_>>(),
        [row.id()]
    );
    assert_eq!(engine.snapshot(row.id()), None);
    assert!(
        engine.was_dismissed(row.id()),
        "and its end arriving again makes no row"
    );
    assert_eq!(engine.take_rows_ended_as_asked(), []);
}

/// A row back at work is no longer the one a person asked about: when it closes much later,
/// it closes like any other.
#[test]
fn a_row_back_at_work_is_no_longer_taken_away() {
    let mut engine = SessionStateEngine::new();
    let row = ingest(
        &mut engine,
        &terminal_event(EventKind::SessionStarted, started()),
    );
    engine
        .mark_terminal_closed(row.id())
        .expect("a terminal row loses its terminal");
    engine.remove_when_closed(row.id());

    ingest(
        &mut engine,
        &terminal_event(EventKind::TurnStarted, started().after(seconds(5))),
    );
    assert_eq!(engine.take_rows_ended_as_asked(), []);
    ingest(
        &mut engine,
        &terminal_event(EventKind::SessionEnded, started().after(seconds(60))),
    );

    assert_eq!(engine.take_rows_ended_as_asked(), []);
    assert_eq!(
        engine.snapshot(row.id()).map(|row| row.phase),
        Some(SessionPhase::SessionClosed)
    );
}

/// Nothing is left to wait for: the agent will not speak again, so the `×` is there at once.
#[test]
fn the_row_can_be_dismissed_at_once() {
    let row = claude_session(SessionPhase::TerminalClosed, started());

    assert_eq!(presence::dismissal(&row, started()), RowDismissal::Now);
}
