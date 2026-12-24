//! The one phase a restart may bring back, and the evidence it has to bring back with it.
//!
//! A session waiting for a person is the state that does not decay — nothing but that person
//! can end it, and no hook announces it a second time — so it is both the most useful state to
//! restore and the most expensive one to get wrong: the row it produces is the widget's
//! attention state.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::history;
use agent_watch_core::{
    ActivityKind, AgentSource, AwaitedDialog, EventEnvelope, EventKind, Moment, RememberedWait,
    RememberedWaitEvidence, SessionBlock, SessionEvent, SessionPhase, SessionSnapshot,
    SessionStateEngine, TranscriptFact, UserInputRequestKind, reduce,
};
use support::{ingest, moment, seconds, shell};

/// When the wait was observed, in seconds from the start of 1970.
const WAITED_AT: i64 = 1_700_000_000;

fn waited_at() -> Moment {
    moment(WAITED_AT)
}

/// A request for approval, asked of `agent` about `call`.
fn approval(agent: Option<&str>, call: Option<&str>) -> AwaitedDialog {
    AwaitedDialog {
        agent_id: agent.map(str::to_owned),
        activity_id: call.map(str::to_owned),
        kind: Some(UserInputRequestKind::Approval),
    }
}

/// The dialog `waiting()` is waiting on, and what the transcript is asked about.
fn dialog() -> AwaitedDialog {
    approval(None, Some("call-1"))
}

fn waiting() -> SessionSnapshot {
    let mut snapshot = SessionSnapshot::new("claude:abc", AgentSource::Claude, 0, waited_at());
    snapshot.phase = SessionPhase::WaitingForUser;
    snapshot.set_awaited_dialogs(vec![dialog()]);
    snapshot.activities = vec![shell("call-1", waited_at().before(seconds(5)))];
    snapshot
}

/// A wait on `dialogs`, observed when `waiting()` was.
fn wait_on(dialogs: Vec<AwaitedDialog>) -> RememberedWait {
    RememberedWait {
        dialogs,
        observed_at: waited_at(),
        codex_questions: BTreeMap::new(),
    }
}

fn returned(activity_id: &str, at: Moment) -> TranscriptFact {
    TranscriptFact::CallReturned {
        activity_id: activity_id.to_owned(),
        at,
    }
}

/// A request for approval from the session `abc`, heard when the wait was observed.
fn approval_requested(activity_id: Option<&str>) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "abc",
        EventKind::UserInputRequired,
        waited_at(),
    );
    event.activity_id = activity_id.map(str::to_owned);
    event.user_input_request_kind = Some(UserInputRequestKind::Approval);
    event
}

/// The oldest dialog of the wait the engine has set aside for `claude:abc`.
fn first_set_aside(engine: &SessionStateEngine) -> Option<&AwaitedDialog> {
    engine
        .remembered_waits_awaiting_evidence()
        .get("claude:abc")
        .and_then(|wait| wait.dialogs.first())
}

fn phase_of(engine: &SessionStateEngine, id: &str) -> Option<SessionPhase> {
    engine.snapshot(id).map(|row| row.phase)
}

/// The seam: the file keeps the wait, the engine refuses to claim it. Two rules that used to
/// be one function, and a row that came back saying "waiting for you" on a memory alone would
/// be the alarm that is always wrong.
#[test]
fn the_file_keeps_the_wait_and_the_engine_still_will_not_claim_it() {
    let waiting = waiting();

    let kept = history::remembered(&waiting, None);
    assert_eq!(kept.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        kept.unanswered_dialogs()
            .first()
            .and_then(|dialog| dialog.activity_id.as_deref()),
        Some("call-1")
    );
    assert_eq!(
        kept.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );

    let mut engine = SessionStateEngine::new();
    let restored = engine
        .restore(&[kept])
        .into_iter()
        .next()
        .expect("the restored row");

    assert_eq!(
        restored.phase,
        SessionPhase::Disconnected,
        "nothing has been heard, so nothing is claimed yet"
    );
    assert_eq!(restored.user_input_request_kind(), None);
    assert_eq!(
        first_set_aside(&engine).and_then(|dialog| dialog.activity_id.as_deref()),
        Some("call-1"),
        "the wait is set aside, not thrown away"
    );
}

