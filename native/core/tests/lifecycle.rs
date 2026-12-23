//! The engine operations that end or retire a session, plus the arrival index that fixes where
//! each session sits in the list.
//!
//! The cases of `SessionLifecycleTests` on the Swift side, under the same names. The six of
//! them that are about the text beside an event are in `event.rs`.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use agent_watch_core::{
    AgentSource, DepartureReason, EventEnvelope, EventKind, JsonValue, Moment, RequestFacts,
    RowChange, SessionClientKind, SessionDescription, SessionMode, SessionPhase, SessionSnapshot,
    SessionStateEngine, normalize,
};
use support::{event, ingest, moment, seconds};

fn start() -> Moment {
    moment(2_000)
}

/// One event of a session in the ordinary mode.
fn envelope(id: &str, source: AgentSource, kind: EventKind, at: Moment) -> EventEnvelope {
    let mut envelope = event(source, id, kind, at);
    envelope.mode = Some(SessionMode::Standard);
    envelope
}

fn claude(id: &str, kind: EventKind, at: Moment) -> EventEnvelope {
    envelope(id, AgentSource::Claude, kind, at)
}

fn session_start(id: &str, source: AgentSource) -> EventEnvelope {
    envelope(id, source, EventKind::SessionStarted, start())
}

/// A session in the middle of a turn.
fn working(id: &str, source: AgentSource) -> EventEnvelope {
    envelope(id, source, EventKind::TurnStarted, start())
}

fn from_client(mut envelope: EventEnvelope, client_kind: SessionClientKind) -> EventEnvelope {
    envelope.client_kind = Some(client_kind);
    envelope
}

fn on_process(mut envelope: EventEnvelope, agent_process_id: i32) -> EventEnvelope {
    envelope.agent_process_id = Some(agent_process_id);
    envelope
}

fn titled(mut envelope: EventEnvelope, title: &str) -> EventEnvelope {
    envelope.description = Some(SessionDescription {
        title: Some(title.to_owned()),
        ..SessionDescription::default()
    });
    envelope
}

/// The event a Codex hook reports, read without the request around it.
fn codex_hook(declared_event: &str, payload: &JsonValue, at: Moment) -> EventEnvelope {
    normalize(
        AgentSource::Codex,
        declared_event,
        payload,
        at,
        RequestFacts::default(),
    )
    .unwrap()
}

fn ids(rows: &[SessionSnapshot]) -> Vec<&str> {
    rows.iter().map(SessionSnapshot::id).collect()
}

fn phase_of(engine: &SessionStateEngine, id: &str) -> Option<SessionPhase> {
    engine.snapshot(id).map(|row| row.phase)
}

/// The closed rows an event took away because their process now runs its session.
fn retired(change: &RowChange) -> Vec<&SessionSnapshot> {
    change.rows_that_left_for(DepartureReason::ItsProcessNowRunsAnother)
}

fn nothing_retired() -> Vec<&'static SessionSnapshot> {
    Vec::new()
}

// MARK: - Arrival order

#[test]
fn concurrent_sessions_arrive_in_the_order_they_were_seen() {
    let mut engine = SessionStateEngine::new();

    let first = ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    let second = ingest(&mut engine, &session_start("beta", AgentSource::Claude));

    assert_eq!(first.arrival_index, 0);
    assert_eq!(second.arrival_index, 1);
}

/// A reused index would drop the newcomer into the departed session's place, halfway up a
/// list the reader had already learned. The index is what keeps rows still, so it only ever
/// moves forward.
#[test]
fn a_new_session_never_takes_a_departed_sessions_place() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(&mut engine, &session_start("beta", AgentSource::Claude));

    engine.remove_session("claude:alpha");
    let third = ingest(&mut engine, &session_start("gamma", AgentSource::Claude));

    assert_eq!(third.arrival_index, 2);
}

#[test]
fn the_arrival_index_survives_later_events_in_the_same_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(&mut engine, &session_start("beta", AgentSource::Claude));

    let updated = ingest(
        &mut engine,
        &claude("beta", EventKind::TurnStarted, start().after(seconds(5))),
    );

    assert_eq!(updated.arrival_index, 1);
}

// MARK: - Session end

