//! What a live agent process is worth on the widget before anything has been heard from it,
//! and what happens when it finally speaks.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::engine::AgentEnd;
use agent_watch_core::history;
use agent_watch_core::silence;
use agent_watch_core::{
    AgentSource, DepartureReason, DiscoveredAgentProcess, EventEnvelope, EventKind, Moment,
    SessionClientKind, SessionDescription, SessionPhase, SessionSnapshot, SessionStateEngine,
};
use support::{claude_event, ingest, moment, seconds};

fn now() -> Moment {
    moment(1_700_000_000)
}

fn process(id: i32, started_at: Moment) -> DiscoveredAgentProcess {
    DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: id,
        started_at,
        project_name: Some("agent-watch".to_owned()),
        known_session_label: None,
        client_kind: None,
    }
}

/// The start of a Claude session, heard now.
fn event(session_label: &str, agent_process_id: Option<i32>) -> EventEnvelope {
    let mut event = claude_event(session_label, EventKind::SessionStarted, now());
    event.agent_process_id = agent_process_id;
    event
}

fn ids(rows: &[SessionSnapshot]) -> Vec<&str> {
    rows.iter().map(SessionSnapshot::id).collect()
}

/// A copy sent to the background with `/bg` can be running before this app hears a hook from
/// it, and the scanner then builds its row. That row has to say the same thing the sender
/// would — background, no window, a click attaches — or the click on it looks for a window
/// that does not exist while `claude attach` would have worked.
#[test]
fn a_row_built_from_a_process_carries_the_kind_of_place_the_scanner_saw() {
    let in_the_agents_pty = DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 502,
        started_at: moment(100),
        project_name: Some("x".to_owned()),
        known_session_label: None,
        client_kind: Some(SessionClientKind::Background),
    };
    assert_eq!(
        in_the_agents_pty.row(0).client_kind,
        Some(SessionClientKind::Background)
    );

    let in_a_terminal = DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 501,
        started_at: moment(100),
        project_name: Some("x".to_owned()),
        known_session_label: None,
        client_kind: None,
    };
    assert_eq!(
        in_a_terminal.row(0).client_kind,
        Some(SessionClientKind::Cli),
        "the ordinary answer stands by default"
    );
}

/// The case the whole feature exists for: the app was not running when the agent started, so
/// no hook is coming until the session takes another turn — and a session waiting for a
/// person may never take one.
#[test]
fn a_live_agent_with_no_hooks_becomes_a_row() {
    let mut engine = SessionStateEngine::new();

    let change = engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);

    assert_eq!(ids(&change.added), ["claude:process-501-1699999100"]);
    let row = engine
        .snapshot("claude:process-501-1699999100")
        .expect("the row built from the process");
    assert_eq!(
        row.phase,
        SessionPhase::Disconnected,
        "nothing has been heard, and the row must not claim otherwise"
    );
    assert_eq!(row.project_name.as_deref(), Some("agent-watch"));
    assert_eq!(
        row.last_observed_at,
        now().before(seconds(900)),
        "the age a process can prove is its own"
    );
    assert_eq!(row.agent_process_id, Some(501));
    assert_eq!(
        row.title, None,
        "a name is something only the agent can give"
    );
}

/// A row that claimed work would be reported as an unexplained silence within two minutes — a
/// warning triangle on every discovered row, always wrong.
#[test]
fn a_discovered_row_raises_no_alarm_and_is_never_read_for() {
    let mut engine = SessionStateEngine::new();
    engine.reconcile_discovered_processes(&[process(501, now().before(seconds(86_400)))]);
    let row = engine
        .snapshots()
        .values()
        .next()
        .expect("the row built from the process");

    assert!(!silence::is_unexplained(
        row,
        now(),
        silence::DEFAULT_UNEXPLAINED_AFTER
    ));
    assert!(
        silence::is_expected(row),
        "an expected silence is what keeps the transcript reader away from a synthetic label"
    );
}

