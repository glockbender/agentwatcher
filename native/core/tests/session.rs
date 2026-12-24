//! What a session says about itself: which state a person would put it in, and whether its
//! quiet is accounted for.
//!
//! The cases of `SessionAttentionTests` on the Swift side, under the same names. The rest, the
//! silence rules among them, have no Swift counterpart.

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use agent_watch_core::silence::{
    DEFAULT_UNEXPLAINED_AFTER, fault, is_expected, is_unexplained, may_end_without_a_hook,
};
use agent_watch_core::{
    AgentSource, Moment, MonitoringFault, SessionAttention, SessionAttentionCounts,
    SessionClientKind, SessionMode, SessionPhase, SessionSnapshot,
};
use support::{claude_session, moment, seconds, session_at_index, shell};

// MARK: - SessionAttentionTests

/// The table written out, rather than derived from the function it is checking.
///
/// Compilation already proves every phase is classified; what it cannot prove is that a phase
/// is classified where a person would put it.
#[test]
fn every_phase_is_classified_where_a_person_would_put_it() {
    let expected = BTreeMap::from([
        ("WaitingForUser", SessionAttention::NeedsPerson),
        ("Failed", SessionAttention::NeedsPerson),
        ("TerminalClosed", SessionAttention::NeedsPerson),
        ("Planning", SessionAttention::Working),
        ("Executing", SessionAttention::Working),
        ("WaitingForChildren", SessionAttention::Working),
        ("Completed", SessionAttention::Done),
        ("Idle", SessionAttention::Quiet),
        ("RateLimited", SessionAttention::Quiet),
        ("Disconnected", SessionAttention::Quiet),
        ("SessionClosed", SessionAttention::Closed),
    ]);

    assert_eq!(
        expected.len(),
        SessionPhase::ALL.len(),
        "a new phase needs a place in this table"
    );
    for phase in SessionPhase::ALL {
        assert_eq!(
            Some(&phase.attention()),
            expected.get(format!("{phase:?}").as_str()),
            "{phase:?}"
        );
    }
}

/// The three phases that claim work, spelled out.
#[test]
fn claims_work_answers_exactly_as_before() {
    let claiming = [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
    ];
    for phase in SessionPhase::ALL {
        assert_eq!(phase.claims_work(), claiming.contains(&phase), "{phase:?}");
    }
}

/// The phases a session reaches only once a turn has begun, written out.
#[test]
fn every_phase_says_whether_a_session_in_it_has_worked() {
    let worked = [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
        SessionPhase::WaitingForUser,
        SessionPhase::Completed,
        SessionPhase::Failed,
        SessionPhase::RateLimited,
    ];
    for phase in SessionPhase::ALL {
        assert_eq!(
            phase.means_the_session_has_worked(),
            worked.contains(&phase),
            "{phase:?}"
        );
    }
}

fn observed() -> Moment {
    moment(1_000)
}

fn numbered(index: i64, phase: SessionPhase) -> SessionSnapshot {
    session_at_index(
        index,
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        observed(),
    )
}

fn counts(
    needs_person: usize,
    working: usize,
    done: usize,
    quiet: usize,
) -> SessionAttentionCounts {
    SessionAttentionCounts {
        needs_person,
        working,
        done,
        quiet,
    }
}

#[test]
fn counts_tally_each_phase_into_its_own_cell() {
    let tallied = SessionAttentionCounts::of(&[
        numbered(0, SessionPhase::WaitingForUser),
        numbered(1, SessionPhase::Failed),
        numbered(2, SessionPhase::Executing),
        numbered(3, SessionPhase::Planning),
        numbered(4, SessionPhase::WaitingForChildren),
        numbered(5, SessionPhase::Completed),
        numbered(6, SessionPhase::Idle),
        numbered(7, SessionPhase::Disconnected),
    ]);

    assert_eq!(tallied, counts(2, 3, 1, 2));
}

/// ADR-0002: a closed session is over, and the icon is about what is still going on.
#[test]
fn a_closed_session_is_counted_nowhere() {
    let tallied = SessionAttentionCounts::of(&[
        numbered(0, SessionPhase::SessionClosed),
        numbered(1, SessionPhase::SessionClosed),
        numbered(2, SessionPhase::Executing),
    ]);

    assert_eq!(tallied, counts(0, 1, 0, 0));
    assert_eq!(
        tallied.counted(),
        1,
        "three sessions went in, one of them counts"
    );
}