#[test]
fn session_end_closes_the_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(
        &mut engine,
        &claude("alpha", EventKind::TurnStarted, start().after(seconds(1))),
    );

    let closed = ingest(
        &mut engine,
        &claude("alpha", EventKind::SessionEnded, start().after(seconds(2))),
    );

    assert_eq!(closed.phase, SessionPhase::SessionClosed);
    assert_eq!(closed.activities, []);
}

#[test]
fn session_end_normalizes_from_the_hook_name() {
    let event = codex_hook(
        "SessionEnd",
        &JsonValue::object([("session_id", JsonValue::string("id_alpha"))]),
        start(),
    );

    assert_eq!(event.kind, EventKind::SessionEnded);
}

// MARK: - Codex desktop termination

#[test]
fn quitting_the_desktop_app_closes_only_its_own_sessions() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            session_start("desktop", AgentSource::Codex),
            SessionClientKind::Desktop,
        ),
    );
    ingest(
        &mut engine,
        &from_client(
            session_start("cli", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );
    ingest(
        &mut engine,
        &from_client(
            session_start("claude", AgentSource::Claude),
            SessionClientKind::Cli,
        ),
    );

    let closed =
        engine.mark_desktop_sessions_closed(AgentSource::Codex, start().after(seconds(10)));

    assert_eq!(ids(&closed), ["codex:desktop"]);
    assert_eq!(
        phase_of(&engine, "codex:desktop"),
        Some(SessionPhase::SessionClosed)
    );
    assert_eq!(phase_of(&engine, "codex:cli"), Some(SessionPhase::Idle));
    assert_eq!(phase_of(&engine, "claude:claude"), Some(SessionPhase::Idle));
}

#[test]
fn quitting_the_desktop_app_twice_reports_nothing_the_second_time() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            session_start("desktop", AgentSource::Codex),
            SessionClientKind::Desktop,
        ),
    );

    engine.mark_desktop_sessions_closed(AgentSource::Codex, start().after(seconds(10)));
    let second =
        engine.mark_desktop_sessions_closed(AgentSource::Codex, start().after(seconds(20)));

    assert_eq!(second, []);
}

/// A thread begun in a terminal and taken up in the desktop app is the app's from then on: the
/// terminal's `codex` is no longer its process.
#[test]
fn a_thread_taken_up_in_the_desktop_app_lets_go_of_the_terminals_process() {
    let mut engine = SessionStateEngine::new();
    let mut started = from_client(
        session_start("thread", AgentSource::Codex),
        SessionClientKind::Cli,
    );
    started.agent_process_id = Some(700);
    ingest(&mut engine, &started);
    let row = |engine: &SessionStateEngine| engine.snapshot("codex:thread").cloned().unwrap();
    assert_eq!(row(&engine).agent_process_id, Some(700));

    ingest(
        &mut engine,
        &from_client(
            session_start("thread", AgentSource::Codex),
            SessionClientKind::Desktop,
        ),
    );

    assert_eq!(row(&engine).client_kind, Some(SessionClientKind::Desktop));
    assert_eq!(row(&engine).agent_process_id, None);
}

/// A thread is held by one process at a time: its own, the server terminals share, or the
/// desktop app's. Whichever its last hook came from replaces the one before.
#[test]
fn a_thread_moves_between_its_own_process_the_shared_server_and_the_desktop_app() {
    let mut engine = SessionStateEngine::new();
    let start = |kind| from_client(session_start("thread", AgentSource::Codex), kind);
    let served = || EventEnvelope {
        shared_host_process_id: Some(897),
        ..start(SessionClientKind::Cli)
    };
    let processes = |engine: &SessionStateEngine| {
        let row = engine.snapshot("codex:thread").unwrap();
        (row.agent_process_id, row.shared_host_process_id)
    };

    ingest(&mut engine, &on_process(start(SessionClientKind::Cli), 700));
    assert_eq!(processes(&engine), (Some(700), None));
    ingest(&mut engine, &served());
    assert_eq!(processes(&engine), (None, Some(897)));
    ingest(&mut engine, &start(SessionClientKind::Cli));
    assert_eq!(
        processes(&engine),
        (None, Some(897)),
        "a hook that names no process changes nothing"
    );
    ingest(&mut engine, &on_process(start(SessionClientKind::Cli), 701));
    assert_eq!(processes(&engine), (Some(701), None));
    ingest(&mut engine, &served());
    ingest(&mut engine, &start(SessionClientKind::Desktop));
    assert_eq!(processes(&engine), (None, None));
}

