//! When the session memory is written again. The cases named after `SessionHistoryStoreTests`
//! are those cases: `Store` writes the bytes `memory_files` makes whenever `HistoryWrites` says
//! so, and the next launch is what `read_session_memory` makes of the last bytes written.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::support::{moment, seconds, shell};
use agent_watch_core::history::RememberedWait;
use agent_watch_core::history_store::{HistoryWrites, WRITE_RESOLUTION};
use agent_watch_core::memory_files::{read_session_memory, session_memory_file};
use agent_watch_core::session::AwaitedDialog;
use agent_watch_core::{
    AgentSource, Moment, RememberedAgentProcess, SessionMode, SessionPhase, SessionSnapshot,
    UserInputRequestKind,
};

fn start() -> Moment {
    moment(1_700_000_000)
}

fn later(count: u64) -> Moment {
    start().after(seconds(count))
}

/// The app's store: what it decided, and the file it would leave behind.
#[derive(Default)]
struct Store {
    writes: HistoryWrites,
    file: Option<Vec<u8>>,
    written: usize,
}

impl Store {
    fn update(&mut self, sessions: &[SessionSnapshot], at: Moment) {
        self.update_with(sessions, &[], at);
    }

    fn update_with(
        &mut self,
        sessions: &[SessionSnapshot],
        agent_processes: &[RememberedAgentProcess],
        at: Moment,
    ) {
        let awaiting: BTreeMap<String, RememberedWait> = BTreeMap::new();
        if self
            .writes
            .should_write(sessions, &awaiting, agent_processes, at)
        {
            self.file = session_memory_file(sessions, &awaiting, agent_processes);
            self.written += 1;
        }
    }

    /// What the next launch remembers.
    fn remembered(&self) -> Vec<SessionSnapshot> {
        self.file
            .as_deref()
            .map(read_session_memory)
            .unwrap_or_default()
            .sessions
    }
}

fn row(index: i64, phase: SessionPhase) -> SessionSnapshot {
    crate::support::session_at_index(
        index,
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        start(),
    )
}

fn approval(activity_id: Option<&str>, agent_id: Option<&str>) -> AwaitedDialog {
    AwaitedDialog {
        agent_id: agent_id.map(str::to_owned),
        activity_id: activity_id.map(str::to_owned),
        kind: Some(UserInputRequestKind::Approval),
    }
}

/// Everything describing the session survives; everything describing what it was doing does
/// not.
#[test]
fn the_sessions_of_one_launch_are_remembered_by_the_next() {
    let mut working = row(0, SessionPhase::Executing);
    working.activities = vec![shell("call-1", start())];
    working.project_name = Some("agent-watch".to_owned());
    working.model_name = Some("claude-opus-5".to_owned());
    let mut store = Store::default();

    store.update(std::slice::from_ref(&working), start());

    let remembered = store.remembered();
    assert_eq!(
        remembered
            .iter()
            .map(SessionSnapshot::id)
            .collect::<Vec<_>>(),
        [working.id()]
    );
    let first = &remembered[0];
    assert_eq!(first.project_name.as_deref(), Some("agent-watch"));
    assert_eq!(first.model_name.as_deref(), Some("claude-opus-5"));
    assert_eq!(first.last_observed_at, start());
    assert_eq!(first.phase, SessionPhase::Disconnected);
    assert!(first.activities.is_empty());
}

#[test]
fn a_closed_session_is_not_remembered() {
    let working = row(0, SessionPhase::Executing);
    let closed = row(1, SessionPhase::SessionClosed);
    let mut store = Store::default();

    store.update(&[working.clone(), closed], start());

    let ids: Vec<String> = store
        .remembered()
        .iter()
        .map(|session| session.id().to_owned())
        .collect();
    assert_eq!(ids, [working.id()]);
}

