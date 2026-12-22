//! The transcript's way into the engine. What matters here is not that a fact reaches the
//! reducer — `reducer.rs` covers the rules themselves — but that it arrives under the same two
//! guards a hook event does. A transcript read is late by construction, so it is the most
//! likely source of exactly the out-of-order facts those guards exist for.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::silence;
use agent_watch_core::{
    ActivityKind, AgentSource, EventEnvelope, EventKind, Moment, MonitoringFault,
    SessionDescription, SessionMode, SessionPhase, SessionSnapshot, SessionStateEngine,
    SessionThreadKind, TranscriptFact, TranscriptSignals,
};
use support::{claude_event, ingest, moment, seconds};

const SESSION_ID: &str = "claude:alpha";

fn start() -> Moment {
    moment(3_000)
}

/// `count` seconds after the start.
fn after(count: u64) -> Moment {
    start().after(seconds(count))
}

fn turn_started() -> EventEnvelope {
    turn_started_at(start())
}

fn turn_started_at(observed_at: Moment) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::TurnStarted,
        observed_at,
    );
    event.mode = Some(SessionMode::Standard);
    event
}

fn call_started(id: &str) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::ActivityStarted,
        after(1),
    );
    event.activity_id = Some(id.to_owned());
    event.mode = Some(SessionMode::Standard);
    event.activity_kind = Some(ActivityKind::Shell);
    event
}

fn turn_completed(observed_at: Moment) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::TurnCompleted,
        observed_at,
    );
    event.mode = Some(SessionMode::Standard);
    event
}

fn call_completed(id: &str, observed_at: Moment) -> EventEnvelope {
    let mut event = EventEnvelope::new(
        AgentSource::Claude,
        "alpha",
        EventKind::ActivityCompleted,
        observed_at,
    );
    event.activity_id = Some(id.to_owned());
    event.mode = Some(SessionMode::Standard);
    event
}

fn call_returned(id: &str, at: Moment) -> TranscriptFact {
    TranscriptFact::CallReturned {
        activity_id: id.to_owned(),
        at,
    }
}

/// The advisor call every case here reads out of the transcript, five seconds in.
fn advisor_call_started() -> TranscriptFact {
    TranscriptFact::CallStarted {
        activity_id: "advisor-1".to_owned(),
        kind: ActivityKind::Advisor,
        at: after(5),
    }
}

fn activity_ids(row: &SessionSnapshot) -> Vec<&str> {
    row.activities
        .iter()
        .map(|activity| activity.id.as_str())
        .collect()
}

fn activity_kinds(row: &SessionSnapshot) -> Vec<ActivityKind> {
    row.activities
        .iter()
        .map(|activity| activity.kind)
        .collect()
}

#[test]
fn the_transcript_closes_a_call_no_hook_ever_closed() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));

    let changed = engine.apply_fact(&call_returned("call-1", after(5)), SESSION_ID);

    assert_eq!(changed.as_ref().map(activity_ids), Some(vec![]));
}

/// A background shell is answered at once with a handle while the command runs on, so its
/// own call returning must not close it. Only the notification of the work ending does.
#[test]
fn a_background_command_survives_its_call_and_ends_on_the_notification() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    let mut background = call_started("call-1");
    background.activity_outlives_its_call = true;
    ingest(&mut engine, &background);

    let after_return = engine.apply_fact(&call_returned("call-1", after(5)), SESSION_ID);
    assert_eq!(
        after_return, None,
        "the call returning is not the work ending"
    );
    assert_eq!(
        engine.snapshot(SESSION_ID).map(activity_ids),
        Some(vec!["call-1"])
    );

    let after_end = engine.apply_fact(
        &TranscriptFact::WorkEnded {
            activity_id: "call-1".to_owned(),
            at: after(90),
        },
        SESSION_ID,
    );
    assert_eq!(after_end.as_ref().map(activity_ids), Some(vec![]));
}

#[test]
fn an_interrupted_turn_comes_to_rest_rather_than_completing() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));

    let interrupted = engine.apply_fact(
        &TranscriptFact::TurnInterrupted { at: after(20) },
        SESSION_ID,
    );

    assert_eq!(
        interrupted.as_ref().map(|row| row.phase),
        Some(SessionPhase::Idle),
        "nothing completed, so nothing may say completed"
    );
    assert_eq!(interrupted.map(|row| row.activities), Some(vec![]));
}