// MARK: - Loss of signal

#[test]
fn only_unwatched_sessions_fall_back_to_disconnected() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(working("watched-pid", AgentSource::Claude), 4_242),
    );
    ingest(
        &mut engine,
        &from_client(
            working("watched-app", AgentSource::Codex),
            SessionClientKind::Desktop,
        ),
    );
    ingest(
        &mut engine,
        &from_client(
            working("unwatched", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );

    let disconnected = engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(1_000)),
        seconds(900),
        &BTreeSet::from([
            "claude:watched-pid".to_owned(),
            "codex:watched-app".to_owned(),
        ]),
    );

    assert_eq!(ids(&disconnected), ["codex:unwatched"]);
    assert_eq!(
        phase_of(&engine, "codex:unwatched"),
        Some(SessionPhase::Disconnected)
    );
    assert_eq!(
        phase_of(&engine, "claude:watched-pid"),
        Some(SessionPhase::Executing)
    );
    assert_eq!(
        phase_of(&engine, "codex:watched-app"),
        Some(SessionPhase::Executing)
    );
}

#[test]
fn a_pid_alone_does_not_count_as_a_watch_the_engine_invented() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(
            from_client(
                working("has-pid", AgentSource::Codex),
                SessionClientKind::Cli,
            ),
            4_242,
        ),
    );

    let disconnected = engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(1_000)),
        seconds(900),
        &BTreeSet::new(),
    );

    assert_eq!(
        ids(&disconnected),
        ["codex:has-pid"],
        "only the caller knows which sessions are actually watched; a PID is not proof"
    );
}

#[test]
fn a_non_positive_threshold_demotes_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            working("unwatched", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );

    assert_eq!(
        engine.mark_unwatched_sessions_disconnected(
            start().after(seconds(10_000)),
            Duration::ZERO,
            &BTreeSet::new(),
        ),
        []
    );
}

#[test]
fn disconnect_does_not_pretend_something_was_observed() {
    let mut engine = SessionStateEngine::new();
    let observed_at = start().after(seconds(1));
    ingest(
        &mut engine,
        &from_client(
            envelope(
                "unwatched",
                AgentSource::Codex,
                EventKind::TurnStarted,
                observed_at,
            ),
            SessionClientKind::Cli,
        ),
    );

    engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(1_000)),
        seconds(900),
        &BTreeSet::new(),
    );

    assert_eq!(
        engine
            .snapshot("codex:unwatched")
            .map(|row| row.last_observed_at),
        Some(observed_at)
    );
}

#[test]
fn a_session_still_within_the_threshold_keeps_its_phase() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            working("unwatched", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );

    let disconnected = engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(100)),
        seconds(900),
        &BTreeSet::new(),
    );

    assert_eq!(disconnected, []);
    assert_eq!(
        phase_of(&engine, "codex:unwatched"),
        Some(SessionPhase::Executing)
    );
}

#[test]
fn a_new_event_brings_a_disconnected_session_back() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            working("unwatched", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );
    engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(1_000)),
        seconds(900),
        &BTreeSet::new(),
    );

    let resumed = ingest(
        &mut engine,
        &envelope(
            "unwatched",
            AgentSource::Codex,
            EventKind::TurnStarted,
            start().after(seconds(1_001)),
        ),
    );

    assert_eq!(resumed.phase, SessionPhase::Executing);
}