/// The transcript agrees: the awaited call never reported back, and nothing at all has
/// happened since. That is the case this feature exists for.
#[test]
fn a_wait_the_transcript_does_not_contradict_comes_back() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    let restored = engine.confirm_remembered_wait(
        "claude:abc",
        Some(&RememberedWaitEvidence::from_facts(&[], &[dialog()])),
    );

    assert_eq!(
        restored.as_ref().map(|row| row.phase),
        Some(SessionPhase::WaitingForUser)
    );
    assert_eq!(
        restored
            .as_ref()
            .and_then(|row| row.unanswered_dialogs().first())
            .and_then(|dialog| dialog.activity_id.as_deref()),
        Some("call-1")
    );
    assert_eq!(
        restored
            .as_ref()
            .and_then(SessionSnapshot::user_input_request_kind),
        Some(UserInputRequestKind::Approval)
    );
    assert_eq!(
        restored.as_ref().map(|row| row.last_observed_at),
        Some(waited_at()),
        "the wait began then, and reading a file is not an event"
    );
    assert_eq!(
        engine.remembered_waits_awaiting_evidence(),
        &BTreeMap::new()
    );
}

/// A session remembered by a version that did not yet record whether a session had worked says
/// nothing about it. A wait that comes back says it for that session: nobody is asked anything
/// by a session that never took a turn. Once said, it has to outlast both the next restart and
/// the session going back to rest, or the row drops out of the active ones half an hour later.
///
/// `SessionOrderingTests` has this case as
/// `testAConfirmedWaitFromOldHistoryProvesTheSessionHasWorked`. There the old session is made
/// by writing one as JSON and taking the field out; this crate has no such form of a session,
/// so here the field is simply left unset.
#[test]
fn a_wait_that_comes_back_proves_the_session_has_worked() {
    let old = waiting();
    assert_eq!(old.worked_once, None);
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&old, None)]);

    let restored = engine
        .confirm_remembered_wait(
            "claude:abc",
            Some(&RememberedWaitEvidence::from_facts(&[], &[dialog()])),
        )
        .expect("a wait nothing contradicts");

    assert_eq!(restored.phase, SessionPhase::WaitingForUser);
    assert!(restored.has_worked());
    assert_eq!(
        SessionBlock::of(&restored, waited_at().after(seconds(3_600))),
        SessionBlock::Active
    );
    let remembered = history::remembered(&restored, None);
    assert!(
        remembered.has_worked(),
        "the inferred fact must survive the next restart"
    );
    let idle = reduce(
        remembered,
        SessionEvent::SessionStarted {
            mode: None,
            at: waited_at().after(seconds(4_000)),
        },
    );
    assert!(idle.has_worked());
    assert_eq!(
        SessionBlock::of(&idle, waited_at().after(seconds(8_000))),
        SessionBlock::Active
    );
}

/// The person answered while the app was down: the call reported back, so the wait is over
/// and the row must not be put back into it.
///
/// Dated at the wait itself rather than after it, which is what makes this the awaited call's
/// own doing. A record the reader cannot date lands exactly here — so this is the case where
/// "did anything happen since" says nothing and the identifier decides alone.
#[test]
fn an_answered_wait_does_not_come_back() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    let restored = engine.confirm_remembered_wait(
        "claude:abc",
        Some(&RememberedWaitEvidence::from_facts(
            &[returned("call-1", waited_at())],
            &[dialog()],
        )),
    );

    assert_eq!(restored, None);
    assert_eq!(
        phase_of(&engine, "claude:abc"),
        Some(SessionPhase::Disconnected)
    );
}