#[test]
fn no_sessions_is_four_zeroes_rather_than_nothing() {
    assert_eq!(
        SessionAttentionCounts::of(&[]),
        SessionAttentionCounts::EMPTY
    );
    assert_eq!(SessionAttentionCounts::EMPTY.counted(), 0);
}

/// The reason this type is comparable: what reads it redraws only on a change, and most of
/// what happens to a session does not move any of these four numbers.
#[test]
fn a_change_that_moves_no_count_compares_equal() {
    let before = SessionAttentionCounts::of(&[
        numbered(0, SessionPhase::Planning),
        numbered(1, SessionPhase::Idle),
    ]);
    let after = SessionAttentionCounts::of(&[
        numbered(0, SessionPhase::Executing),
        numbered(1, SessionPhase::Idle),
    ]);

    assert_eq!(before, after);
}

/// Written out, for the reason the phase table above is: the list is what the icon, the
/// summary line and the menu all read.
#[test]
fn the_counted_states_are_every_state_but_closed_in_reading_order() {
    assert_eq!(
        SessionAttention::COUNTED,
        [
            SessionAttention::NeedsPerson,
            SessionAttention::Working,
            SessionAttention::Done,
            SessionAttention::Quiet,
        ]
    );
    let but_closed: Vec<_> = SessionAttention::ALL
        .into_iter()
        .filter(|attention| *attention != SessionAttention::Closed)
        .collect();
    assert_eq!(SessionAttention::COUNTED.as_slice(), but_closed);
}

#[test]
fn a_count_is_asked_for_by_state() {
    let tallied = counts(1, 2, 3, 4);

    assert_eq!(
        SessionAttention::COUNTED.map(|attention| tallied.count_of(attention)),
        [1, 2, 3, 4]
    );
    assert_eq!(
        tallied.count_of(SessionAttention::Closed),
        0,
        "a closed session is counted nowhere"
    );
}

// MARK: - Silence

fn start() -> Moment {
    moment(4_000)
}

fn now() -> Moment {
    start().after(seconds(1_000))
}

fn in_phase(phase: SessionPhase) -> SessionSnapshot {
    claude_session(phase, start())
}

/// Whether `session` is unexplained `quiet_for` seconds after it was last heard from.
fn unexplained_after(session: &SessionSnapshot, quiet_for: u64) -> bool {
    is_unexplained(
        session,
        start().after(seconds(quiet_for)),
        DEFAULT_UNEXPLAINED_AFTER,
    )
}

#[test]
fn a_phase_that_accounts_for_its_own_quiet_is_not_worth_watching() {
    for phase in [
        SessionPhase::Idle,
        SessionPhase::WaitingForUser,
        SessionPhase::Completed,
        SessionPhase::Failed,
        SessionPhase::Disconnected,
        SessionPhase::SessionClosed,
    ] {
        assert!(is_expected(&in_phase(phase)), "{phase:?} explains itself");
    }
    for phase in [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
    ] {
        assert!(!is_expected(&in_phase(phase)), "{phase:?} claims work");
    }
}

/// Two questions that used to be one. Whether quiet is a fault has not changed: a person
/// answering a dialog takes as long as they take. Whether quiet is worth reading has — a
/// dismissed dialog fires no hook, so the wait can end with nobody announcing it.
#[test]
fn a_wait_for_a_person_is_worth_reading_though_its_quiet_is_no_fault() {
    let waiting = in_phase(SessionPhase::WaitingForUser);

    assert!(is_expected(&waiting), "nothing to blame the session for");
    assert!(
        may_end_without_a_hook(&waiting),
        "and yet something to look for"
    );

    for phase in [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
    ] {
        assert!(may_end_without_a_hook(&in_phase(phase)), "{phase:?}");
    }
    for phase in [
        SessionPhase::Idle,
        SessionPhase::Completed,
        SessionPhase::Failed,
        SessionPhase::Disconnected,
        SessionPhase::SessionClosed,
    ] {
        assert!(
            !may_end_without_a_hook(&in_phase(phase)),
            "{phase:?} ends only by a hook"
        );
    }
}