/// Not a case of `SessionLifecycleTests`: what each kind of event makes of a row that lost its
/// signal. An event that says what the session is doing puts the row there. The ending of a
/// call says only that a call ended — one can end after its turn did — so the row stays as it
/// was until something says more, and so does a call a subagent starts.
#[test]
fn what_a_session_is_doing_brings_it_back_and_a_call_ending_does_not() {
    let after_a_main_thread_event = [
        (EventKind::SessionStarted, SessionPhase::Idle),
        (EventKind::TurnStarted, SessionPhase::Executing),
        (EventKind::ActivityStarted, SessionPhase::Executing),
        (EventKind::ActivityCompleted, SessionPhase::Disconnected),
        (EventKind::ActivityFailed, SessionPhase::Disconnected),
        (EventKind::UserInputRequired, SessionPhase::WaitingForUser),
        (EventKind::TurnCompleted, SessionPhase::Completed),
        (EventKind::TurnFailed, SessionPhase::Failed),
        (EventKind::TurnRateLimited, SessionPhase::RateLimited),
        (EventKind::TurnInterrupted, SessionPhase::Idle),
        (EventKind::SessionEnded, SessionPhase::SessionClosed),
    ];
    let disconnected = || {
        let mut engine = SessionStateEngine::new();
        ingest(
            &mut engine,
            &from_client(
                working("unwatched", AgentSource::Codex),
                SessionClientKind::Cli,
            ),
        );
        engine.mark_unwatched_sessions_disconnected(
            start().after(seconds(1_000)),
            seconds(900),
            &BTreeSet::new(),
        );
        engine
    };
    let next = |kind| {
        let mut next = envelope(
            "unwatched",
            AgentSource::Codex,
            kind,
            start().after(seconds(1_001)),
        );
        next.activity_id = Some("call".to_owned());
        next
    };

    for (kind, phase) in after_a_main_thread_event {
        let mut engine = disconnected();
        assert_eq!(ingest(&mut engine, &next(kind)).phase, phase, "{kind:?}");
    }

    let mut engine = disconnected();
    let mut of_a_subagent = next(EventKind::ActivityStarted);
    of_a_subagent.agent_id = Some("subagent".to_owned());
    assert_eq!(
        ingest(&mut engine, &of_a_subagent).phase,
        SessionPhase::Disconnected
    );
}

#[test]
fn waiting_for_user_is_never_demoted_to_disconnected() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &from_client(
            session_start("unwatched", AgentSource::Codex),
            SessionClientKind::Cli,
        ),
    );
    ingest(
        &mut engine,
        &envelope(
            "unwatched",
            AgentSource::Codex,
            EventKind::UserInputRequired,
            start().after(seconds(1)),
        ),
    );

    let disconnected = engine.mark_unwatched_sessions_disconnected(
        start().after(seconds(10_000)),
        seconds(900),
        &BTreeSet::new(),
    );

    assert!(
        disconnected.is_empty(),
        "a session waiting on a person has not lost its signal"
    );
}

// MARK: - Retiring closed sessions

#[test]
fn a_closed_session_is_retired_once_its_retention_elapses() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    engine.mark_session_closed("claude:alpha", start().after(seconds(10)));

    let removed = engine.remove_expired_closed_sessions(start().after(seconds(131)), seconds(120));

    assert_eq!(removed, ["claude:alpha"]);
    assert_eq!(engine.snapshots(), &BTreeMap::new());
}

#[test]
fn a_closed_session_stays_visible_until_its_retention_elapses() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    engine.mark_session_closed("claude:alpha", start().after(seconds(10)));

    let removed = engine.remove_expired_closed_sessions(start().after(seconds(100)), seconds(120));

    assert_eq!(removed, Vec::<String>::new());
    assert_eq!(
        phase_of(&engine, "claude:alpha"),
        Some(SessionPhase::SessionClosed)
    );
}

#[test]
fn an_open_session_is_never_retired() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &working("alpha", AgentSource::Claude));

    let removed =
        engine.remove_expired_closed_sessions(start().after(seconds(10_000)), seconds(120));

    assert_eq!(removed, Vec::<String>::new());
}

// MARK: - The session mode

/// A missing `permission_mode` means the mode is unknown and is never guessed. Guessing
/// `standard` turned a session that had started in plan mode into a working one the moment
/// its next prompt arrived without one.
#[test]
fn a_turn_without_a_declared_mode_keeps_the_one_already_known() {
    let mut engine = SessionStateEngine::new();
    let mut planned = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::TurnStarted,
        start(),
    );
    planned.mode = Some(SessionMode::Plan);
    ingest(&mut engine, &planned);

    let next = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "alpha",
            EventKind::TurnStarted,
            start().after(seconds(1)),
        ),
    );

    assert_eq!(next.mode, SessionMode::Plan);
    assert_eq!(next.phase, SessionPhase::Planning);
}