/// A person who stops a turn and immediately types the next one is ahead of this reader:
/// the marker is still unread when the new turn's hook lands. Applied a poll later, it
/// would empty a turn that had only just begun and leave the row at rest while the agent
/// worked.
#[test]
fn an_interruption_older_than_the_newest_thing_heard_is_ignored() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &turn_started_at(after(12)));

    let ignored = engine.apply_fact(
        &TranscriptFact::TurnInterrupted { at: after(10) },
        SESSION_ID,
    );

    assert_eq!(ignored, None);
    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.phase),
        Some(SessionPhase::Executing),
        "the turn running now is not the one that was stopped"
    );
}

/// The same guard must not touch the facts it was not written for. A call ending is named
/// by its identifier, so closing one that is already closed changes nothing whatever the
/// order — and its record is nearly always older than the last hook heard.
#[test]
fn a_call_ending_is_still_taken_when_it_is_older_than_the_last_hook() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));
    ingest(&mut engine, &turn_started_at(after(60)));
    ingest(&mut engine, &call_started("call-2"));

    let changed = engine.apply_fact(&call_returned("call-2", after(30)), SESSION_ID);

    assert_eq!(changed.as_ref().map(activity_ids), Some(vec![]));
}

// MARK: - What a session says about itself

/// Both numbers come out of one record the agent wrote, which is the whole reason a
/// percentage is allowed here. The rule kept for Claude — a count read from a transcript
/// never wears a percentage measured elsewhere — is about two measurements passing for
/// one, and two halves of a single record are not that.
#[test]
fn the_context_percentage_is_computed_from_one_records_two_numbers() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let described = engine.apply_signals(
        &TranscriptSignals {
            context_input_tokens: Some(124_247),
            context_window_tokens: Some(258_400),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    let telemetry = described.and_then(|row| row.context_telemetry);
    assert_eq!(
        telemetry.map(|telemetry| telemetry.total_input_tokens),
        Some(124_247)
    );
    let percentage = telemetry
        .and_then(|telemetry| telemetry.used_percentage)
        .unwrap_or(0.0);
    assert!((percentage - 48.08).abs() <= 0.01, "{percentage}");
}

/// A count with no window is still a count. It is the percentage that needs both.
#[test]
fn a_count_with_no_window_is_shown_without_a_percentage() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let described = engine.apply_signals(
        &TranscriptSignals {
            context_input_tokens: Some(26_142),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    let telemetry = described.and_then(|row| row.context_telemetry);
    assert_eq!(
        telemetry.map(|telemetry| telemetry.total_input_tokens),
        Some(26_142)
    );
    assert_eq!(
        telemetry.and_then(|telemetry| telemetry.used_percentage),
        None
    );
}

/// The count and the window are written at different moments of the same turn, so a
/// little over is a rounding of the truth. Going quiet exactly as the context fills would
/// lose the number at the moment it matters most.
#[test]
fn a_full_context_is_held_at_a_hundred_rather_than_passing_it() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let described = engine.apply_signals(
        &TranscriptSignals {
            context_input_tokens: Some(300_000),
            context_window_tokens: Some(258_400),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    assert_eq!(
        described
            .and_then(|row| row.context_telemetry)
            .and_then(|telemetry| telemetry.used_percentage),
        Some(100.0)
    );
}

/// One increment carries a turn's model and no counts, the next the other way round.
/// Neither may blank what the other found.
#[test]
fn a_signal_the_reading_is_silent_about_keeps_what_it_had() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.apply_signals(
        &TranscriptSignals {
            model_name: Some("gpt-5.6-terra".to_owned()),
            git_branch: Some("main".to_owned()),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    let later = engine.apply_signals(
        &TranscriptSignals {
            context_input_tokens: Some(26_142),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    assert_eq!(
        later.as_ref().and_then(|row| row.model_name.as_deref()),
        Some("gpt-5.6-terra")
    );
    assert_eq!(
        later.as_ref().and_then(|row| row.git_branch.as_deref()),
        Some("main")
    );
    assert_eq!(
        later
            .and_then(|row| row.context_telemetry)
            .map(|telemetry| telemetry.total_input_tokens),
        Some(26_142)
    );
    assert_eq!(
        engine.apply_signals(&TranscriptSignals::default(), SESSION_ID),
        None,
        "a reading that found nothing is not a change"
    );
}

/// Not one field here is a lifecycle fact, which is why this is a separate entry point
/// rather than another case of `apply_fact`.
#[test]
fn signals_move_neither_the_phase_nor_the_age() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let described = engine.apply_signals(
        &TranscriptSignals {
            model_name: Some("claude-opus-5".to_owned()),
            thread_kind: Some(SessionThreadKind::Subagent),
            ..TranscriptSignals::default()
        },
        SESSION_ID,
    );

    assert_eq!(
        described.as_ref().map(|row| row.phase),
        Some(SessionPhase::Executing)
    );
    assert_eq!(described.map(|row| row.last_observed_at), Some(start()));
}

#[test]
fn a_closed_session_takes_no_further_description() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.mark_session_closed(SESSION_ID, after(30));

    assert_eq!(
        engine.apply_signals(
            &TranscriptSignals {
                model_name: Some("m".to_owned()),
                ..TranscriptSignals::default()
            },
            SESSION_ID,
        ),
        None
    );
}

// MARK: - Being heard without saying anything

/// A turn spent thinking, or writing a long answer, calls nothing and delivers no hook
/// while its transcript grows the whole time. Without this the silence rule would call
/// that session silent while the reader was busy reading it.
#[test]
fn growth_with_no_fact_in_it_still_counts_as_having_heard_the_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    let unheard = engine.snapshot(SESSION_ID).expect("the session's row");
    assert!(silence::is_unexplained(
        unheard,
        start().after(silence::DEFAULT_UNEXPLAINED_AFTER),
        silence::DEFAULT_UNEXPLAINED_AFTER
    ));

    let heard = engine
        .mark_observed(after(100), SESSION_ID)
        .expect("the row that was heard");

    assert_eq!(heard.last_observed_at, after(100));
    assert!(!silence::is_unexplained(
        &heard,
        start().after(silence::DEFAULT_UNEXPLAINED_AFTER),
        silence::DEFAULT_UNEXPLAINED_AFTER
    ));
}

#[test]
fn hearing_something_older_than_what_is_already_known_changes_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started_at(after(60)));

    assert_eq!(engine.mark_observed(after(10), SESSION_ID), None);
    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.last_observed_at),
        Some(after(60))
    );
}