/// The whole point of the open-activity condition. A build running for an hour is silent and
/// completely explained: the call is right there in the session's list.
#[test]
fn a_long_running_command_is_not_a_fault() {
    let mut building = in_phase(SessionPhase::Executing);
    building.activities = vec![shell("call-1", start())];

    assert!(!unexplained_after(&building, 3_600));
}

#[test]
fn a_session_that_claims_work_with_nothing_running_is_a_fault() {
    assert!(unexplained_after(&in_phase(SessionPhase::Executing), 180));
}

/// A turn spent thinking rather than calling anything looks exactly like the fault, and is
/// ordinary. The threshold is what keeps the two apart.
#[test]
fn thinking_is_given_time_before_it_counts_as_a_fault() {
    assert!(!unexplained_after(&in_phase(SessionPhase::Executing), 179));
}

/// The number itself, and the measurement it answers to.
///
/// An advisor call runs on the model's own side: no hook announces it, and the record of it
/// reaches the transcript only when it returns, backdated to when it began. So the session
/// claims work, runs nothing the app can see and writes nothing, for as long as the call takes —
/// 236 seconds for the one measured on Claude Code 2.1.272. Two minutes put a warning triangle
/// on that healthy session every time.
///
/// Three minutes is still short of that longest call, deliberately: the warning is delayed
/// rather than abolished, because a threshold set past every honest pause would also be a
/// threshold that never reports a session the app has genuinely lost.
#[test]
fn two_minutes_of_an_advisor_call_is_not_yet_a_fault() {
    assert_eq!(DEFAULT_UNEXPLAINED_AFTER, Duration::from_secs(180));
    assert!(!unexplained_after(&in_phase(SessionPhase::Executing), 150));
}

#[test]
fn an_idle_session_is_never_a_fault_however_long_it_sits() {
    assert!(!unexplained_after(&in_phase(SessionPhase::Idle), 86_400));
}

/// A person answering a permission dialog takes as long as they take, and the widget's job
/// while they do is to keep asking — not to start doubting itself.
#[test]
fn waiting_for_a_person_is_never_a_fault() {
    assert!(!unexplained_after(
        &in_phase(SessionPhase::WaitingForUser),
        86_400
    ));
}

#[test]
fn a_non_positive_threshold_reports_nothing() {
    assert!(!is_unexplained(
        &in_phase(SessionPhase::Executing),
        start().after(seconds(86_400)),
        Duration::ZERO
    ));
}

/// The precedence that decides whether a quiet row gets a warning.
#[test]
fn silence_is_only_a_fault_when_nothing_else_already_explains_the_quiet() {
    let mut quiet = in_phase(SessionPhase::Executing);
    quiet.last_observed_at = now().before(DEFAULT_UNEXPLAINED_AFTER + seconds(1));
    let reported = |already_faulted, saw_fresh_record, is_being_read| {
        fault(
            &quiet,
            already_faulted,
            saw_fresh_record,
            is_being_read,
            now(),
            DEFAULT_UNEXPLAINED_AFTER,
        )
    };

    assert_eq!(
        reported(false, false, true),
        Some(MonitoringFault::UnexplainedSilence)
    );
    // A fault from the reading itself says why nothing is known, which is a better answer
    // than saying nothing is known.
    assert_eq!(reported(true, false, true), None);
    // Anything read this tick settles the question: the snapshot is one publish old.
    assert_eq!(reported(false, true, true), None);
    // A session with no file in hand is not being read at all, so its age stops moving for
    // that reason alone.
    assert_eq!(reported(false, false, false), None);

    let mut working = in_phase(SessionPhase::Executing);
    working.last_observed_at = now();
    assert_eq!(
        fault(
            &working,
            false,
            false,
            true,
            now(),
            DEFAULT_UNEXPLAINED_AFTER
        ),
        None
    );
}

// MARK: - Not held by a Swift case of its own

/// A moment earlier than the last thing heard is not quiet at all, however far back it is.
#[test]
fn a_clock_behind_the_last_thing_heard_is_not_silence() {
    assert!(!is_unexplained(
        &in_phase(SessionPhase::Executing),
        start().before(seconds(86_400)),
        DEFAULT_UNEXPLAINED_AFTER
    ));
}