/// Running the scan again must not pile up rows, and an agent that quit must not leave one
/// behind — the exit watch is the first line, this is the backstop for a machine that slept
/// through it.
#[test]
fn the_second_scan_adds_nothing_and_a_vanished_process_leaves() {
    let mut engine = SessionStateEngine::new();
    let running = [
        process(501, now().before(seconds(900))),
        process(502, now().before(seconds(60))),
    ];

    assert_eq!(
        engine.reconcile_discovered_processes(&running).added.len(),
        2
    );
    assert!(engine.reconcile_discovered_processes(&running).is_empty());

    let change = engine.reconcile_discovered_processes(&running[..1]);
    assert_eq!(change.removed_ids, ["claude:process-502-1699999940"]);
    assert_eq!(engine.snapshots().len(), 1);
}

/// A system hands process numbers out again. Keyed on the number alone a row would survive
/// its own process, wearing a stranger's age.
#[test]
fn the_same_number_with_a_new_start_time_is_a_new_row() {
    let mut engine = SessionStateEngine::new();
    engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);

    let change = engine.reconcile_discovered_processes(&[process(501, now().before(seconds(5)))]);

    assert_eq!(change.removed_ids, ["claude:process-501-1699999100"]);
    assert_eq!(ids(&change.added), ["claude:process-501-1699999995"]);
    assert_eq!(
        engine.snapshots().len(),
        1,
        "one process is one row, whatever its number has been before"
    );
}

/// The join the plan asks for. Two rows for one agent is the failure this prevents, and the
/// place in the list is kept so the row does not vanish from under the pointer and reappear
/// at the bottom.
#[test]
fn the_first_hook_takes_over_the_row_built_from_its_process() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &event("earlier", None));
    engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);
    let discovered_index = engine
        .snapshot("claude:process-501-1699999100")
        .map(|row| row.arrival_index)
        .expect("the row built from the process");

    let arriving = event("abc", Some(501));
    let change = engine
        .receive(&arriving)
        .expect("an event of the current schema version");
    let session = change.row.as_ref().expect("the event took a row");

    assert_eq!(
        change
            .rows_that_left_for(DepartureReason::ClaimedByItsOwnSession)
            .iter()
            .map(|row| row.id())
            .collect::<Vec<_>>(),
        ["claude:process-501-1699999100"]
    );
    assert_eq!(engine.snapshot("claude:process-501-1699999100"), None);
    assert_eq!(
        session.arrival_index, discovered_index,
        "the session takes the place its process held"
    );
    assert_eq!(engine.snapshots().len(), 2);
}

#[test]
fn an_unsupported_event_leaves_the_discovered_row_intact() {
    let mut engine = SessionStateEngine::new();
    engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);
    let before = engine.snapshots().clone();
    let mut unsupported =
        EventEnvelope::new(AgentSource::Claude, "abc", EventKind::SessionStarted, now());
    unsupported.schema_version = EventEnvelope::CURRENT_SCHEMA_VERSION + 1;
    unsupported.agent_process_id = Some(501);

    assert!(engine.receive(&unsupported).is_err());
    assert_eq!(engine.snapshots(), &before);
}

/// A process a hook once named is not an anonymous process any more. The row it makes is the
/// session itself — which is what lets the row be asked the questions a session can answer,
/// starting with which file it writes and therefore what it is called.
#[test]
fn a_process_known_to_be_a_session_makes_that_sessions_row() {
    let mut engine = SessionStateEngine::new();

    let change = engine
        .reconcile_discovered_processes(&[process(501, now().before(seconds(900))).knowing("abc")]);

    assert_eq!(ids(&change.added), ["claude:abc"]);
    let row = engine
        .snapshot("claude:abc")
        .expect("the row of the session the process runs");
    assert_eq!(
        row.phase,
        SessionPhase::Disconnected,
        "recognising a session is not hearing from it"
    );
    assert_eq!(row.agent_process_id, Some(501));
}