/// A transcript outlives the session that wrote it, and the retention clock counts from
/// the age. A closed row must not keep getting younger.
#[test]
fn a_closed_session_is_not_stirred_by_its_file_still_growing() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.mark_session_closed(SESSION_ID, after(30));

    assert_eq!(engine.mark_observed(after(90), SESSION_ID), None);
    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.last_observed_at),
        Some(after(30))
    );
}

// MARK: - The guards

/// The transcript keeps every ending forever, so a poll that starts reading a session
/// which has since been closed would replay its whole life back into a terminal state.
#[test]
fn a_fact_cannot_stir_a_closed_session() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));
    engine.mark_session_closed(SESSION_ID, after(30));

    assert_eq!(
        engine.apply_fact(
            &TranscriptFact::TurnInterrupted { at: after(40) },
            SESSION_ID
        ),
        None
    );
    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.phase),
        Some(SessionPhase::SessionClosed)
    );
}

/// A transcript record is dated by the transcript, and a poll reads it seconds later —
/// so the age a row shows must be the age of the newest thing heard, not of whichever
/// packet arrived last.
#[test]
fn a_late_fact_does_not_age_the_session_backwards() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));
    ingest(&mut engine, &turn_started_at(after(60)));

    engine.apply_fact(&call_returned("call-1", after(5)), SESSION_ID);

    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.last_observed_at),
        Some(after(60))
    );
}

/// Nearly every fact is one a hook already delivered. Reporting each of those as a change
/// would fill the debug log with agreement and hide the disagreements it exists to show.
#[test]
fn a_fact_the_hooks_already_delivered_is_not_reported_as_a_change() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &call_started("call-1"));
    ingest(&mut engine, &call_completed("call-1", after(4)));

    assert_eq!(
        engine.apply_fact(&call_returned("call-1", after(4)), SESSION_ID),
        None
    );
}

