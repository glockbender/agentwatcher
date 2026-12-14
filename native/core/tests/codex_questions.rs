//! The questions a Codex session asked and went on working beside: what keeps one open, what
//! answers or cancels it, and what a restart brings back.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::history;
use agent_watch_core::transcript_reader;
use agent_watch_core::{
    AgentSource, EventEnvelope, EventKind, Moment, RememberedWaitEvidence, SessionAttention,
    SessionClientKind, SessionPhase, SessionSnapshot, SessionStateEngine, TranscriptFact,
    UserInputRequestKind, label_for_raw_identifier,
};
use support::{ingest, moment, seconds};

fn start() -> Moment {
    moment(1_234)
}

/// `count` seconds after the start.
fn after(count: u64) -> Moment {
    start().after(seconds(count))
}

/// An event of the Codex session `thread`, heard `after_seconds` after the start.
fn event(kind: EventKind, after_seconds: u64) -> EventEnvelope {
    EventEnvelope::new(AgentSource::Codex, "thread", kind, after(after_seconds))
}

fn asked(id: &str, at: Moment) -> TranscriptFact {
    TranscriptFact::CodexQuestionAsked {
        activity_id: id.to_owned(),
        at,
    }
}

fn answered(id: &str, at: Moment) -> TranscriptFact {
    TranscriptFact::CodexQuestionAnswered {
        activity_id: id.to_owned(),
        at,
    }
}

fn questions<const N: usize>(asked: [(&str, Moment); N]) -> BTreeMap<String, Moment> {
    asked
        .into_iter()
        .map(|(id, at)| (id.to_owned(), at))
        .collect()
}

/// The questions the row `id` still has open, as the row stores them.
fn pending<'a>(engine: &'a SessionStateEngine, id: &str) -> Option<&'a BTreeMap<String, Moment>> {
    engine
        .snapshot(id)
        .and_then(SessionSnapshot::pending_codex_questions)
}

fn needs_user_reply(engine: &SessionStateEngine, id: &str) -> bool {
    engine
        .snapshot(id)
        .expect("the session's row")
        .needs_user_reply()
}

#[test]
fn questions_outlive_delivery_other_work_and_partial_replies() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&asked("first", after(1)), &id);
    engine.apply_fact(&asked("second", after(1)), &id);
    engine.apply_fact(
        &TranscriptFact::CallReturned {
            activity_id: "first".to_owned(),
            at: after(2),
        },
        &id,
    );
    let mut shell = event(EventKind::ActivityStarted, 3);
    shell.activity_id = Some("shell".to_owned());
    ingest(&mut engine, &shell);
    assert!(needs_user_reply(&engine, &id));
    ingest(&mut engine, &event(EventKind::TurnCompleted, 4));
    engine.apply_fact(&answered("first", after(5)), &id);
    assert_eq!(
        engine.snapshot(&id).map(SessionSnapshot::attention),
        Some(SessionAttention::NeedsPerson)
    );
    engine.apply_fact(&answered("second", after(6)), &id);
    assert_eq!(
        engine.snapshot(&id).map(|row| row.phase),
        Some(SessionPhase::Completed)
    );
    assert_eq!(
        engine.snapshot(&id).map(SessionSnapshot::attention),
        Some(SessionAttention::Done)
    );
}

#[test]
fn cancelled_question_cannot_reopen_from_a_late_read() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&asked("question", after(1)), &id);
    ingest(&mut engine, &event(EventKind::TurnInterrupted, 2));
    engine.apply_fact(&asked("question", after(1)), &id);
    assert!(!needs_user_reply(&engine, &id));
}