/// A wait is the one part of a phase the file keeps, and it is worth nothing if it waits out the
/// write window.
#[test]
fn a_session_that_starts_waiting_is_written_at_once() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::Executing);
    store.update(std::slice::from_ref(&session), start());

    session.phase = SessionPhase::WaitingForUser;
    session.set_awaited_dialogs(vec![approval(Some("call-1"), None)]);
    store.update(std::slice::from_ref(&session), later(1));

    let remembered = store.remembered();
    let first = &remembered[0];
    assert_eq!(first.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        first.unanswered_dialogs()[0].activity_id.as_deref(),
        Some("call-1")
    );
    assert_eq!(
        first.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );
}

/// Two subagents can be asked at the same moment, and neither question need name a call this
/// app ever heard of.
#[test]
fn a_second_dialog_opening_is_written_at_once() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::WaitingForUser);
    let first = approval(None, Some("reviewer-a"));
    session.set_awaited_dialogs(vec![first.clone()]);
    store.update(std::slice::from_ref(&session), start());

    session.set_awaited_dialogs(vec![first, approval(None, Some("reviewer-b"))]);
    store.update(std::slice::from_ref(&session), later(1));

    let remembered = store.remembered();
    let agents: Vec<Option<&str>> = remembered[0]
        .unanswered_dialogs()
        .iter()
        .map(|dialog| dialog.agent_id.as_deref())
        .collect();
    assert_eq!(agents, [Some("reviewer-a"), Some("reviewer-b")]);
}

#[test]
fn a_session_that_stops_waiting_is_written_at_once() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::WaitingForUser);
    session.set_awaited_dialogs(vec![approval(Some("call-1"), None)]);
    store.update(std::slice::from_ref(&session), start());

    session.phase = SessionPhase::Executing;
    session.clear_awaited();
    store.update(std::slice::from_ref(&session), later(1));

    assert_eq!(store.remembered()[0].phase, SessionPhase::Disconnected);
}

#[test]
fn an_async_question_and_its_reset_are_written_without_waiting_for_the_window() {
    let mut store = Store::default();
    let mut session = crate::support::session(
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Executing,
        start(),
    );
    store.update(std::slice::from_ref(&session), start());

    session.set_pending_codex_questions(Some(BTreeMap::from([("q1".to_owned(), later(1))])));
    store.update(std::slice::from_ref(&session), later(1));
    assert_eq!(
        store.remembered()[0].pending_codex_questions(),
        Some(&BTreeMap::from([("q1".to_owned(), later(1))]))
    );

    store.update(std::slice::from_ref(&session), later(90));
    session.set_pending_codex_questions(None);
    store.update(std::slice::from_ref(&session), later(91));
    assert_eq!(store.remembered()[0].pending_codex_questions(), None);
}

/// The age moves on nearly every event, and being a minute behind on it costs a restored row a
/// minute of apparent silence.
#[test]
fn an_age_that_moved_inside_the_window_leaves_the_file_alone() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::Executing);

    store.update(std::slice::from_ref(&session), start());
    assert_eq!(store.remembered()[0].last_observed_at, start());

    session.last_observed_at = later(5);
    store.update(std::slice::from_ref(&session), later(5));
    assert_eq!(
        store.remembered()[0].last_observed_at,
        start(),
        "still the first write"
    );

    session.last_observed_at = later(90);
    store.update(std::slice::from_ref(&session), later(90));
    assert_eq!(
        store.remembered()[0].last_observed_at,
        later(90),
        "and past the window it is written"
    );
}

#[test]
fn a_session_leaving_is_written_without_waiting_for_the_window() {
    let first = row(0, SessionPhase::Executing);
    let second = row(1, SessionPhase::Executing);
    let mut store = Store::default();

    store.update(&[first, second.clone()], start());
    store.update(std::slice::from_ref(&second), later(1));

    let ids: Vec<String> = store
        .remembered()
        .iter()
        .map(|session| session.id().to_owned())
        .collect();
    assert_eq!(ids, [second.id()]);
}