/// Reading the file is itself evidence the session is alive. A session whose hooks have
/// stopped but whose transcript is still being read is being watched, and the silence
/// rule must not be told otherwise.
#[test]
fn a_fact_that_changes_nothing_still_counts_as_having_heard_something() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    engine.apply_fact(&call_returned("unknown-call", after(45)), SESSION_ID);

    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.last_observed_at),
        Some(after(45))
    );
}

#[test]
fn a_fact_for_a_session_nobody_announced_is_dropped() {
    let mut engine = SessionStateEngine::new();

    assert_eq!(
        engine.apply_fact(
            &TranscriptFact::TurnInterrupted { at: start() },
            "claude:nobody"
        ),
        None
    );
    assert_eq!(engine.snapshots(), &BTreeMap::new());
}

// MARK: - Faults

#[test]
fn a_fault_is_recorded_without_touching_the_phase() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let faulted =
        engine.set_monitoring_fault(Some(MonitoringFault::TranscriptNotFound), SESSION_ID);

    assert_eq!(
        faulted.as_ref().and_then(|row| row.monitoring_fault),
        Some(MonitoringFault::TranscriptNotFound)
    );
    assert_eq!(faulted.map(|row| row.phase), Some(SessionPhase::Executing));
}

/// The reader only watches a session that claims to be working, so once the turn ends
/// nothing is left that could clear the fault. Left standing, a warning raised at 10:00
/// would sit on a finished row for the rest of its life, saying the session is working
/// beside a lamp that says it completed.
#[test]
fn a_fault_does_not_outlive_the_work_it_was_about() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.set_monitoring_fault(Some(MonitoringFault::UnexplainedSilence), SESSION_ID);

    ingest(&mut engine, &turn_completed(after(30)));

    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.phase),
        Some(SessionPhase::Completed)
    );
    assert_eq!(
        engine
            .snapshot(SESSION_ID)
            .and_then(|row| row.monitoring_fault),
        None
    );
}

/// The same rule for every other way out of a working phase, because each of them ends
/// the watching just as completely.
#[test]
fn every_way_out_of_work_clears_the_fault() {
    type Leave = fn(&mut SessionStateEngine, Moment);
    let ways_out_of_work: [(&str, Leave); 3] = [
        ("the session closed", |engine, at| {
            engine.mark_session_closed("claude:alpha", at);
        }),
        ("the connection was lost", |engine, at| {
            engine.mark_unwatched_sessions_disconnected(at, seconds(1), &BTreeSet::new());
        }),
        ("a person stopped the turn", |engine, at| {
            engine.apply_fact(&TranscriptFact::TurnInterrupted { at }, "claude:alpha");
        }),
    ];

    for (name, leave) in ways_out_of_work {
        let mut engine = SessionStateEngine::new();
        ingest(&mut engine, &turn_started());
        engine.set_monitoring_fault(Some(MonitoringFault::TranscriptNotFound), SESSION_ID);

        leave(&mut engine, after(30));

        assert_eq!(
            engine
                .snapshot(SESSION_ID)
                .and_then(|row| row.monitoring_fault),
            None,
            "{name} left a stale warning"
        );
    }
}

/// The mirror of the rule in the reducer. That one drops a fault once the phase leaves
/// work; this one refuses a fault that was still on its way when it did. The reader works
/// a poll behind, so a complaint computed while a turn ran can arrive after it ended — and
/// nothing would ever clear it, because a session at rest is not watched.
#[test]
fn a_fault_that_arrives_after_the_work_ended_is_refused() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &turn_completed(after(30)));

    assert_eq!(
        engine.set_monitoring_fault(Some(MonitoringFault::UnexplainedSilence), SESSION_ID),
        None
    );
    assert_eq!(
        engine
            .snapshot(SESSION_ID)
            .and_then(|row| row.monitoring_fault),
        None
    );
}

