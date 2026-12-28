//! When Claude Code's record of a waiting session is read. The cases named after
//! `SessionRecordWatcherTests` are those cases: the record's bytes, written the way Claude Code
//! writes them, are read with `ClaudeSessionStatus`, and what the watcher announced is what
//! `RecordWatch::reading` lets through. The timer itself is the caller's, and so is its case.

use crate::support::{moment, seconds};
use agent_watch_core::record_watch::{
    READ_INTERVAL, RecordWatch, RecordWatchChange, watchable_sessions,
};
use agent_watch_core::{
    AgentSource, ClaudeSessionState, ClaudeSessionStatus, Moment, SessionMode, SessionPhase,
    SessionSnapshot,
};

const AGENT: i32 = 22_983;

fn start() -> Moment {
    moment(1_789_483_499)
}

fn session(phase: SessionPhase) -> SessionSnapshot {
    let mut snapshot = crate::support::claude_session(phase, start());
    snapshot.agent_process_id = Some(AGENT);
    snapshot
}

fn waiting_session() -> SessionSnapshot {
    session(SessionPhase::WaitingForUser)
}

fn working_session() -> SessionSnapshot {
    session(SessionPhase::Executing)
}

/// The record as Claude Code writes it, read the way the app reads it.
fn record(state: &str, waiting_for: Option<&str>, updated_at: Moment) -> ClaudeSessionStatus {
    let reason = waiting_for.map_or(String::new(), |reason| {
        format!("\"waitingFor\":\"{reason}\",")
    });
    let milliseconds = updated_at.unix_nanoseconds() / 1_000_000;
    let bytes = format!(
        "{{\"pid\":{AGENT},\"kind\":\"interactive\",\"status\":\"{state}\",{reason}\"statusUpdatedAt\":{milliseconds}}}"
    );
    ClaudeSessionStatus::from_session_record(bytes.as_bytes()).expect("a record Claude Code writes")
}

/// One read of every watched record, as the timer does it; what was announced comes back.
fn poll(
    watch: &mut RecordWatch,
    status: ClaudeSessionStatus,
) -> Vec<(String, ClaudeSessionStatus)> {
    let ids: Vec<String> = watch
        .watched()
        .into_iter()
        .map(|(id, _)| id.to_owned())
        .collect();
    ids.into_iter()
        .filter(|id| watch.reading(id, status))
        .map(|id| (id, status))
        .collect()
}

#[test]
fn the_record_losing_its_dialog_is_reported() {
    let mut watch = RecordWatch::default();
    assert_eq!(
        watch.update(&[waiting_session()]),
        RecordWatchChange::StartAndReadNow
    );
    poll(
        &mut watch,
        record("waiting", Some("permission prompt"), start()),
    );

    let inbox = poll(&mut watch, record("busy", None, start().after(seconds(5))));

    let (id, status) = inbox.last().expect("the change is announced");
    assert_eq!(id, waiting_session().id());
    assert_eq!(status.state, ClaudeSessionState::Busy);
    assert_eq!(status.updated_at, start().after(seconds(5)));
}

/// The dialog may have been answered before this app was looking, so the first read happens on
/// the way in rather than a tick later.
#[test]
fn the_record_is_read_as_soon_as_a_row_starts_being_watched() {
    let mut watch = RecordWatch::default();

    let change = watch.update(&[waiting_session()]);

    assert_eq!(change, RecordWatchChange::StartAndReadNow);
    let inbox = poll(&mut watch, record("busy", None, start().after(seconds(5))));
    assert_eq!(
        inbox.last().map(|(_, status)| status.state),
        Some(ClaudeSessionState::Busy)
    );
}

#[test]
fn a_record_that_has_not_changed_is_announced_once() {
    let mut watch = RecordWatch::default();
    watch.update(&[waiting_session()]);
    let waiting = record("waiting", Some("permission prompt"), start());

    let mut inbox = poll(&mut watch, waiting);
    inbox.extend(poll(&mut watch, waiting));
    inbox.extend(poll(&mut watch, waiting));

    assert_eq!(inbox.len(), 1);
}