/// The hook such a row has been waiting for. There is nothing to hand over — the row already
/// is this session — and everything the row had collected in the meantime stays, starting
/// with the name its own transcript gave it.
#[test]
fn a_hook_for_a_row_that_is_already_its_session_keeps_what_the_row_has() {
    let mut engine = SessionStateEngine::new();
    engine
        .reconcile_discovered_processes(&[process(501, now().before(seconds(900))).knowing("abc")]);
    engine.apply_description(
        &SessionDescription {
            title: Some("read from its own transcript".to_owned()),
            ..SessionDescription::default()
        },
        "claude:abc",
    );
    let arriving = event("abc", Some(501));

    let change = engine
        .receive(&arriving)
        .expect("an event of the current schema version");
    assert_eq!(
        change.rows_that_left_for(DepartureReason::ClaimedByItsOwnSession),
        Vec::<&SessionSnapshot>::new(),
        "there is no other row to take the place of"
    );
    let session = change.row.as_ref().expect("the event took a row");

    assert_eq!(
        session.title.as_deref(),
        Some("read from its own transcript")
    );
    assert_eq!(
        session.discovered_process, None,
        "a session that has spoken for itself is no longer a row built from a process — and the file keeps it"
    );
    assert_eq!(engine.snapshots().len(), 1);
}

/// A resumed session is the one case where a claimed row's place is reserved and never
/// spent: `claude --resume` keeps the session's identifier and gives it a new process, so the
/// session already exists when the row built from that new process is handed over. The
/// reservation then outlived the process it was filed under — and a system hands those
/// numbers out again, so the next session to land on that number stepped into the place of a
/// row that had been gone for hours, appearing in the middle of the list instead of at its
/// end.
#[test]
fn a_resumed_session_leaves_no_place_behind_for_the_next_agent() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &event("abc", Some(501)));
    // Resumed: the same session, a new process, which had a row of its own by then.
    engine.reconcile_discovered_processes(&[process(777, now().before(seconds(60)))]);
    let resumed = event("abc", Some(777));
    ingest(&mut engine, &resumed);
    let later_session = ingest(&mut engine, &event("later", Some(502)));

    // Long after, that process number belongs to somebody else entirely.
    let newcomer = ingest(&mut engine, &event("zzz", Some(777)));

    assert!(
        newcomer.arrival_index > later_session.arrival_index,
        "a session nobody has seen before joins at the end of the list, not in the middle"
    );
}

/// Once a session knows its own process number, a scan that finds that process again is
/// looking at the same session from outside. A second row would be the same agent twice.
#[test]
fn a_process_a_session_already_claims_gets_no_row_of_its_own() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &event("abc", Some(501)));

    let change = engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);

    assert!(change.is_empty());
    assert_eq!(engine.snapshots().len(), 1);
}

/// A closed session under "remove closed sessions by hand" never retires, so it would hold
/// its process number for good — and a system hands those out again. Counting it as a claim
/// would leave the next agent to land on that number with no row at all, and nothing to
/// clear it.
#[test]
fn a_tombstone_does_not_hold_onto_a_process_number_forever() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &event("abc", Some(501)));
    engine.mark_session_closed("claude:abc", now());

    let change = engine.reconcile_discovered_processes(&[process(501, now())]);

    assert_eq!(ids(&change.added), ["claude:process-501-1700000000"]);
}

/// The next launch looks for the process itself. Remembered, the row could only come back
/// for an agent that has since exited.
#[test]
fn a_discovered_row_is_never_remembered() {
    let mut engine = SessionStateEngine::new();
    engine.reconcile_discovered_processes(&[process(501, now().before(seconds(900)))]);

    assert_eq!(
        history::records(engine.snapshots().values(), &BTreeMap::new()),
        []
    );
}

/// `testAnAgentThatQuitsTakesItsRowAwayRatherThanClosingIt`, as the engine answers it: a row that
/// was never more than its process leaves no tombstone, and a session heard from is closed.
#[test]
fn an_agent_that_quits_takes_its_row_away_rather_than_closing_it() {
    let mut engine = SessionStateEngine::default();
    let found = process(501, now().before(seconds(900)));
    engine.reconcile_discovered_processes(std::slice::from_ref(&found));
    let row = found.snapshot_id();

    let end = engine.agent_process_ended(&row, now());
    assert!(matches!(end, Some(AgentEnd::Withdrawn(gone)) if gone.id() == row));
    assert!(engine.snapshots().is_empty());
    assert_eq!(engine.agent_process_ended(&row, now()), None);

    ingest(&mut engine, &event("abc", Some(501)));
    let end = engine.agent_process_ended("claude:abc", now());
    assert!(
        matches!(end, Some(AgentEnd::Closed(closed)) if closed.phase == SessionPhase::SessionClosed)
    );
}