/// Recomputed on every tick, so an unchanged fault has to be silent — otherwise the
/// widget redraws and the debug log grows once per tick for as long as the fault lasts.
#[test]
fn an_unchanged_fault_reports_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.set_monitoring_fault(Some(MonitoringFault::TranscriptNotFound), SESSION_ID);

    assert_eq!(
        engine.set_monitoring_fault(Some(MonitoringFault::TranscriptNotFound), SESSION_ID),
        None
    );
    assert!(engine.set_monitoring_fault(None, SESSION_ID).is_some());
}

// MARK: - The call only the transcript sees

/// An advisor call reaches the widget through no other route: it runs on Anthropic's side,
/// so neither `PreToolUse` nor `PostToolUse` fires. The transcript opens it and closes it.
#[test]
fn an_advisor_call_opens_and_closes_through_the_transcript_alone() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());

    let opened = engine.apply_fact(&advisor_call_started(), SESSION_ID);
    assert_eq!(
        opened.as_ref().map(activity_kinds),
        Some(vec![ActivityKind::Advisor])
    );

    let closed = engine.apply_fact(&call_returned("advisor-1", after(95)), SESSION_ID);
    assert_eq!(closed.as_ref().map(activity_ids), Some(vec![]));
}

/// The closing record can be missed — a re-synchronised read skips whatever it jumped
/// over — and an advisor call left open would then claim the session was consulting an
/// advisor for the rest of its life. The end of the turn is what sweeps it: an advisor
/// call cannot outlive the turn that issued it.
#[test]
fn an_advisor_call_left_open_is_swept_by_the_end_of_the_turn() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    engine.apply_fact(&advisor_call_started(), SESSION_ID);

    let completed = ingest(&mut engine, &turn_completed(after(30)));

    assert_eq!(activity_ids(&completed), Vec::<&str>::new());
    assert_eq!(completed.phase, SessionPhase::Completed);
}

/// One poll reads every working session, and each fact is routed by the session it was
/// read for. Two agents consulting an advisor at the same moment is ordinary on this
/// machine, so a fact landing on the wrong row would be a lie about what the other one is
/// doing.
#[test]
fn an_advisor_call_lands_only_on_the_session_it_was_read_for() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    let mut beta = turn_started();
    beta.session_id = "beta".to_owned();
    ingest(&mut engine, &beta);

    engine.apply_fact(&advisor_call_started(), SESSION_ID);

    assert_eq!(
        engine.snapshot(SESSION_ID).map(activity_kinds),
        Some(vec![ActivityKind::Advisor])
    );
    assert_eq!(
        engine.snapshot("claude:beta").map(activity_kinds),
        Some(vec![])
    );
}

/// The transcript is read seconds late, so an advisor call arrives carrying a timestamp
/// older than the newest hook. The age must not follow it backwards: a row that jumped
/// back would read as quieter than the session really is, which is the one thing the
/// timer beside it exists to say honestly.
#[test]
fn an_advisor_call_read_late_does_not_age_the_session_backwards() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &turn_started());
    ingest(&mut engine, &turn_started_at(after(60)));

    engine.apply_fact(&advisor_call_started(), SESSION_ID);

    assert_eq!(
        engine.snapshot(SESSION_ID).map(|row| row.last_observed_at),
        Some(after(60))
    );
    assert_eq!(
        engine.snapshot(SESSION_ID).map(activity_kinds),
        Some(vec![ActivityKind::Advisor]),
        "the call is still real, only its clock is behind"
    );
}

// MARK: - What the file says the session is about

/// A session renames itself as its work moves on — one long session went through three
/// titles. The remembered copy is whatever it was when the app last ran, so after a
/// restart the file is the fresher of the two and wins.
#[test]
fn a_title_read_from_the_file_replaces_the_remembered_one() {
    let mut engine = SessionStateEngine::new();
    let mut described_before = turn_started();
    described_before.description = Some(SessionDescription {
        title: Some("what it used to be about".to_owned()),
        ..SessionDescription::default()
    });
    ingest(&mut engine, &described_before);

    let described = engine.apply_description(
        &SessionDescription {
            title: Some("what it is about now".to_owned()),
            ..SessionDescription::default()
        },
        SESSION_ID,
    );

    assert_eq!(
        described.and_then(|row| row.title).as_deref(),
        Some("what it is about now")
    );
}