/// Transcript starts are late observations and preserve waits on the live path too.
#[test]
fn an_observed_call_does_not_contradict_the_remembered_wait() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    let restored = engine.confirm_remembered_wait(
        "claude:abc",
        Some(&RememberedWaitEvidence::from_facts(
            &[TranscriptFact::CallStarted {
                activity_id: "call-9".to_owned(),
                kind: ActivityKind::Shell,
                at: waited_at().after(seconds(3_600)),
            }],
            &[dialog()],
        )),
    );

    assert_eq!(
        restored.as_ref().map(|row| row.phase),
        Some(SessionPhase::WaitingForUser)
    );
}

/// A transcript that could not be found or read says nothing, and nothing is not weak
/// evidence for a claim about a person.
#[test]
fn a_wait_no_file_can_answer_for_is_dropped() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    let restored = engine.confirm_remembered_wait("claude:abc", None);

    assert_eq!(restored, None);
    assert_eq!(
        phase_of(&engine, "claude:abc"),
        Some(SessionPhase::Disconnected)
    );
    assert!(
        engine.remembered_waits_awaiting_evidence().is_empty(),
        "answered either way, so nothing is left over"
    );
}

/// An event is the live truth and is younger than any file the app is part-way through
/// reading. The memory has to lose, and it has to lose without leaving anything behind.
#[test]
fn a_hook_arriving_first_wins_and_takes_the_memory_with_it() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "abc",
            EventKind::TurnStarted,
            waited_at().after(seconds(600)),
        ),
    );
    let refused = engine.confirm_remembered_wait(
        "claude:abc",
        Some(&RememberedWaitEvidence::from_facts(&[], &[dialog()])),
    );

    assert_eq!(refused, None);
    assert_eq!(
        phase_of(&engine, "claude:abc"),
        Some(SessionPhase::Executing)
    );
    assert_eq!(
        engine.remembered_waits_awaiting_evidence(),
        &BTreeMap::new()
    );
}

/// A permission request names no call of its own, and when nothing was open there is nothing
/// for it to inherit. Such a wait is judged by whether the session did anything at all
/// afterwards, which is enough on its own.
#[test]
fn a_wait_naming_no_call_is_still_judged_by_what_followed_it() {
    let unnamed = approval(None, None);
    let wait = wait_on(vec![unnamed.clone()]);

    assert!(history::wait_still_holds(
        &wait,
        Some(&RememberedWaitEvidence::from_facts(
            &[],
            std::slice::from_ref(&unnamed)
        ))
    ));
    assert!(!history::wait_still_holds(
        &wait,
        Some(&RememberedWaitEvidence::from_facts(
            &[returned("anything", waited_at().after(seconds(1)))],
            std::slice::from_ref(&unnamed)
        ))
    ));
}

/// A wait naming no dialog at all is not a wait. It is what a memory file written before the
/// dialogs were recorded brings back, and there is nothing in it to ask the transcript about —
/// so the row keeps the answer that costs nothing.
#[test]
fn a_wait_that_names_no_dialog_is_dropped() {
    let wait = wait_on(Vec::new());

    assert!(!history::wait_still_holds(
        &wait,
        Some(&RememberedWaitEvidence::from_facts(&[], &[]))
    ));
}

/// Every other phase is still left behind, for the reason it always was: a phase claiming
/// work with no activities and an old age is what an unexplained silence is reported as.
#[test]
fn no_other_phase_is_kept() {
    for phase in SessionPhase::ALL {
        if phase == SessionPhase::WaitingForUser {
            continue;
        }
        let mut snapshot = waiting();
        snapshot.phase = phase;
        assert_eq!(
            history::remembered(&snapshot, None).phase,
            SessionPhase::Disconnected,
            "{phase:?}"
        );
        assert!(
            history::remembered(&snapshot, None)
                .unanswered_dialogs()
                .is_empty(),
            "{phase:?}"
        );
    }
}