/// And a mode that is actually stated still wins, in both directions.
#[test]
fn a_declared_mode_always_replaces_the_one_before() {
    let mut engine = SessionStateEngine::new();
    let mut planned = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::TurnStarted,
        start(),
    );
    planned.mode = Some(SessionMode::Plan);
    ingest(&mut engine, &planned);

    let mut ordinary = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::TurnStarted,
        start().after(seconds(1)),
    );
    ordinary.mode = Some(SessionMode::Standard);
    let left = ingest(&mut engine, &ordinary);

    assert_eq!(left.mode, SessionMode::Standard);
    assert_eq!(left.phase, SessionPhase::Executing);
}

// MARK: - A closed session stays closed

/// ADR-0002: the state diagram has no edge leaving `SessionClosed`, and the protocol is
/// required to survive events arriving out of order — so a `Stop` landing after a
/// `SessionEnd` must not put the session back to work.
#[test]
fn a_late_event_cannot_reopen_a_closed_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(
        &mut engine,
        &claude("alpha", EventKind::SessionEnded, start().after(seconds(5))),
    );

    let late = ingest(
        &mut engine,
        &claude("alpha", EventKind::TurnCompleted, start().after(seconds(4))),
    );

    assert_eq!(late.phase, SessionPhase::SessionClosed);
    assert_eq!(
        late.last_observed_at,
        start().after(seconds(5)),
        "and the clock does not move back"
    );
}

/// What a late event still says about the session is kept; only its lifecycle meaning is
/// dropped.
#[test]
fn a_late_event_still_carries_what_it_knows_about_a_closed_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(
        &mut engine,
        &claude("alpha", EventKind::SessionEnded, start().after(seconds(5))),
    );

    let mut described = claude("alpha", EventKind::TurnStarted, start().after(seconds(4)));
    described.description = Some(SessionDescription {
        title: Some("Позднее имя".to_owned()),
        project_name: None,
        git_branch: Some("main".to_owned()),
    });
    let late = ingest(&mut engine, &described);

    assert_eq!(late.phase, SessionPhase::SessionClosed);
    assert_eq!(late.title.as_deref(), Some("Позднее имя"));
    assert_eq!(late.git_branch.as_deref(), Some("main"));
}

/// The identifier really is reused when a session is cleared and started again, and that is
/// a new session's first event rather than a late one from the old.
#[test]
fn a_session_start_still_reopens_a_closed_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    ingest(
        &mut engine,
        &claude("alpha", EventKind::SessionEnded, start().after(seconds(5))),
    );

    let reopened = ingest(
        &mut engine,
        &claude(
            "alpha",
            EventKind::SessionStarted,
            start().after(seconds(6)),
        ),
    );

    assert_eq!(reopened.phase, SessionPhase::Idle);
}

/// `/clear` is not a new session to Codex — the identifier is reused, which the engine
/// already relies on to reopen a closed one. The only thing that says the conversation was
/// thrown away is a `SessionStart` arriving at a session that was in the middle of something,
/// and the reset a session start already performs *is* the reaction: no new event, and no
/// need to read the `source` field that distinguishes clear from startup.
///
/// What was missing is this test. The one that reopens a session covers a start after
/// `SessionEnded`, and a session holding a running tool call is a different state: there the
/// risk is not "does it come back" but "does the work it was doing come back with it".
#[test]
fn a_start_arriving_mid_work_throws_away_what_the_turn_was_doing() {
    let mut engine = SessionStateEngine::new();
    let session = JsonValue::object([("session_id", JsonValue::string("id_session"))]);
    for declared_event in ["SessionStart", "UserPromptSubmit"] {
        ingest(&mut engine, &codex_hook(declared_event, &session, start()));
    }
    let working = ingest(
        &mut engine,
        &codex_hook(
            "PreToolUse",
            &JsonValue::object([
                ("session_id", JsonValue::string("id_session")),
                ("tool_use_id", JsonValue::string("id_call")),
                ("tool_name", JsonValue::string("Bash")),
            ]),
            start().after(seconds(1)),
        ),
    );
    assert_eq!(working.phase, SessionPhase::Executing);
    assert_eq!(working.activities.len(), 1);

    let cleared = ingest(
        &mut engine,
        &codex_hook(
            "SessionStart",
            &JsonValue::object([
                ("session_id", JsonValue::string("id_session")),
                ("source", JsonValue::string("clear")),
            ]),
            start().after(seconds(2)),
        ),
    );

    assert_eq!(cleared.phase, SessionPhase::Idle);
    assert!(
        cleared.activities.is_empty(),
        "a cleared conversation is not still running a call"
    );
}