/// Not a case of `TranscriptFactIngestionTests`: the Swift cases that merge two readings read
/// them out of a file. A later reading wins field by field, and a field it is silent about
/// keeps what it had.
#[test]
fn a_later_reading_of_the_signals_wins_only_where_it_says_something() {
    let older = TranscriptSignals {
        model_name: Some("older-model".to_owned()),
        reasoning_effort: Some("low".to_owned()),
        context_input_tokens: Some(1_000),
        context_window_tokens: Some(200_000),
        git_branch: Some("main".to_owned()),
        thread_kind: Some(SessionThreadKind::User),
        thread_nickname: Some("older".to_owned()),
    };
    let newer = TranscriptSignals {
        model_name: Some("newer-model".to_owned()),
        reasoning_effort: Some("high".to_owned()),
        context_input_tokens: Some(2_000),
        context_window_tokens: Some(400_000),
        git_branch: Some("feature".to_owned()),
        thread_kind: Some(SessionThreadKind::Subagent),
        thread_nickname: Some("newer".to_owned()),
    };
    let silent = TranscriptSignals::default();

    assert!(silent.is_empty());
    assert!(!older.is_empty());
    assert_eq!(older.merging(&silent), older);
    assert_eq!(silent.merging(&newer), newer);
    assert_eq!(older.merging(&newer), newer);
}

/// One line of a transcript carries a turn's model and no token count, the next the other way
/// round. Each field is answered for by the newest reading that names it.
#[test]
fn two_readings_that_each_say_half_are_merged_field_by_field() {
    let first = TranscriptSignals {
        model_name: Some("first-model".to_owned()),
        reasoning_effort: None,
        context_input_tokens: Some(1_000),
        context_window_tokens: None,
        git_branch: Some("main".to_owned()),
        thread_kind: None,
        thread_nickname: Some("first".to_owned()),
    };
    let second = TranscriptSignals {
        model_name: None,
        reasoning_effort: Some("high".to_owned()),
        context_input_tokens: Some(2_000),
        context_window_tokens: Some(400_000),
        git_branch: None,
        thread_kind: Some(SessionThreadKind::Subagent),
        thread_nickname: None,
    };

    let merged = TranscriptSignals {
        model_name: Some("first-model".to_owned()),
        reasoning_effort: Some("high".to_owned()),
        context_input_tokens: Some(2_000),
        context_window_tokens: Some(400_000),
        git_branch: Some("main".to_owned()),
        thread_kind: Some(SessionThreadKind::Subagent),
        thread_nickname: Some("first".to_owned()),
    };
    assert_eq!(first.merging(&second), merged);

    let mut read_line_by_line = first.clone();
    read_line_by_line.merge(second.clone());
    assert_eq!(read_line_by_line, merged);

    // The other way round only the field both name changes hands.
    assert_eq!(
        second.merging(&first),
        TranscriptSignals {
            context_input_tokens: Some(1_000),
            ..merged
        }
    );
}

// MARK: - A subagent launched in the background

fn launched_in_background(id: &str, at: Moment) -> TranscriptFact {
    TranscriptFact::CallStarted {
        activity_id: id.to_owned(),
        kind: ActivityKind::Subagent,
        at,
    }
}

/// A subagent's hook: its start, its end, or a call it makes.
fn from_subagent(kind: EventKind, at: Moment) -> EventEnvelope {
    let mut event = claude_event("alpha", kind, at);
    event.activity_id = Some("agent".to_owned());
    if kind == EventKind::ActivityStarted {
        event.activity_kind = Some(ActivityKind::Subagent);
        event.activity_outlives_turn = true;
    }
    event
}

fn open_in(engine: &SessionStateEngine) -> Vec<String> {
    engine
        .snapshot("claude:alpha")
        .into_iter()
        .flat_map(|row| row.activities.iter().map(|activity| activity.id.clone()))
        .collect()
}