/// The window is a minute to the nanosecond, counted from the last write: one short of it waits,
/// the minute itself writes, and a write inside it does not move its start.
#[test]
fn the_window_ends_at_the_minute_after_the_last_write() {
    let session = row(0, SessionPhase::Executing);
    let mut store = Store::default();

    assert_eq!(WRITE_RESOLUTION, seconds(60));
    store.update(std::slice::from_ref(&session), start());
    store.update(std::slice::from_ref(&session), later(30));
    store.update(
        std::slice::from_ref(&session),
        later(60).before(Duration::from_nanos(1)),
    );
    assert_eq!(store.written, 1);

    store.update(std::slice::from_ref(&session), later(60));
    assert_eq!(store.written, 2);
}

/// The first list of a launch is written even when it holds nothing, so the sessions of the
/// last launch are not kept past it.
#[test]
fn the_first_list_of_a_launch_is_written_even_when_empty() {
    let mut store = Store::default();

    store.update(&[], start());

    assert_eq!(store.written, 1);
    assert!(store.remembered().is_empty());
}

/// A wait the session entered with no dialog named is still kept by the file, so it is written
/// at once like any other.
#[test]
fn a_wait_without_a_named_dialog_is_written_at_once() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::Executing);
    store.update(std::slice::from_ref(&session), start());

    session.phase = SessionPhase::WaitingForUser;
    store.update(std::slice::from_ref(&session), later(1));

    assert_eq!(store.remembered()[0].phase, SessionPhase::WaitingForUser);
}

/// A clock set back is not inside the window: the list is written, and the window starts again
/// from there.
#[test]
fn a_clock_set_back_writes_at_once() {
    let session = row(0, SessionPhase::Executing);
    let mut store = Store::default();

    store.update(std::slice::from_ref(&session), later(100));
    store.update(std::slice::from_ref(&session), later(50));
    assert_eq!(store.written, 2);

    store.update(std::slice::from_ref(&session), later(51));
    assert_eq!(store.written, 2);
}

/// A pairing of a process with its session is about a process running right now: it is written
/// at once when it appears and when it is forgotten.
#[test]
fn a_process_pairing_appearing_or_going_is_written_at_once() {
    let session = row(0, SessionPhase::Executing);
    let pairing = RememberedAgentProcess {
        source: AgentSource::Claude,
        process_id: 4242,
        started_at: start(),
        session_label: "session-0".to_owned(),
    };
    let mut store = Store::default();

    store.update(std::slice::from_ref(&session), start());
    store.update_with(
        std::slice::from_ref(&session),
        std::slice::from_ref(&pairing),
        later(1),
    );
    assert_eq!(store.written, 2);

    let restarted = RememberedAgentProcess {
        started_at: later(2),
        ..pairing.clone()
    };
    store.update_with(
        std::slice::from_ref(&session),
        std::slice::from_ref(&restarted),
        later(3),
    );
    assert_eq!(store.written, 3, "the same number, another run");

    store.update(std::slice::from_ref(&session), later(4));
    assert_eq!(store.written, 4);
}

/// A dialog told apart by its call as well as by its owner, and a Codex question by its own
/// identity: a change to either is written at once.
#[test]
fn a_dialog_or_question_that_changes_its_name_is_written_at_once() {
    let mut store = Store::default();
    let mut session = row(0, SessionPhase::WaitingForUser);
    session.set_awaited_dialogs(vec![approval(Some("call-1"), None)]);
    store.update(std::slice::from_ref(&session), start());

    session.set_awaited_dialogs(vec![approval(Some("call-2"), None)]);
    store.update(std::slice::from_ref(&session), later(1));
    assert_eq!(store.written, 2);

    session.set_awaited_dialogs(vec![approval(Some("call-2"), Some("reviewer-a"))]);
    store.update(std::slice::from_ref(&session), later(1));
    assert_eq!(store.written, 3, "the same call, now a subagent's");
    session.set_awaited_dialogs(vec![approval(Some("call-2"), None)]);
    store.update(std::slice::from_ref(&session), later(1));
    assert_eq!(store.written, 4);

    let mut codex = crate::support::session(
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Executing,
        start(),
    );
    codex.set_pending_codex_questions(Some(BTreeMap::from([("q1".to_owned(), later(1))])));
    store.update(&[session.clone(), codex.clone()], later(2));
    codex.set_pending_codex_questions(Some(BTreeMap::from([("q2".to_owned(), later(1))])));
    store.update(&[session, codex], later(3));
    assert_eq!(store.written, 6);
}