#[test]
fn earlier_interruption_does_not_clear_a_newer_question_or_rewind_the_cutoff() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&asked("newer", after(3)), &id);
    ingest(&mut engine, &event(EventKind::TurnInterrupted, 2));
    assert!(needs_user_reply(&engine, &id));
    ingest(&mut engine, &event(EventKind::TurnInterrupted, 5));
    ingest(&mut engine, &event(EventKind::TurnInterrupted, 2));
    engine.apply_fact(&asked("stale", after(5)), &id);
    assert!(!needs_user_reply(&engine, &id));
}

#[test]
fn restart_restores_only_questions_still_open_in_the_transcript() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    let first = asked("first", after(1));
    let second = asked("second", after(2));
    engine.apply_fact(&first, &id);
    engine.apply_fact(&second, &id);
    let history = history::records(engine.snapshots().values(), &BTreeMap::new());
    let mut restored = SessionStateEngine::new();
    assert!(
        !restored
            .restore(&history)
            .first()
            .expect("the restored row")
            .needs_user_reply()
    );
    let evidence =
        RememberedWaitEvidence::from_facts(&[first, second, answered("first", after(3))], &[]);
    let row = restored
        .confirm_remembered_wait(&id, Some(&evidence))
        .expect("the wait the transcript confirmed");
    assert!(row.needs_user_reply());
    assert_eq!(
        row.pending_codex_questions(),
        Some(&questions([("second", after(2))]))
    );
    restored.apply_fact(&answered("second", after(6)), &id);
    assert!(!needs_user_reply(&restored, &id));
}

#[test]
fn text_clears_earlier_questions_in_that_chat_and_does_not_clear_a_later_question() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    let other = ingest(
        &mut engine,
        &EventEnvelope::new(AgentSource::Codex, "other", EventKind::TurnStarted, start()),
    )
    .id()
    .to_owned();
    let older = asked("older", after(1));
    engine.apply_fact(&older, &id);
    engine.apply_fact(&older, &other);
    ingest(&mut engine, &event(EventKind::TurnStarted, 2));
    assert!(
        engine
            .snapshot(&id)
            .is_some_and(SessionSnapshot::needs_user_reply)
    );
    engine.apply_fact(&asked("newer", after(4)), &id);
    engine.apply_fact(&TranscriptFact::CodexTextSubmitted { at: after(3) }, &id);
    engine.apply_fact(&older, &id);
    assert_eq!(
        pending(&engine, &id),
        Some(&questions([("newer", after(4))]))
    );
    assert_eq!(
        pending(&engine, &other),
        Some(&questions([("older", after(1))]))
    );

    engine.apply_fact(&TranscriptFact::CodexTextSubmitted { at: after(5) }, &id);
    assert!(!needs_user_reply(&engine, &id));
}

#[test]
fn manual_reset_survives_restart_and_keeps_a_blocking_permission() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    let prior = asked("prior", after(1));
    engine.apply_fact(&prior, &id);
    let mut permission = event(EventKind::UserInputRequired, 2);
    permission.user_input_request_kind = Some(UserInputRequestKind::Approval);
    ingest(&mut engine, &permission);

    let reset = engine
        .reset_codex_question_beacon(&id, after(3))
        .expect("the row whose questions were reset");
    assert_eq!(reset.pending_codex_questions(), None);
    assert_eq!(reset.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        reset
            .unanswered_dialogs()
            .iter()
            .map(|dialog| dialog.kind)
            .collect::<Vec<_>>(),
        [Some(UserInputRequestKind::Approval)]
    );
    assert_eq!(reset.last_observed_at, after(2));
    engine.apply_fact(&prior, &id);
    assert_eq!(pending(&engine, &id), None);

    let mut restored = SessionStateEngine::new();
    restored.restore(&history::records(
        engine.snapshots().values(),
        &BTreeMap::new(),
    ));
    assert_eq!(
        restored
            .remembered_waits_awaiting_evidence()
            .get(&id)
            .map(|wait| wait.codex_questions.is_empty()),
        Some(true)
    );

    engine.apply_fact(&asked("fresh", after(4)), &id);
    assert_eq!(
        pending(&engine, &id),
        Some(&questions([("fresh", after(4))]))
    );
}