/// The record of the launch and the subagent's own hook are a tenth of a second apart and come by
/// two ways, so either may be heard first. Measured on Claude Code 2.1.354.
#[test]
fn a_background_subagent_stays_after_an_interruption_whichever_is_heard_first() {
    for record_first in [false, true] {
        let mut engine = SessionStateEngine::new();
        ingest(
            &mut engine,
            &claude_event("alpha", EventKind::TurnStarted, start()),
        );
        let record = launched_in_background("agent", after(1));
        if record_first {
            assert_eq!(engine.apply_fact(&record, "claude:alpha"), None);
            assert!(open_in(&engine).is_empty(), "a record adds no subagent");
        }
        ingest(
            &mut engine,
            &from_subagent(EventKind::ActivityStarted, after(1)),
        );
        if !record_first {
            engine.apply_fact(&record, "claude:alpha");
        }
        engine.apply_fact(
            &TranscriptFact::TurnInterrupted { at: after(5) },
            "claude:alpha",
        );
        assert_eq!(open_in(&engine), ["agent"], "record first: {record_first}");

        ingest(
            &mut engine,
            &from_subagent(EventKind::ActivityCompleted, after(9)),
        );
        assert!(open_in(&engine).is_empty());
    }
}

/// A record read after the subagent has ended must not bring it back.
#[test]
fn a_launch_read_after_the_subagents_end_adds_nothing() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::TurnStarted, start()),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityStarted, after(1)),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityCompleted, after(2)),
    );
    engine.apply_fact(&launched_in_background("agent", after(1)), "claude:alpha");
    assert!(open_in(&engine).is_empty());
}

/// A background subagent goes on after Esc, so its next hook can be heard before the marker is
/// read. It answers nothing: only the session's own word makes the interruption old.
#[test]
fn a_subagent_heard_after_the_interruption_does_not_outdate_it() {
    let phase_after = |last: EventEnvelope| {
        let mut engine = SessionStateEngine::new();
        ingest(
            &mut engine,
            &claude_event("alpha", EventKind::TurnStarted, start()),
        );
        ingest(
            &mut engine,
            &from_subagent(EventKind::ActivityStarted, after(1)),
        );
        for second in [7, 8] {
            let mut call = claude_event("alpha", EventKind::ActivityStarted, after(second));
            call.activity_id = Some(format!("call-{second}"));
            call.agent_id = Some("agent".to_owned());
            ingest(&mut engine, &call);
        }
        ingest(&mut engine, &last);
        engine.apply_fact(
            &TranscriptFact::TurnInterrupted { at: after(5) },
            "claude:alpha",
        );
        engine.snapshot("claude:alpha").map(|row| row.phase)
    };

    assert_eq!(
        phase_after(from_subagent(EventKind::ActivityCompleted, after(9))),
        Some(SessionPhase::Idle)
    );
    assert_eq!(
        phase_after(claude_event("alpha", EventKind::TurnStarted, after(9))),
        Some(SessionPhase::Executing),
        "the person has already asked for something else"
    );
}

/// The question of a background subagent, asked after Esc and heard before its marker is read,
/// stays: the subagent stands still at it, and nothing would ask it again. The turn's own does
/// not.
#[test]
fn an_interruption_leaves_a_background_subagents_question_open() {
    let asked_by = |agent: Option<&str>| {
        let mut engine = SessionStateEngine::new();
        ingest(
            &mut engine,
            &claude_event("alpha", EventKind::TurnStarted, start()),
        );
        ingest(
            &mut engine,
            &from_subagent(EventKind::ActivityStarted, after(1)),
        );
        engine.apply_fact(&launched_in_background("agent", after(1)), "claude:alpha");
        // A call of the turn itself, which only an interruption that was applied takes away.
        let mut call = claude_event("alpha", EventKind::ActivityStarted, after(2));
        call.activity_id = Some("own-call".to_owned());
        ingest(&mut engine, &call);
        let second = if agent.is_some() { 6 } else { 4 };
        let mut question = claude_event("alpha", EventKind::UserInputRequired, after(second));
        question.agent_id = agent.map(str::to_owned);
        ingest(&mut engine, &question);
        engine.apply_fact(
            &TranscriptFact::TurnInterrupted { at: after(5) },
            "claude:alpha",
        );
        assert_eq!(open_in(&engine), ["agent"]);
        engine
            .snapshot("claude:alpha")
            .map(|row| (row.phase, row.last_observed_at))
    };

    assert_eq!(
        asked_by(Some("agent")),
        Some((SessionPhase::WaitingForUser, after(6)))
    );
    assert_eq!(asked_by(None), Some((SessionPhase::Idle, after(5))));
}