/// Two sources can hand out the same label, so the source is part of a session's identifier —
/// and the label is read back out of it.
#[test]
fn a_session_is_named_by_its_source_and_its_label() {
    let id = SessionSnapshot::id_for(AgentSource::Codex, "id_0123");
    assert_eq!(id, "codex:id_0123");
    assert_ne!(id, SessionSnapshot::id_for(AgentSource::Claude, "id_0123"));

    let mut session = SessionSnapshot::new(&id, AgentSource::Codex, 0, observed());
    assert_eq!(session.id(), "codex:id_0123");
    assert_eq!(session.source(), AgentSource::Codex);
    assert_eq!(session.session_label(), "id_0123");
    assert_eq!(
        session.transcript_label(),
        "id_0123",
        "its own, while nothing continues it"
    );

    session.continued_by = Some(vec!["id_copy".to_owned(), "id_newest".to_owned()]);
    assert_eq!(
        session.transcript_label(),
        "id_newest",
        "the newest copy's file is the one still growing"
    );

    let unprefixed = SessionSnapshot::new("ж", AgentSource::Claude, 0, observed());
    assert_eq!(unprefixed.session_label(), "");
}

/// A background session has no window of its own. While a terminal is showing it, that
/// terminal is where a click goes; otherwise the agent's own process is.
#[test]
fn a_click_reaches_the_terminal_showing_a_background_session() {
    let mut session = numbered(0, SessionPhase::Executing);
    session.agent_process_id = Some(10);
    session.client_kind = Some(SessionClientKind::Background);
    assert_eq!(session.host_kind(), Some(SessionClientKind::Background));
    assert_eq!(session.host_process_id(), Some(10));

    session.viewer_process_id = Some(20);
    assert_eq!(session.host_kind(), Some(SessionClientKind::Cli));
    assert_eq!(session.host_process_id(), Some(20));

    session.client_kind = Some(SessionClientKind::Cli);
    assert_eq!(session.host_kind(), Some(SessionClientKind::Cli));
    assert_eq!(
        session.host_process_id(),
        Some(10),
        "a viewer means nothing for a session with a terminal of its own"
    );
}

/// A session that asked a question and went on working wants its person whatever its phase
/// says.
#[test]
fn an_open_question_wants_a_person_whatever_the_phase() {
    let mut session = numbered(0, SessionPhase::Executing);
    assert_eq!(session.attention(), SessionAttention::Working);

    session
        .set_pending_codex_questions(Some(BTreeMap::from([("question".to_owned(), observed())])));
    assert!(session.needs_user_reply());
    assert_eq!(session.attention(), SessionAttention::NeedsPerson);

    session.set_pending_codex_questions(Some(BTreeMap::new()));
    assert_eq!(session.attention(), SessionAttention::Working);
}

/// The list of who is being waited for and the row's summary of it change together, and a
/// list that was never written is told apart from one that was emptied.
#[test]
fn the_row_names_the_oldest_unanswered_question() {
    use agent_watch_core::{AwaitedDialog, UserInputRequestKind};

    let mut session = numbered(0, SessionPhase::WaitingForUser);
    assert_eq!(session.awaited_dialogs(), None);
    assert_eq!(session.unanswered_dialogs(), []);
    assert!(!session.is_awaiting_answer());

    let choice = AwaitedDialog {
        kind: Some(UserInputRequestKind::Selection),
        ..AwaitedDialog::default()
    };
    let approval = AwaitedDialog {
        agent_id: Some("reviewer".to_owned()),
        kind: Some(UserInputRequestKind::Approval),
        ..AwaitedDialog::default()
    };
    session.set_awaited_dialogs(vec![choice, approval.clone()]);
    assert_eq!(
        session.user_input_request_kind(),
        Some(UserInputRequestKind::Selection)
    );

    session.set_awaited_dialogs(vec![approval]);
    assert_eq!(
        session.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );

    session.clear_awaited();
    assert_eq!(session.user_input_request_kind(), None);
    assert_eq!(session.awaited_dialogs(), Some([].as_slice()));
    assert!(!session.is_awaiting_answer());
}