/// What a launch reads back from a file written in another shape, the way `memory_files`
/// reads it; a store starts from the file it found.
fn found(bytes: &[u8]) -> Store {
    Store {
        file: Some(bytes.to_vec()),
        ..Store::default()
    }
}

fn written_object(sessions: &[SessionSnapshot]) -> serde_json::Value {
    let bytes = session_memory_file(sessions, &BTreeMap::new(), &[]).expect("a file");
    serde_json::from_slice(&bytes).expect("JSON")
}

/// Fail open: a file somebody edited or a full disk truncated costs an empty widget for one
/// restart, and the first write replaces it with a usable one.
#[test]
fn a_file_that_cannot_be_understood_remembers_nothing() {
    let mut store = found(b"not json");

    assert!(store.remembered().is_empty());

    let session = row(0, SessionPhase::Executing);
    store.update(std::slice::from_ref(&session), start());
    let ids: Vec<String> = store
        .remembered()
        .iter()
        .map(|session| session.id().to_owned())
        .collect();
    assert_eq!(
        ids,
        [session.id()],
        "and the ruined file is replaced by a usable one"
    );
}

/// A file written before the pairings existed still gives back its sessions.
#[test]
fn a_file_written_before_the_new_list_still_gives_back_its_sessions() {
    let session = row(0, SessionPhase::Executing);
    let mut older = written_object(std::slice::from_ref(&session));
    older
        .as_object_mut()
        .expect("an object")
        .remove("agentProcesses")
        .expect("the key has to be there to be taken away");

    let memory = read_session_memory(&serde_json::to_vec(&older).expect("bytes"));

    let ids: Vec<&str> = memory.sessions.iter().map(SessionSnapshot::id).collect();
    assert_eq!(ids, [session.id()]);
    assert!(
        memory.agent_processes.is_empty(),
        "nothing was written, so nothing is known"
    );
}

/// A file written before a wait could name more than one dialog gives back its sessions too —
/// with no wait rather than a guessed one.
#[test]
fn a_file_written_before_dialogs_were_a_list_still_gives_back_its_sessions() {
    let mut session = row(0, SessionPhase::WaitingForUser);
    session.set_awaited_dialogs(vec![approval(Some("call-1"), None)]);
    let mut file = written_object(std::slice::from_ref(&session));
    let older = file["sessions"][0].as_object_mut().expect("a session");
    assert!(
        older.remove("awaitedDialogs").is_some(),
        "the key has to be there to be taken away, or this test proves nothing"
    );
    older.insert("awaitedActivityID".to_owned(), "call-1".into());
    file.as_object_mut()
        .expect("an object")
        .remove("agentProcesses");

    let memory = read_session_memory(&serde_json::to_vec(&file).expect("bytes"));

    let ids: Vec<&str> = memory.sessions.iter().map(SessionSnapshot::id).collect();
    assert_eq!(ids, [session.id()]);
    assert_eq!(
        memory.sessions[0].phase,
        SessionPhase::WaitingForUser,
        "the file's own claim survives"
    );
    assert!(
        memory.sessions[0].unanswered_dialogs().is_empty(),
        "and names nobody it cannot name"
    );
}