/// The session's own word between two of a subagent's calls makes the interruption old, though
/// the newest thing heard is the subagent's.
#[test]
fn a_prompt_between_a_subagents_calls_outdates_the_interruption() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::TurnStarted, start()),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityStarted, after(1)),
    );
    engine.apply_fact(&launched_in_background("agent", after(1)), "claude:alpha");
    let call = |second: u64| {
        let mut call = claude_event("alpha", EventKind::ActivityStarted, after(second));
        call.activity_id = Some(format!("call-{second}"));
        call.agent_id = Some("agent".to_owned());
        call
    };
    ingest(&mut engine, &call(4));
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::TurnStarted, after(6)),
    );
    ingest(&mut engine, &call(7));
    engine.apply_fact(
        &TranscriptFact::TurnInterrupted { at: after(5) },
        "claude:alpha",
    );
    assert_eq!(
        engine.snapshot("claude:alpha").map(|row| row.phase),
        Some(SessionPhase::Executing)
    );
}

/// A stopped subagent sends no hook, so the task notification is its only end: it takes the calls
/// it made and the question it stood at.
#[test]
fn a_stopped_background_subagent_leaves_with_its_calls_and_its_question() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::TurnStarted, start()),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityStarted, after(1)),
    );
    let mut call = claude_event("alpha", EventKind::ActivityStarted, after(2));
    call.activity_id = Some("call".to_owned());
    call.agent_id = Some("agent".to_owned());
    ingest(&mut engine, &call);
    let mut question = claude_event("alpha", EventKind::UserInputRequired, after(3));
    question.agent_id = Some("agent".to_owned());
    ingest(&mut engine, &question);

    engine.apply_fact(
        &TranscriptFact::WorkEnded {
            activity_id: "agent".to_owned(),
            at: after(9),
        },
        "claude:alpha",
    );
    assert!(open_in(&engine).is_empty());
    assert_eq!(
        engine.snapshot("claude:alpha").map(|row| row.phase),
        Some(SessionPhase::Executing)
    );
}

/// A subagent sent a message starts again under its own identifier, and the end of its first run
/// may be read only then. Measured on Claude Code 2.1.354.
#[test]
fn the_end_of_a_subagents_first_run_leaves_its_second_alone() {
    let mut engine = SessionStateEngine::new();
    ingest(
        &mut engine,
        &claude_event("alpha", EventKind::TurnStarted, start()),
    );
    let ended = |second| TranscriptFact::WorkEnded {
        activity_id: "agent".to_owned(),
        at: after(second),
    };
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityStarted, after(1)),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityCompleted, after(3)),
    );
    ingest(
        &mut engine,
        &from_subagent(EventKind::ActivityStarted, after(5)),
    );
    engine.apply_fact(&ended(3), "claude:alpha");
    assert_eq!(open_in(&engine), ["agent"]);
    engine.apply_fact(&ended(9), "claude:alpha");
    assert!(open_in(&engine).is_empty());
}

/// The end of a turn the provider refused, which no hook reports. Like an interruption it is read
/// late, so one from before the newest word is of an earlier turn.
#[test]
fn a_turn_refused_in_the_transcript_stops_the_row_unless_a_newer_turn_began() {
    for (fact, phase) in [
        (
            TranscriptFact::TurnRateLimited { at: after(3) },
            SessionPhase::RateLimited,
        ),
        (
            TranscriptFact::TurnFailed { at: after(3) },
            SessionPhase::Failed,
        ),
    ] {
        let mut engine = SessionStateEngine::new();
        ingest(&mut engine, &turn_started());
        let stopped = engine.apply_fact(&fact, SESSION_ID).expect("a change");
        assert_eq!(stopped.phase, phase);

        ingest(&mut engine, &turn_started_at(after(5)));
        assert!(engine.apply_fact(&fact, SESSION_ID).is_none());
        let row = engine.snapshot(SESSION_ID).expect("the row");
        assert_eq!(row.phase, SessionPhase::Executing);
    }
}