/// The window between restoring and the transcript answering, in which the file is rewritten
/// anyway.
///
/// `restore` demotes the row to `no signal` and holds the wait in memory alone, and the
/// application publishes right there — a session leaving is written at once, so the write is
/// not deferred. If the records took the demoted row at face value, the launch that exists to
/// bring the wait back would be the thing that erased it, and quitting before the read
/// finished would lose it for good.
#[test]
fn a_wait_still_being_checked_is_not_erased_from_the_file_by_the_launch_that_restored_it() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);

    let written = history::records(
        engine.snapshots().values(),
        engine.remembered_waits_awaiting_evidence(),
    );

    let record = written.first().expect("the record of the restored row");
    assert_eq!(
        record.phase,
        SessionPhase::WaitingForUser,
        "the file goes on saying what it said"
    );
    assert_eq!(
        record
            .unanswered_dialogs()
            .first()
            .and_then(|dialog| dialog.activity_id.as_deref()),
        Some("call-1")
    );
    assert_eq!(
        record.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );
}

/// And once the question is settled the file follows the answer, rather than holding the wait
/// open for the life of the process.
#[test]
fn once_the_wait_is_answered_the_file_follows_the_answer() {
    let mut engine = SessionStateEngine::new();
    engine.restore(&[history::remembered(&waiting(), None)]);
    engine.confirm_remembered_wait(
        "claude:abc",
        Some(&RememberedWaitEvidence::from_facts(
            &[returned("call-1", waited_at().after(seconds(1)))],
            &[dialog()],
        )),
    );

    let written = history::records(
        engine.snapshots().values(),
        engine.remembered_waits_awaiting_evidence(),
    );

    let record = written.first().expect("the record of the restored row");
    assert_eq!(record.phase, SessionPhase::Disconnected);
    assert_eq!(record.unanswered_dialogs(), []);
}

#[test]
fn live_and_restored_waits_agree_on_which_transcript_facts_answer_them() {
    let later = waited_at().after(seconds(1));
    let facts = [
        returned("call-2", later),
        TranscriptFact::WorkEnded {
            activity_id: "call-2".to_owned(),
            at: later,
        },
        TranscriptFact::CallFailed {
            activity_id: "call-2".to_owned(),
            at: later,
        },
        returned("call-1", later),
        TranscriptFact::WorkEnded {
            activity_id: "call-1".to_owned(),
            at: later,
        },
        TranscriptFact::CallFailed {
            activity_id: "call-1".to_owned(),
            at: later,
        },
        TranscriptFact::CallStarted {
            activity_id: "call-2".to_owned(),
            kind: ActivityKind::Advisor,
            at: later,
        },
        TranscriptFact::TurnInterrupted { at: later },
        TranscriptFact::TurnInterrupted { at: waited_at() },
        TranscriptFact::TurnInterrupted {
            at: waited_at().before(seconds(1)),
        },
        TranscriptFact::TurnFailed { at: later },
        TranscriptFact::TurnFailed {
            at: waited_at().before(seconds(1)),
        },
        TranscriptFact::TurnRateLimited { at: later },
        TranscriptFact::TurnRateLimited {
            at: waited_at().before(seconds(1)),
        },
    ];
    for awaited_id in [Some("call-1"), None] {
        for fact in &facts {
            let mut live = SessionStateEngine::new();
            let waiting = ingest(&mut live, &approval_requested(awaited_id));
            let mut restored = SessionStateEngine::new();
            restored.restore(&[history::remembered(&waiting, None)]);

            live.apply_fact(fact, waiting.id());
            restored.confirm_remembered_wait(
                waiting.id(),
                Some(&RememberedWaitEvidence::from_facts(
                    std::slice::from_ref(fact),
                    &[approval(None, awaited_id)],
                )),
            );

            assert_eq!(
                phase_of(&live, waiting.id()) == Some(SessionPhase::WaitingForUser),
                phase_of(&restored, waiting.id()) == Some(SessionPhase::WaitingForUser),
                "awaited={awaited_id:?}, fact={fact:?}"
            );
        }
    }
}