#[test]
fn nothing_is_watched_while_no_session_waits_for_a_person() {
    let mut watch = RecordWatch::default();

    let change = watch.update(&[working_session()]);

    assert_eq!(change, RecordWatchChange::Stop);
    assert!(!watch.is_watching());
    assert!(watch.watched().is_empty());
}

#[test]
fn watching_stops_when_the_row_leaves_its_wait() {
    let mut watch = RecordWatch::default();
    watch.update(&[waiting_session()]);
    assert!(watch.is_watching());

    let change = watch.update(&[working_session()]);

    assert_eq!(change, RecordWatchChange::Stop);
    assert!(!watch.is_watching());
}

/// A row that starts waiting while another is watched joins the running timer and is read at
/// its next tick, not at once.
#[test]
fn a_row_joining_a_running_watch_waits_for_the_tick() {
    let mut watch = RecordWatch::default();
    watch.update(&[waiting_session()]);
    let mut second = crate::support::session_at_index(
        1,
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::WaitingForUser,
        start(),
    );
    second.agent_process_id = Some(AGENT + 1);

    let change = watch.update(&[waiting_session(), second.clone()]);

    assert_eq!(change, RecordWatchChange::Keep);
    assert_eq!(
        watch.watched(),
        [(waiting_session().id(), AGENT), (second.id(), AGENT + 1)]
    );
}

/// The same row on another process is another record: what was announced for the first is
/// forgotten, and the same words from the new one are news.
#[test]
fn a_row_on_another_process_starts_over() {
    let mut watch = RecordWatch::default();
    watch.update(&[waiting_session()]);
    let waiting = record("waiting", Some("permission prompt"), start());
    poll(&mut watch, waiting);

    let mut moved = waiting_session();
    moved.agent_process_id = Some(AGENT + 7);
    assert_eq!(watch.update(&[moved.clone()]), RecordWatchChange::Keep);

    assert_eq!(watch.watched(), [(moved.id(), AGENT + 7)]);
    assert_eq!(poll(&mut watch, waiting).len(), 1);
}

/// Only a waiting Claude row whose process is known has a record worth reading; the first of
/// two rows under one identifier is the one watched.
#[test]
fn only_a_waiting_claude_row_with_its_process_is_watched() {
    let codex = {
        let mut snapshot = crate::support::session(
            AgentSource::Codex,
            SessionMode::Unknown,
            SessionPhase::WaitingForUser,
            start(),
        );
        snapshot.agent_process_id = Some(AGENT);
        snapshot
    };
    let mut no_process = waiting_session();
    no_process.agent_process_id = None;
    let closed = session(SessionPhase::Idle);

    assert!(watchable_sessions(&[codex, no_process, closed]).is_empty());

    let mut watch = RecordWatch::default();
    let mut twin = waiting_session();
    twin.agent_process_id = Some(AGENT + 1);
    watch.update(&[waiting_session(), twin]);
    assert_eq!(watch.watched(), [(waiting_session().id(), AGENT)]);
}

/// A person is on the other side of the record, so it is read twice a second.
#[test]
fn a_watched_record_is_read_twice_a_second() {
    assert_eq!(READ_INTERVAL, std::time::Duration::from_millis(500));
}

/// A reading for a row that is not watched is not news, and a timer stopped from outside starts
/// again, with a read, on the next list.
#[test]
fn a_stopped_watch_starts_again_and_reads() {
    let mut watch = RecordWatch::default();
    assert!(!watch.reading(waiting_session().id(), record("busy", None, start())));

    watch.update(&[waiting_session()]);
    watch.stop();
    assert!(!watch.is_watching());

    assert_eq!(
        watch.update(&[waiting_session()]),
        RecordWatchChange::StartAndReadNow
    );
}