/// No Swift case sends an event between the restart and the transcript's answer. A new command
/// can run while an earlier question is still on screen, so the event spends the remembered
/// dialogs and leaves the questions for the transcript to answer for.
#[test]
fn an_event_after_a_restart_leaves_the_remembered_questions_to_the_transcript() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    let first = asked("first", after(1));
    engine.apply_fact(&first, &id);
    let mut permission = event(EventKind::UserInputRequired, 2);
    permission.user_input_request_kind = Some(UserInputRequestKind::Approval);
    ingest(&mut engine, &permission);
    let history = history::records(engine.snapshots().values(), &BTreeMap::new());
    let mut restored = SessionStateEngine::new();
    restored.restore(&history);
    assert_eq!(
        restored
            .remembered_waits_awaiting_evidence()
            .get(&id)
            .map(|wait| wait.dialogs.len()),
        Some(1),
        "the permission is remembered beside the question"
    );

    let mut command = event(EventKind::ActivityStarted, 4);
    command.activity_id = Some("command".to_owned());
    ingest(&mut restored, &command);

    let waiting = restored
        .remembered_waits_awaiting_evidence()
        .get(&id)
        .expect("the questions are still to be answered for");
    assert_eq!(waiting.dialogs, []);
    assert_eq!(waiting.codex_questions, questions([("first", after(1))]));
    let evidence = RememberedWaitEvidence::from_facts(&[first], &[]);
    let row = restored
        .confirm_remembered_wait(&id, Some(&evidence))
        .expect("the question the transcript confirmed");
    assert_eq!(
        row.pending_codex_questions(),
        Some(&questions([("first", after(1))]))
    );
}

/// The other side of the rule above: an interruption ends whatever was being asked, so nothing
/// is left for the transcript to bring back.
#[test]
fn an_interruption_after_a_restart_spends_the_remembered_questions() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&asked("first", after(1)), &id);
    let history = history::records(engine.snapshots().values(), &BTreeMap::new());
    let mut restored = SessionStateEngine::new();
    restored.restore(&history);

    ingest(&mut restored, &event(EventKind::TurnInterrupted, 4));

    assert_eq!(
        restored.remembered_waits_awaiting_evidence(),
        &BTreeMap::new()
    );
}

/// No Swift case reads a text or an interruption as evidence. Either one ends whatever was
/// asked before it, so a question cancelled while the app was down does not come back, and
/// one asked after it does.
#[test]
fn a_text_or_an_interruption_in_the_transcript_answers_for_the_questions_before_it() {
    let open = |facts: &[TranscriptFact]| {
        RememberedWaitEvidence::from_facts(facts, &[])
            .open_codex_questions
            .into_iter()
            .collect::<Vec<_>>()
    };
    let text = TranscriptFact::CodexTextSubmitted { at: after(2) };
    let interruption = TranscriptFact::TurnInterrupted { at: after(2) };

    assert_eq!(open(&[asked("first", after(1))]), ["first"]);
    for ending in [text, interruption] {
        assert_eq!(
            open(&[asked("first", after(1)), ending.clone()]),
            [] as [&str; 0],
            "{ending:?}"
        );
        assert_eq!(
            open(&[asked("first", after(1)), ending, asked("second", after(3))]),
            ["second"]
        );
    }
}