#[test]
fn unnamed_live_wait_ignores_old_endings_but_accepts_current_ones() {
    for offset in [-1_i64, 0, 1] {
        let at = moment(WAITED_AT + offset);
        let facts = [
            returned("old-call", at),
            TranscriptFact::CallFailed {
                activity_id: "old-call".to_owned(),
                at,
            },
            TranscriptFact::WorkEnded {
                activity_id: "old-call".to_owned(),
                at,
            },
        ];
        for fact in &facts {
            let mut engine = SessionStateEngine::new();
            let waiting = ingest(&mut engine, &approval_requested(None));
            assert_eq!(
                waiting.unanswered_dialogs(),
                [approval(None, None)],
                "asked, with no call of its own to name"
            );
            engine.apply_fact(fact, waiting.id());
            assert_eq!(
                phase_of(&engine, waiting.id()),
                Some(if offset < 0 {
                    SessionPhase::WaitingForUser
                } else {
                    SessionPhase::Executing
                }),
                "{fact:?}"
            );
        }
    }
}

#[test]
fn historical_endings_do_not_answer_a_later_wait() {
    for id in [None, Some("call-1")] {
        let asked = approval(None, id);
        let wait = wait_on(vec![asked.clone()]);
        let evidence = RememberedWaitEvidence::from_facts(
            &[returned("call-1", waited_at().before(seconds(60)))],
            &[asked],
        );
        assert!(history::wait_still_holds(&wait, Some(&evidence)));
    }
}

/// A word from a session the row has moved on from must not spend the wait.
///
/// After `/bg` the parked original goes on reporting — the end of a turn that finished in the
/// copy, and its own end when its terminal closes — and the engine drops every one of those:
/// the copy is the conversation now. The wait is set aside for the *row*, and a message the
/// row refuses to apply is not the row speaking for itself.
#[test]
fn an_event_the_row_refuses_does_not_spend_its_remembered_wait() {
    let mut engine = SessionStateEngine::new();
    let mut waiting = waiting();
    waiting.continued_by = Some(vec!["copy".to_owned()]);
    engine.restore(&[history::remembered(&waiting, None)]);
    assert!(
        engine
            .remembered_waits_awaiting_evidence()
            .contains_key("claude:abc"),
        "set aside by the restore"
    );

    ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "abc",
            EventKind::SessionEnded,
            waited_at().after(seconds(60)),
        ),
    );

    assert_eq!(
        first_set_aside(&engine).and_then(|dialog| dialog.activity_id.as_deref()),
        Some("call-1"),
        "the original's parting word changed nothing on the row, so it spent nothing"
    );
    assert_eq!(
        phase_of(&engine, "claude:abc"),
        Some(SessionPhase::Disconnected),
        "and the row is where it was"
    );
}

/// A dialog belongs to one agent, and a restart that forgot which would hand the wait to the
/// main thread: the next call by any other subagent would then read as the answer, which is
/// the whole bug this owner exists to prevent — reintroduced by a restart.
#[test]
fn a_restart_remembers_which_agent_the_dialog_belongs_to() {
    let asked = approval(Some("reviewer-a"), Some("call-1"));
    let mut waiting = waiting();
    waiting.set_awaited_dialogs(vec![asked.clone()]);

    let kept = history::remembered(&waiting, None);
    assert_eq!(
        kept.unanswered_dialogs()
            .first()
            .and_then(|dialog| dialog.agent_id.as_deref()),
        Some("reviewer-a")
    );

    let mut engine = SessionStateEngine::new();
    engine.restore(&[kept]);

    assert_eq!(
        first_set_aside(&engine).and_then(|dialog| dialog.agent_id.as_deref()),
        Some("reviewer-a"),
        "the owner is set aside with the wait, not thrown away"
    );

    let restored = engine
        .confirm_remembered_wait(
            "claude:abc",
            Some(&RememberedWaitEvidence::from_facts(&[], &[asked])),
        )
        .expect("the wait comes back");

    assert_eq!(restored.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        restored
            .unanswered_dialogs()
            .first()
            .and_then(|dialog| dialog.agent_id.as_deref()),
        Some("reviewer-a")
    );
}