/// A second death signal must not restart the retention clock that is about to retire it.
#[test]
fn closing_an_already_closed_session_changes_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    let closed = engine
        .mark_session_closed("claude:alpha", start().after(seconds(5)))
        .expect("the first signal closes the session");

    assert_eq!(
        engine.mark_session_closed("claude:alpha", start().after(seconds(60))),
        None
    );
    assert_eq!(
        engine
            .snapshot("claude:alpha")
            .map(|row| row.last_observed_at),
        Some(closed.last_observed_at)
    );
}

// MARK: - Session title

#[test]
fn the_agents_own_title_replaces_the_source_name() {
    let mut engine = SessionStateEngine::new();

    let snapshot = ingest(
        &mut engine,
        &titled(
            claude("alpha", EventKind::SessionStarted, start()),
            "AGENTS.md в CLAUDE.md",
        ),
    );

    assert_eq!(snapshot.title.as_deref(), Some("AGENTS.md в CLAUDE.md"));
}

#[test]
fn an_event_without_a_title_keeps_the_one_already_known() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &titled(
            claude("alpha", EventKind::SessionStarted, start()),
            "Первый заголовок",
        ),
    );

    let later = ingest(
        &mut engine,
        &claude(
            "alpha",
            EventKind::ActivityCompleted,
            start().after(seconds(1)),
        ),
    );

    assert_eq!(later.title.as_deref(), Some("Первый заголовок"));
}

/// A session nobody has named has no name. The engine used to fill one in from the product
/// — "Claude Code" — which the row then printed beside the Claude icon, saying the same
/// thing twice, and the hover card repeated it on two consecutive lines.
#[test]
fn a_session_nobody_has_named_has_no_name() {
    let mut engine = SessionStateEngine::new();

    let claude = ingest(&mut engine, &session_start("alpha", AgentSource::Claude));
    let codex = ingest(&mut engine, &session_start("beta", AgentSource::Codex));

    assert_eq!(claude.title, None);
    assert_eq!(codex.title, None);
}

// MARK: - A process that moved on to another session

/// Seen on a real machine: starting `claude` and then resuming an earlier conversation is
/// two sessions in one process. The first one lives about two seconds — long enough to send
/// a start and an end — and the row it left behind sat on the widget with no name and
/// nothing to say until the retention ran out.
#[test]
fn a_closed_session_leaves_when_its_process_turns_out_to_run_another() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(claude("throwaway", EventKind::SessionStarted, start()), 501),
    );
    ingest(
        &mut engine,
        &on_process(
            claude(
                "throwaway",
                EventKind::SessionEnded,
                start().after(seconds(2)),
            ),
            501,
        ),
    );

    let resumed = on_process(
        claude(
            "resumed",
            EventKind::SessionStarted,
            start().after(seconds(2)),
        ),
        501,
    );
    let change = engine.receive(&resumed).unwrap();

    assert_eq!(
        retired(&change)
            .iter()
            .map(|row| row.id())
            .collect::<Vec<_>>(),
        ["claude:throwaway"]
    );
    assert_eq!(engine.snapshot("claude:throwaway"), None);
    assert!(engine.snapshot("claude:resumed").is_some());
}

/// macOS hands process numbers out again. A row closed long ago that happens to share its
/// number with a session starting now is not that session's tail: under "remove closed
/// sessions by hand" it is a row the person chose to keep, and this rule must not take it.
/// The tail of a resume closes a second or two before the resumed session starts.
#[test]
fn a_closed_row_from_long_ago_is_not_taken_for_the_tail_of_a_resume() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(claude("kept", EventKind::SessionStarted, start()), 501),
    );
    ingest(
        &mut engine,
        &on_process(
            claude("kept", EventKind::SessionEnded, start().after(seconds(600))),
            501,
        ),
    );

    let newcomer = on_process(
        claude(
            "newcomer",
            EventKind::SessionStarted,
            start().after(seconds(4_200)),
        ),
        501,
    );
    let change = engine.receive(&newcomer).unwrap();

    assert_eq!(retired(&change), nothing_retired());
    assert!(engine.snapshot("claude:kept").is_some());
}