/// No Swift case asks a row that cannot hold a question. Only Codex asks one and goes on
/// working, and a row with no signal or no terminal says nothing about what is on screen.
#[test]
fn a_question_is_taken_only_by_a_codex_row_that_is_being_heard() {
    let mut engine = SessionStateEngine::new();
    let claude = ingest(
        &mut engine,
        &EventEnvelope::new(
            AgentSource::Claude,
            "thread",
            EventKind::TurnStarted,
            start(),
        ),
    )
    .id()
    .to_owned();
    assert_eq!(engine.apply_fact(&asked("first", after(1)), &claude), None);
    assert_eq!(pending(&engine, &claude), None);

    let mut silent = event(EventKind::TurnStarted, 0);
    silent.session_id = "silent".to_owned();
    silent.client_kind = Some(SessionClientKind::Cli);
    let silent = ingest(&mut engine, &silent).id().to_owned();
    let mut closed = event(EventKind::TurnStarted, 0);
    closed.session_id = "closed".to_owned();
    closed.client_kind = Some(SessionClientKind::Cli);
    let closed = ingest(&mut engine, &closed).id().to_owned();
    engine
        .mark_terminal_closed(&closed)
        .expect("a row in a terminal");
    engine.mark_unwatched_sessions_disconnected(
        after(1_000),
        seconds(900),
        &BTreeSet::from([claude.clone()]),
    );
    assert_eq!(
        [&silent, &closed].map(|id| engine.snapshot(id).map(|row| row.phase)),
        [
            Some(SessionPhase::Disconnected),
            Some(SessionPhase::TerminalClosed)
        ]
    );

    for id in [&silent, &closed] {
        assert_eq!(
            engine.apply_fact(&asked("first", after(1_001)), id),
            None,
            "{id}"
        );
        assert_eq!(pending(&engine, id), None, "{id}");
    }
}

/// No Swift case writes the file while a remembered question is still being checked. The
/// restored row has given the question up until the transcript answers for it, and the file
/// written in that window has to go on carrying it.
#[test]
fn a_question_still_being_checked_stays_in_what_is_remembered() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&asked("first", after(1)), &id);
    let mut restored = SessionStateEngine::new();
    restored.restore(&history::records(
        engine.snapshots().values(),
        &BTreeMap::new(),
    ));
    assert_eq!(pending(&restored, &id), None);

    let written_meanwhile = history::records(
        restored.snapshots().values(),
        restored.remembered_waits_awaiting_evidence(),
    );

    assert_eq!(
        written_meanwhile
            .iter()
            .map(|row| (row.phase, row.pending_codex_questions().cloned()))
            .collect::<Vec<_>>(),
        [(
            SessionPhase::Disconnected,
            Some(questions([("first", after(1))]))
        )]
    );
}

/// No Swift case reads an older text after a newer one. A transcript is read in bursts and a
/// re-read can bring an old line back; the newest text a person wrote stays the cutoff.
#[test]
fn an_older_text_read_late_does_not_move_the_cutoff_back() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    engine.apply_fact(&TranscriptFact::CodexTextSubmitted { at: after(5) }, &id);
    engine.apply_fact(&TranscriptFact::CodexTextSubmitted { at: after(3) }, &id);

    engine.apply_fact(&asked("between", after(4)), &id);

    assert_eq!(pending(&engine, &id), None);
}

#[test]
fn question_after_text_can_have_the_same_timestamp() {
    let mut engine = SessionStateEngine::new();
    let id = ingest(&mut engine, &event(EventKind::TurnStarted, 0))
        .id()
        .to_owned();
    let records = [
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_before","delivery":"async","questions":[{"title":"Before"}]}}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"item_reply","content":[{"type":"text","text":"Continue."}]}}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_after","delivery":"async","questions":[{"title":"After"}]}}}"#,
    ]
    .join("\n");
    let increment = transcript_reader::read(
        format!("{records}\n").as_bytes(),
        AgentSource::Codex,
        after(2),
    )
    .expect("an increment of three short lines");
    for fact in &increment.facts {
        engine.apply_fact(fact, &id);
    }
    engine.apply_fact(&TranscriptFact::CodexTextSubmitted { at: after(1) }, &id);
    let asked_after = label_for_raw_identifier("request_user_input_async:call_after:0");
    assert_eq!(
        pending(&engine, &id),
        Some(&questions([(asked_after.as_str(), after(2))]))
    );
}