/// Every dialog crosses the restart, not just the first: two subagents can be asked at once,
/// and the file is all that brings either of them back.
#[test]
fn a_restart_remembers_every_dialog_and_not_only_the_first() {
    let first = approval(Some("reviewer-a"), Some("a-bash"));
    let second = AwaitedDialog {
        agent_id: Some("reviewer-b".to_owned()),
        activity_id: Some("b-bash".to_owned()),
        kind: Some(UserInputRequestKind::Selection),
    };
    let asked = vec![first, second];
    let mut waiting = waiting();
    waiting.set_awaited_dialogs(asked.clone());

    let kept = history::remembered(&waiting, None);
    assert_eq!(kept.unanswered_dialogs(), asked);

    let mut engine = SessionStateEngine::new();
    engine.restore(&[kept]);

    assert_eq!(
        engine
            .remembered_waits_awaiting_evidence()
            .get("claude:abc")
            .map(|wait| &wait.dialogs),
        Some(&asked),
        "both are set aside, and the wait is over only when the last is answered"
    );
}

/// The transcript answering one of two remembered dialogs leaves the other on screen. Read as
/// one wait with one awaited call, the first ending it found retracted the whole thing — and
/// the row came back saying "no signal" while a person was still being asked.
#[test]
fn an_answer_to_one_remembered_dialog_does_not_retract_the_other() {
    let answered = approval(Some("reviewer-a"), Some("a-bash"));
    let still_open = approval(Some("reviewer-b"), Some("b-bash"));
    let wait = wait_on(vec![answered, still_open]);

    assert!(history::wait_still_holds(
        &wait,
        Some(&RememberedWaitEvidence::from_facts(
            &[returned("a-bash", waited_at().after(seconds(30)))],
            &wait.dialogs
        ))
    ));
    assert!(
        !history::wait_still_holds(
            &wait,
            Some(&RememberedWaitEvidence::from_facts(
                &[
                    returned("a-bash", waited_at().after(seconds(30))),
                    returned("b-bash", waited_at().after(seconds(31))),
                ],
                &wait.dialogs
            ))
        ),
        "and once the last of them is answered the wait is over"
    );
}

/// The same rule as a live wait, on the restart path: with no call named, any ending in the
/// transcript answers the dialog — and that is the main thread's rule. The transcript being
/// read is the parent's, so for a subagent's dialog every ending in it belongs to somebody
/// else by definition.
#[test]
fn the_parents_transcript_does_not_answer_a_subagents_dialog_it_cannot_name() {
    let ending = returned("some-other-call", waited_at().after(seconds(10)));

    let main_thread =
        RememberedWaitEvidence::from_facts(std::slice::from_ref(&ending), &[approval(None, None)]);
    assert!(
        main_thread
            .dialogs
            .first()
            .and_then(|dialog| dialog.call_ended_at)
            .is_some(),
        "with one agent, any ending is the only evidence there can be"
    );

    let subagent = RememberedWaitEvidence::from_facts(
        std::slice::from_ref(&ending),
        &[approval(Some("reviewer-a"), None)],
    );
    assert_eq!(
        subagent
            .dialogs
            .first()
            .and_then(|dialog| dialog.call_ended_at),
        None,
        "it ended somebody else's call"
    );
}