/// The resumed session keeps its own identifier, so the row it comes back to is its own —
/// the one thing this rule must never take away.
#[test]
fn a_resumed_session_keeps_the_row_it_is_coming_back_to() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(claude("alpha", EventKind::SessionStarted, start()), 501),
    );
    ingest(
        &mut engine,
        &on_process(
            claude("alpha", EventKind::SessionEnded, start().after(seconds(60))),
            501,
        ),
    );

    let resumed = on_process(
        claude(
            "alpha",
            EventKind::SessionStarted,
            start().after(seconds(120)),
        ),
        502,
    );
    let coming = engine.receive(&resumed).unwrap();
    assert_eq!(retired(&coming), nothing_retired());
    let revived = coming.row.expect("the event took a row");

    assert_eq!(revived.phase, SessionPhase::Idle);
    assert_eq!(
        revived.arrival_index, 0,
        "the row a person was looking at stays where it was"
    );
}

/// Events arrive out of order, and a late start from a session that once held this process
/// number must not take away the row of the session running on it now.
#[test]
fn a_live_session_is_never_retired_by_another_on_its_process() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(claude("alpha", EventKind::SessionStarted, start()), 501),
    );

    let other = on_process(
        claude("beta", EventKind::SessionStarted, start().after(seconds(1))),
        501,
    );
    let change = engine.receive(&other).unwrap();

    assert_eq!(retired(&change), nothing_retired());
    assert!(engine.snapshot("claude:alpha").is_some());
}

/// Codex in a terminal names its process too, and the rule is the same for it: a thread that
/// closed moments before another started in the same `codex` has nothing left to show in
/// that terminal.
#[test]
fn a_codex_thread_closed_just_before_another_starts_in_its_terminal_leaves() {
    let mut engine = SessionStateEngine::new();
    let in_terminal = |id: &str, kind: EventKind, at: Moment| {
        on_process(
            from_client(
                envelope(id, AgentSource::Codex, kind, at),
                SessionClientKind::Cli,
            ),
            701,
        )
    };
    ingest(
        &mut engine,
        &in_terminal("first", EventKind::SessionStarted, start()),
    );
    ingest(
        &mut engine,
        &in_terminal("first", EventKind::SessionEnded, start().after(seconds(30))),
    );

    let next = in_terminal(
        "next",
        EventKind::SessionStarted,
        start().after(seconds(31)),
    );
    let change = engine.receive(&next).unwrap();

    assert_eq!(
        retired(&change)
            .iter()
            .map(|row| row.id())
            .collect::<Vec<_>>(),
        ["codex:first"]
    );
}

/// One server holds the threads of every terminal, so a start in one says nothing of a thread
/// just closed in another.
#[test]
fn a_thread_closed_in_the_shared_server_stays_when_another_starts_there() {
    let mut engine = SessionStateEngine::new();
    let served = |id: &str, kind: EventKind, at: Moment| EventEnvelope {
        client_kind: Some(SessionClientKind::Cli),
        shared_host_process_id: Some(897),
        ..envelope(id, AgentSource::Codex, kind, at)
    };
    ingest(
        &mut engine,
        &served("first", EventKind::SessionStarted, start()),
    );
    ingest(
        &mut engine,
        &served("first", EventKind::SessionEnded, start().after(seconds(30))),
    );

    let next = served(
        "next",
        EventKind::SessionStarted,
        start().after(seconds(31)),
    );
    let change = engine.receive(&next).unwrap();

    assert_eq!(retired(&change), nothing_retired());
    assert_eq!(
        phase_of(&engine, "codex:first"),
        Some(SessionPhase::SessionClosed)
    );
}

/// Codex in its desktop application reports no process number at all, so nothing it sends
/// can retire anything.
#[test]
fn an_event_with_no_process_number_retires_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &on_process(claude("alpha", EventKind::SessionStarted, start()), 501),
    );
    ingest(
        &mut engine,
        &on_process(
            claude("alpha", EventKind::SessionEnded, start().after(seconds(2))),
            501,
        ),
    );

    let anonymous = claude("beta", EventKind::SessionStarted, start().after(seconds(3)));
    let change = engine.receive(&anonymous).unwrap();

    assert_eq!(retired(&change), nothing_retired());
    assert!(engine.snapshot("claude:alpha").is_some());
}
