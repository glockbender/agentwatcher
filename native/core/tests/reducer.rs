//! What one event does to one session.
//!
//! The Swift copy of the reducer is gone, and so are its cases: those of `SessionReducerTests`
//! and the ones in `RateLimitTests`, `SessionOrderingTests` and `ClosedTerminalTests` that
//! called it directly live on here under their names. The cases at the end never had a Swift
//! counterpart: they hold what the Swift tests reach only through the engine.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::{
    ActivityKind, AgentSource, AwaitedDialog, BackgroundWorkKind, Moment, MonitoringFault,
    SessionActivity, SessionEvent, SessionMode, SessionPhase, SessionSnapshot,
    UserInputRequestKind, reduce,
};
use support::{
    background_shell, call_of, claude_session, moment, seconds, session, shell, subagent,
};

fn start() -> Moment {
    moment(1_000)
}

/// `count` seconds after the start.
fn later(count: u64) -> Moment {
    start().after(seconds(count))
}

fn snapshot(mode: SessionMode, phase: SessionPhase) -> SessionSnapshot {
    session(AgentSource::Codex, mode, phase, start().before(seconds(1)))
}

fn in_phase(phase: SessionPhase) -> SessionSnapshot {
    snapshot(SessionMode::Unknown, phase)
}

fn activity(id: &str) -> SessionActivity {
    shell(id, start())
}

fn dialog(agent: Option<&str>, call: Option<&str>, kind: UserInputRequestKind) -> AwaitedDialog {
    AwaitedDialog {
        agent_id: agent.map(str::to_owned),
        activity_id: call.map(str::to_owned),
        kind: Some(kind),
    }
}

fn ids(session: &SessionSnapshot) -> Vec<&str> {
    session
        .activities
        .iter()
        .map(|activity| activity.id.as_str())
        .collect()
}

fn turn_started(mode: SessionMode, at: Moment) -> SessionEvent {
    SessionEvent::TurnStarted { mode, at }
}

fn turn_completed(at: Moment) -> SessionEvent {
    SessionEvent::TurnCompleted { at }
}

fn started(activity: SessionActivity, at: Moment) -> SessionEvent {
    SessionEvent::ActivityStarted { activity, at }
}

fn completed(id: &str, at: Moment) -> SessionEvent {
    SessionEvent::ActivityCompleted {
        id: id.to_owned(),
        at,
    }
}

fn asked(
    reason: UserInputRequestKind,
    call: Option<&str>,
    agent: Option<&str>,
    at: Moment,
) -> SessionEvent {
    SessionEvent::UserInputRequired {
        reason,
        activity_id: call.map(str::to_owned),
        agent_id: agent.map(str::to_owned),
        at,
    }
}

// MARK: - The cases of the former SessionReducerTests

#[test]
fn turn_starts_in_planning_phase_when_plan_mode_is_reported() {
    let result = reduce(
        in_phase(SessionPhase::Idle),
        turn_started(SessionMode::Plan, start()),
    );

    assert_eq!(result.mode, SessionMode::Plan);
    assert_eq!(result.phase, SessionPhase::Planning);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn turn_starts_in_executing_phase_and_clears_attention_when_standard_mode_is_reported() {
    let result = reduce(
        in_phase(SessionPhase::Idle),
        turn_started(SessionMode::Standard, start()),
    );

    assert_eq!(result.mode, SessionMode::Standard);
    assert_eq!(result.phase, SessionPhase::Executing);
    assert_eq!(result.last_observed_at, start());
}

/// The end of a turn is not delivered for every turn — an interrupted one reports nothing —
/// so the next prompt has to do the sweep instead.
#[test]
fn a_new_prompt_drops_calls_left_over_from_the_turn_before() {
    let mut previous = snapshot(SessionMode::Standard, SessionPhase::Executing);
    previous.activities = vec![activity("never-answered")];

    let result = reduce(previous, turn_started(SessionMode::Standard, start()));

    assert_eq!(result.activities, []);
    assert_eq!(result.phase, SessionPhase::Executing);
}

/// The one exception, and the reason the sweep does not clear the list: a subagent spawned by
/// the previous turn is still working, and the parent being given a new prompt says nothing
/// about it.
#[test]
fn a_new_prompt_keeps_a_subagent_that_is_still_working() {
    let mut previous = snapshot(SessionMode::Standard, SessionPhase::WaitingForChildren);
    previous.activities = vec![activity("never-answered"), subagent("child", start())];

    let result = reduce(previous, turn_started(SessionMode::Standard, start()));

    assert_eq!(ids(&result), ["child"]);
}

#[test]
fn mode_change_updates_an_active_phase() {
    let result = reduce(
        snapshot(SessionMode::Standard, SessionPhase::Executing),
        SessionEvent::ModeChanged {
            mode: SessionMode::Plan,
            at: later(1),
        },
    );

    assert_eq!(result.mode, SessionMode::Plan);
    assert_eq!(result.phase, SessionPhase::Planning);
    assert_eq!(result.last_observed_at, later(1));
}

#[test]
fn mode_change_returns_planning_session_to_execution() {
    let result = reduce(
        snapshot(SessionMode::Plan, SessionPhase::Planning),
        SessionEvent::ModeChanged {
            mode: SessionMode::Standard,
            at: start(),
        },
    );

    assert_eq!(result.mode, SessionMode::Standard);
    assert_eq!(result.phase, SessionPhase::Executing);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn mode_change_does_not_hide_a_user_input_request() {
    let result = reduce(
        snapshot(SessionMode::Standard, SessionPhase::WaitingForUser),
        SessionEvent::ModeChanged {
            mode: SessionMode::Plan,
            at: start(),
        },
    );

    assert_eq!(result.mode, SessionMode::Plan);
    assert_eq!(result.phase, SessionPhase::WaitingForUser);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn starting_activity_uses_current_mode_and_replaces_matching_activity() {
    // Same identifier, different kind: the assertion below then shows the entry really was
    // replaced rather than merely still being there.
    let replacement = SessionActivity::new("shell-1", ActivityKind::Tool, start());

    for (mode, expected_phase) in [
        (SessionMode::Standard, SessionPhase::Executing),
        (SessionMode::Plan, SessionPhase::Planning),
    ] {
        let mut initial = snapshot(mode, SessionPhase::Idle);
        initial.activities = vec![activity("shell-1")];

        let result = reduce(initial, started(replacement.clone(), start()));

        assert_eq!(result.phase, expected_phase);
        assert_eq!(result.activities, std::slice::from_ref(&replacement));
        assert_eq!(result.last_observed_at, start());
    }
}

#[test]
fn stop_keeps_only_the_calls_that_outlive_their_turn() {
    let shell = activity("shell-1");
    let subagent = SessionActivity {
        parent_id: Some("main".to_owned()),
        ..subagent("agent-1", start())
    };

    let mut result = reduce(
        in_phase(SessionPhase::Idle),
        turn_started(SessionMode::Standard, start()),
    );
    result = reduce(result, started(shell.clone(), start()));
    result = reduce(result, started(subagent.clone(), start()));

    assert_eq!(result.phase, SessionPhase::Executing);
    assert_eq!(result.activities, [shell, subagent.clone()]);

    let result = reduce(result, turn_completed(start()));

    // The shell cannot still be running — its turn is over — so it goes, and only the
    // subagent keeps the session waiting.
    assert_eq!(result.phase, SessionPhase::WaitingForChildren);
    assert_eq!(result.activities, [subagent]);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn completing_the_last_child_finishes_the_session() {
    let mut initial = in_phase(SessionPhase::WaitingForChildren);
    initial.activities = vec![activity("shell-1")];

    let result = reduce(initial, completed("shell-1", later(1)));

    assert_eq!(result.phase, SessionPhase::Completed);
    assert_eq!(result.activities, []);
    assert_eq!(result.last_observed_at, later(1));
}

/// The mode does not change the answer: a turn that has ended has ended.
#[test]
fn completing_the_last_child_finishes_a_plan_session_too() {
    let mut initial = snapshot(SessionMode::Plan, SessionPhase::WaitingForChildren);
    initial.activities = vec![activity("shell-1")];

    let result = reduce(initial, completed("shell-1", start()));

    assert_eq!(result.phase, SessionPhase::Completed);
    assert_eq!(result.activities, []);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn completing_one_of_several_children_keeps_waiting() {
    let mut initial = in_phase(SessionPhase::WaitingForChildren);
    initial.activities = vec![activity("shell-1"), activity("shell-2")];

    let result = reduce(initial, completed("shell-1", start()));

    assert_eq!(result.phase, SessionPhase::WaitingForChildren);
    assert_eq!(result.activities, [activity("shell-2")]);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn completing_activity_while_executing_does_not_change_phase() {
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![activity("shell-1")];

    let result = reduce(initial, completed("shell-1", start()));

    assert_eq!(result.phase, SessionPhase::Executing);
    assert_eq!(result.activities, []);
    assert_eq!(result.last_observed_at, start());
}

/// A refused or interrupted call never reports its own ending, so before this the session
/// stayed waiting for children forever and showed subagents it never had. The end of the
/// turn is what releases it.
#[test]
fn stop_clears_a_call_whose_ending_never_arrived() {
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![SessionActivity::new(
        "tool-1",
        ActivityKind::Subagent,
        start(),
    )];

    let result = reduce(initial, turn_completed(start()));

    assert_eq!(result.phase, SessionPhase::Completed);
    assert_eq!(result.activities, []);
}

#[test]
fn user_input_request_raises_attention() {
    let result = reduce(
        in_phase(SessionPhase::Idle),
        asked(UserInputRequestKind::Approval, None, None, start()),
    );

    assert_eq!(result.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        result.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn turn_completion_waits_for_background_activities() {
    let background = SessionActivity {
        outlives_turn: true,
        ..SessionActivity::new("background-1", ActivityKind::BackgroundTask, start())
    };
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![background.clone()];

    let result = reduce(initial, turn_completed(later(1)));

    assert_eq!(result.phase, SessionPhase::WaitingForChildren);
    assert_eq!(result.activities, [background]);
    assert_eq!(result.last_observed_at, later(1));
}

/// A new call starting is the main exit from a wait: the agent being asked is paused, so it
/// issues nothing new until it is answered. This is the main thread's own dialog — the case
/// Codex also has, since its hooks name no agent.
///
/// The awaited call is set to the value a real permission request would have recorded, so the
/// test would fail if the completion guard were ever extended to cover starts as well.
#[test]
fn starting_activity_resumes_after_permission_request() {
    let mut waiting = in_phase(SessionPhase::WaitingForUser);
    waiting.set_awaited_dialogs(vec![dialog(
        None,
        Some("bash-1"),
        UserInputRequestKind::Approval,
    )]);

    let result = reduce(waiting, started(activity("shell-1"), start()));

    assert_eq!(result.phase, SessionPhase::Executing);
    assert_eq!(result.user_input_request_kind(), None);
    assert!(!result.is_awaiting_answer());
}

/// The signal this widget exists to deliver. A parallel tool finishing says nothing about a
/// dialog still on screen, and treating it as an answer put the session back to working with
/// the question unanswered.
#[test]
fn an_unrelated_tool_finishing_leaves_the_session_waiting() {
    let mut waiting = claude_session(SessionPhase::Executing, start());
    waiting = reduce(
        waiting,
        started(
            SessionActivity::new("asked", ActivityKind::Tool, start()),
            start(),
        ),
    );
    waiting = reduce(
        waiting,
        asked(
            UserInputRequestKind::Selection,
            Some("asked"),
            None,
            start(),
        ),
    );

    let unrelated = reduce(waiting, completed("some-other-bash-call", later(1)));

    assert_eq!(unrelated.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        unrelated.user_input_request_kind(),
        Some(UserInputRequestKind::Selection)
    );

    let answered = reduce(unrelated, completed("asked", later(2)));

    assert_eq!(
        answered.phase,
        SessionPhase::Executing,
        "the awaited call finished, so the wait is over"
    );
    assert!(!answered.is_awaiting_answer());
}

/// The stranding this guards against: the app misses one completion — hooks are fail-open, so
/// a missed event is a designed-for condition — and without an exit the session sat at an
/// urgent lamp forever, with nothing to sweep it.
#[test]
fn a_wait_still_ends_when_the_awaited_completion_never_arrives() {
    let mut waiting = claude_session(SessionPhase::WaitingForUser, start());
    waiting.set_awaited_dialogs(vec![dialog(
        None,
        Some("never-completes"),
        UserInputRequestKind::Approval,
    )]);
    waiting.activities = vec![activity("never-completes")];

    let next = reduce(
        waiting,
        started(
            SessionActivity::new("the-next-call", ActivityKind::Tool, start()),
            later(1),
        ),
    );

    assert_eq!(
        next.phase,
        SessionPhase::Executing,
        "a new call can only have been issued after an answer"
    );
    assert!(!next.is_awaiting_answer());
}

/// A turn ending is the other exit, for a wait that was answered with nothing to run.
#[test]
fn a_turn_ending_clears_a_wait_and_its_awaited_call() {
    let mut waiting = in_phase(SessionPhase::WaitingForUser);
    waiting.set_awaited_dialogs(vec![dialog(
        None,
        Some("bash-1"),
        UserInputRequestKind::Approval,
    )]);

    let next = reduce(waiting, turn_completed(start()));

    assert_eq!(next.phase, SessionPhase::Completed);
    assert!(!next.is_awaiting_answer());
}

/// A permission request names no tool of its own, so the call it follows is the one being
/// waited on.
#[test]
fn a_permission_request_waits_on_the_call_it_followed() {
    let session = reduce(
        claude_session(SessionPhase::Executing, start()),
        started(activity("bash-1"), start()),
    );

    let asked = reduce(
        session,
        asked(UserInputRequestKind::Approval, None, None, start()),
    );

    assert_eq!(
        asked.unanswered_dialogs()[0].activity_id.as_deref(),
        Some("bash-1")
    );
}

/// Claude Code reports its own question twice, the second time as a permission request that
/// names no call. Tied to the last call instead, the question was taken for answered as soon
/// as the end of the command before it was read.
#[test]
fn a_question_reported_again_without_its_call_keeps_waiting_for_its_own_answer() {
    for agent in [None, Some("reviewer")] {
        let mut command = activity("command");
        command.parent_id = agent.map(str::to_owned);
        let mut session = reduce(
            claude_session(SessionPhase::Executing, start()),
            started(command, start()),
        );
        session = reduce(
            session,
            asked(
                UserInputRequestKind::Selection,
                Some("question"),
                agent,
                later(1),
            ),
        );
        session = reduce(
            session,
            asked(UserInputRequestKind::Selection, None, agent, later(1)),
        );
        session = reduce(session, completed("command", later(3)));

        assert_eq!(session.phase, SessionPhase::WaitingForUser, "{agent:?}");
        assert_eq!(
            session.unanswered_dialogs(),
            [dialog(
                agent,
                Some("question"),
                UserInputRequestKind::Selection
            )],
        );

        let answered = reduce(session, completed("question", later(4)));

        assert_eq!(answered.phase, SessionPhase::Executing, "{agent:?}");
        assert!(!answered.is_awaiting_answer(), "{agent:?}");
    }
}

/// A permission request for some other call is a dialog of its own, not the question restated.
#[test]
fn a_permission_request_after_a_question_replaces_it() {
    let mut session = reduce(
        claude_session(SessionPhase::Executing, start()),
        started(activity("command"), start()),
    );
    session = reduce(
        session,
        asked(
            UserInputRequestKind::Selection,
            Some("question"),
            None,
            later(1),
        ),
    );
    session = reduce(
        session,
        asked(UserInputRequestKind::Approval, None, None, later(2)),
    );

    assert_eq!(
        session.unanswered_dialogs(),
        [dialog(
            None,
            Some("command"),
            UserInputRequestKind::Approval
        )]
    );
}

/// Another agent's question is no reason to pass over a permission request, and neither is a
/// permission request from before.
#[test]
fn a_permission_request_beside_somebody_elses_question_is_a_dialog_of_its_own() {
    let mut session = reduce(
        claude_session(SessionPhase::Executing, start()),
        asked(
            UserInputRequestKind::Selection,
            Some("question"),
            Some("reviewer"),
            start(),
        ),
    );
    session = reduce(session, started(activity("first"), later(1)));
    session = reduce(
        session,
        asked(UserInputRequestKind::Approval, None, None, later(1)),
    );
    session = reduce(session, started(activity("second"), later(2)));
    session = reduce(
        session,
        asked(UserInputRequestKind::Approval, None, None, later(2)),
    );

    assert_eq!(
        session.unanswered_dialogs(),
        [
            dialog(
                Some("reviewer"),
                Some("question"),
                UserInputRequestKind::Selection
            ),
            dialog(None, Some("second"), UserInputRequestKind::Approval),
        ]
    );
}

/// The two exits that speak for the session rather than for one agent, and so the only ones
/// that may end every dialog at once: the session's own record saying nothing is being asked
/// of anybody (ADR-0010), and a person stopping the turn.
#[test]
fn the_session_wide_exits_end_every_dialog_at_once() {
    let mut waiting = in_phase(SessionPhase::WaitingForUser);
    waiting.set_awaited_dialogs(vec![
        dialog(
            Some("reviewer-a"),
            Some("a-bash"),
            UserInputRequestKind::Approval,
        ),
        dialog(
            Some("reviewer-b"),
            Some("b-bash"),
            UserInputRequestKind::Selection,
        ),
    ]);

    for event in [
        SessionEvent::UserInputResolved { at: start() },
        SessionEvent::TurnInterrupted { at: start() },
    ] {
        let next = reduce(waiting.clone(), event.clone());

        assert!(!next.is_awaiting_answer(), "{event:?}");
        assert_ne!(next.phase, SessionPhase::WaitingForUser, "{event:?}");
        assert_eq!(next.user_input_request_kind(), None, "{event:?}");
    }
}

/// A question the agent asks records its own call, so the completion that answers it is that
/// same call. Set here rather than left empty, or the test would exercise the fallback
/// instead of the path the normalizer actually produces.
#[test]
fn tool_completion_resumes_after_an_ask_user_question() {
    let mut waiting = in_phase(SessionPhase::WaitingForUser);
    waiting.set_awaited_dialogs(vec![dialog(
        None,
        Some("id_question"),
        UserInputRequestKind::Selection,
    )]);

    let result = reduce(waiting, completed("id_question", start()));

    assert_eq!(result.phase, SessionPhase::Executing);
    assert!(!result.is_awaiting_answer());
}

#[test]
fn failure_raises_error_attention() {
    let result = reduce(
        in_phase(SessionPhase::Idle),
        SessionEvent::Failed { at: start() },
    );

    assert_eq!(result.phase, SessionPhase::Failed);
    assert_eq!(result.last_observed_at, start());
}

/// The turn is over, and nothing reads the end of its calls later: a row that says it failed
/// does not go on counting them. What was sent to the background goes on.
#[test]
fn failure_ends_the_calls_of_the_turn_and_keeps_work_in_the_background() {
    let background = SessionActivity {
        outlives_turn: true,
        ..SessionActivity::new("background-1", ActivityKind::BackgroundTask, start())
    };
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![activity("shell-1"), background.clone()];

    let result = reduce(initial, SessionEvent::Failed { at: start() });

    assert_eq!(result.activities, [background]);
}

#[test]
fn disconnect_marks_session_without_discarding_activities() {
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![activity("shell-1")];

    let result = reduce(initial, SessionEvent::Disconnected { at: start() });

    assert_eq!(result.phase, SessionPhase::Disconnected);
    assert_eq!(result.activities, [activity("shell-1")]);
    assert_eq!(result.last_observed_at, start());
}

#[test]
fn session_close_clears_activities_and_does_not_pretend_the_turn_completed() {
    let mut initial = in_phase(SessionPhase::Executing);
    initial.activities = vec![activity("shell-1")];

    let result = reduce(initial, SessionEvent::SessionClosed { at: start() });

    assert_eq!(result.phase, SessionPhase::SessionClosed);
    assert_eq!(result.activities, []);
    assert_eq!(result.last_observed_at, start());
}

// MARK: - Facts that only the transcript reports

/// The case a completion deliberately does not handle. A background command is answered with
/// a handle while it runs on, so its own call returning must not close it — but the agent's
/// notice that the work itself is over must.
#[test]
fn work_ended_closes_background_work_that_its_own_call_cannot() {
    let mut session = in_phase(SessionPhase::Executing);
    session.activities = vec![background_shell("detached", start())];

    let after_its_call = reduce(session, completed("detached", start()));
    assert_eq!(
        ids(&after_its_call),
        ["detached"],
        "the call handed back a handle; the command is still running"
    );

    let after_the_work = reduce(
        after_its_call,
        SessionEvent::WorkEnded {
            id: "detached".to_owned(),
            at: start(),
        },
    );
    assert!(
        after_the_work.activities.is_empty(),
        "the agent reported the work itself ended"
    );
}

/// An interrupted turn delivers no hook at all. Until the transcript was read, such a session
/// went on claiming to be working with no event that could stop it.
#[test]
fn an_interrupted_turn_goes_to_rest_rather_than_claiming_completion() {
    let mut session = claude_session(SessionPhase::Executing, start().before(seconds(1)));
    session.activities = vec![activity("shell"), subagent("agent", start())];

    let result = reduce(session, SessionEvent::TurnInterrupted { at: start() });

    assert_eq!(
        result.phase,
        SessionPhase::Idle,
        "nothing completed, so completed would state the opposite"
    );
    assert!(
        result.activities.is_empty(),
        "the interruption is aimed at the turn, subagent included"
    );
    assert_eq!(result.last_observed_at, start());
}

/// Esc stops the turn and not what the turn had sent to the background: the command goes on, and
/// its end is reported later. Measured on Claude Code 2.1.354.
#[test]
fn an_interruption_leaves_background_work_running() {
    let mut session = claude_session(SessionPhase::Executing, start().before(seconds(1)));
    session.activities = vec![
        activity("foreground"),
        background_shell("background", start()),
        subagent("agent", start()),
    ];

    let result = reduce(session, SessionEvent::TurnInterrupted { at: start() });

    assert_eq!(ids(&result), ["background"]);
    assert_eq!(result.phase, SessionPhase::Idle);
    let ended = reduce(
        result,
        SessionEvent::WorkEnded {
            id: "background".to_owned(),
            at: later(1),
        },
    );
    assert_eq!(ids(&ended), [""; 0]);
    assert_eq!(ended.phase, SessionPhase::Idle);
}

/// A subagent launched in the background goes on after Esc with the calls it made, while one the
/// turn waited for stops and no hook says so. The next prompt leaves it working, and its own stop
/// ends it. Measured on Claude Code 2.1.354.
#[test]
fn an_interruption_leaves_a_background_subagent_and_its_calls() {
    let launched = |id: &str, in_background| SessionActivity {
        outlives_its_call: in_background,
        ..subagent(id, start())
    };
    let call_of = |id: &str, parent: &str| SessionActivity {
        parent_id: Some(parent.to_owned()),
        ..activity(id)
    };
    let mut session = claude_session(SessionPhase::Executing, start().before(seconds(1)));
    session.activities = vec![
        launched("background", true),
        call_of("call-of-background", "background"),
        launched("awaited", false),
        call_of("call-of-awaited", "awaited"),
    ];

    let stopped = reduce(session, SessionEvent::TurnInterrupted { at: start() });
    assert_eq!(ids(&stopped), ["background", "call-of-background"]);
    assert_eq!(stopped.phase, SessionPhase::Idle);

    let prompted = reduce(
        stopped.clone(),
        turn_started(SessionMode::Standard, later(1)),
    );
    assert_eq!(ids(&prompted), ["background"]);
    assert_eq!(
        ids(&reduce(stopped, completed("background", later(1)))),
        [""; 0]
    );
}

/// A Codex subagent is a thread of its own: Esc stops the turn that launched it and not the
/// subagent, whose own stop is reported later. Measured on Codex 0.180.0-alpha.5.
#[test]
fn an_interruption_leaves_a_codex_subagent_and_its_calls() {
    let mut session = in_phase(SessionPhase::Executing);
    session.activities = vec![
        activity("of-the-turn"),
        subagent("agent", start()),
        call_of("agent", "of-the-agent", start()),
    ];

    let stopped = reduce(session, SessionEvent::TurnInterrupted { at: start() });
    assert_eq!(ids(&stopped), ["agent", "of-the-agent"]);
    assert_eq!(stopped.phase, SessionPhase::Idle);

    let ended = reduce(stopped, completed("agent", later(1)));
    assert_eq!(ids(&ended), [""; 0]);
    assert_eq!(ended.phase, SessionPhase::Idle);
}

/// An answer to a subagent starts no turn: the row goes back to what the finished or stopped
/// turn had left it at, whether the dialog came after that end or before it. Such a row went on
/// claiming to work with nothing to end it. Seen in a recording of Codex 0.180.0-alpha.5.
#[test]
fn an_answered_subagent_does_not_restart_a_turn_that_is_over() {
    let asks = || SessionEvent::UserInputRequired {
        reason: UserInputRequestKind::Approval,
        activity_id: None,
        agent_id: Some("agent".to_owned()),
        at: later(1),
    };
    let working = || {
        let mut session = in_phase(SessionPhase::Executing);
        session.worked_once = Some(true);
        session.activities = vec![subagent("agent", start())];
        session
    };
    let stop = || SessionEvent::TurnInterrupted { at: later(1) };
    let gone = || SessionEvent::WorkEnded {
        id: "agent".to_owned(),
        at: later(2),
    };
    let goes_on = || started(call_of("agent", "next", later(2)), later(2));

    for (first, second, after_its_end, after_an_answer) in [
        (
            turn_completed(later(1)),
            asks(),
            SessionPhase::Completed,
            SessionPhase::WaitingForChildren,
        ),
        (
            asks(),
            turn_completed(later(1)),
            SessionPhase::Completed,
            SessionPhase::WaitingForChildren,
        ),
        (stop(), asks(), SessionPhase::Idle, SessionPhase::Idle),
        (asks(), stop(), SessionPhase::Idle, SessionPhase::Idle),
    ] {
        let asked = reduce(reduce(working(), first), second);
        assert_eq!(asked.phase, SessionPhase::WaitingForUser);
        assert_eq!(reduce(asked.clone(), gone()).phase, after_its_end);
        assert_eq!(reduce(asked.clone(), goes_on()).phase, after_an_answer);

        let prompted = reduce(asked, turn_started(SessionMode::Standard, later(2)));
        assert_eq!(prompted.phase, SessionPhase::WaitingForUser);
        assert_eq!(
            reduce(prompted, gone()).phase,
            SessionPhase::Executing,
            "a prompt is a turn of its own"
        );
    }

    let asked = reduce(working(), asks());
    assert_eq!(
        reduce(asked, gone()).phase,
        SessionPhase::Executing,
        "the turn goes on beside its subagent"
    );
}

/// Nothing that is asked for reports the end of a subagent's call, so its own end is the last
/// chance to drop one: left behind, it held the session waiting for a child that had stopped.
#[test]
fn a_subagent_takes_its_calls_with_it() {
    let mut session = in_phase(SessionPhase::WaitingForChildren);
    session.activities = vec![
        subagent("agent", start()),
        SessionActivity {
            parent_id: Some("agent".to_owned()),
            ..activity("its-call")
        },
    ];

    let result = reduce(session, completed("agent", later(1)));

    assert_eq!(ids(&result), [""; 0]);
    assert_eq!(result.phase, SessionPhase::Completed);
}

/// The difference from an interruption: the end of a turn settles only the turn, and a
/// subagent it spawned keeps working and reports its own end.
#[test]
fn a_completed_turn_still_keeps_a_subagent_that_an_interruption_would_drop() {
    let mut session = in_phase(SessionPhase::Executing);
    session.activities = vec![subagent("agent", start())];

    let result = reduce(session, turn_completed(start()));

    assert_eq!(ids(&result), ["agent"]);
    assert_eq!(result.phase, SessionPhase::WaitingForChildren);
}

// MARK: - Whether the quiet is accounted for

#[test]
fn only_a_busy_session_has_quiet_worth_looking_into() {
    for phase in [
        SessionPhase::Idle,
        SessionPhase::WaitingForUser,
        SessionPhase::Completed,
        SessionPhase::Failed,
        SessionPhase::Disconnected,
        SessionPhase::SessionClosed,
    ] {
        assert!(
            agent_watch_core::silence::is_expected(&in_phase(phase)),
            "{phase:?} says why it is quiet"
        );
    }
    for phase in [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
    ] {
        assert!(
            !agent_watch_core::silence::is_expected(&in_phase(phase)),
            "{phase:?} claims to be busy"
        );
    }
}

// MARK: - What the transcript may and may not do

/// The transcript is a late witness: it is read seconds after the fact, and by then the
/// session may have moved on. So a call it reports is added to the list and nothing else is
/// touched — the phase and the awaited call both belong to the hooks.
///
/// The case that makes this concrete: a consultation starts, a permission prompt appears two
/// seconds later, and the reader arrives at both a poll afterwards. Applying the call as a
/// start would clear the wait and put out the lamp asking for an answer.
#[test]
fn a_call_observed_in_the_transcript_leaves_a_waiting_session_waiting() {
    let mut previous = snapshot(SessionMode::Standard, SessionPhase::WaitingForUser);
    previous.set_awaited_dialogs(vec![dialog(
        None,
        Some("the-call-being-approved"),
        UserInputRequestKind::Approval,
    )]);

    let result = reduce(
        previous,
        SessionEvent::ActivityObserved {
            activity: SessionActivity::new("advisor-1", ActivityKind::Advisor, start()),
            at: start(),
        },
    );

    assert_eq!(ids(&result), ["advisor-1"]);
    assert_eq!(
        result.phase,
        SessionPhase::WaitingForUser,
        "the transcript does not end a wait"
    );
    assert_eq!(
        result.user_input_request_kind(),
        Some(UserInputRequestKind::Approval)
    );
    assert_eq!(
        result.unanswered_dialogs()[0].activity_id.as_deref(),
        Some("the-call-being-approved")
    );
    assert_eq!(
        result.last_observed_at,
        start(),
        "reading the record is still proof of life"
    );
}

/// The only reason a failure exists apart from a completion. Both remove a call by its
/// identifier, but completion spares one that outlives its own call. A failure or a denial
/// started no such work, so nothing of it can outlive it. Copy the completion's guard onto
/// the failure and every other test here stays green, while a denied background shell pins
/// that row's count with no event left that could ever release it.
#[test]
fn a_failed_background_call_is_cleared_though_a_completed_one_is_not() {
    let mut running = snapshot(SessionMode::Standard, SessionPhase::Executing);
    running.activities = vec![background_shell("bash-1", start())];

    let completed = reduce(running.clone(), completed("bash-1", start()));
    assert_eq!(
        ids(&completed),
        ["bash-1"],
        "the call handed back a handle; the command it started is still running"
    );

    let failed = reduce(
        running,
        SessionEvent::ActivityFailed {
            id: "bash-1".to_owned(),
            at: start(),
        },
    );
    assert!(
        failed.activities.is_empty(),
        "a call that was refused started nothing to outlive it"
    );
}

/// Measured on Claude Code 2.1.272: every hook fired from inside a subagent carries
/// `agent_id`, and the main thread's hooks carry none. So a dialog has an owner, and only its
/// owner's events say anything about it.
///
/// The sequence is a real one: a subagent asked for permission, a second subagent started a
/// call one second later, the main turn ended and was given a new prompt — and the dialog was
/// still on screen through all of it. Every one of those three used to end the wait.
#[test]
fn only_the_agent_that_was_asked_can_end_its_own_wait() {
    let mut session = claude_session(SessionPhase::Executing, start());
    session = reduce(session, started(subagent("reviewer-a", start()), start()));
    session = reduce(
        session,
        started(call_of("reviewer-a", "a-bash", start()), later(1)),
    );

    let asked = reduce(
        session,
        asked(
            UserInputRequestKind::Approval,
            None,
            Some("reviewer-a"),
            later(2),
        ),
    );

    assert_eq!(asked.phase, SessionPhase::WaitingForUser);
    assert_eq!(
        asked.unanswered_dialogs()[0].agent_id.as_deref(),
        Some("reviewer-a")
    );
    assert_eq!(
        asked.unanswered_dialogs()[0].activity_id.as_deref(),
        Some("a-bash"),
        "the call being asked about is the asking agent's own last one, not the session's"
    );

    let elsewhere = reduce(
        asked,
        started(call_of("reviewer-b", "b-bash", start()), later(3)),
    );

    assert_eq!(
        elsewhere.phase,
        SessionPhase::WaitingForUser,
        "another subagent works on while this one is blocked"
    );

    let main_turn_ended = reduce(elsewhere, turn_completed(later(4)));

    assert_eq!(
        main_turn_ended.phase,
        SessionPhase::WaitingForUser,
        "the main turn ending is not an answer to a child"
    );

    let next_prompt = reduce(
        main_turn_ended,
        turn_started(SessionMode::Standard, later(5)),
    );

    assert_eq!(
        next_prompt.phase,
        SessionPhase::WaitingForUser,
        "a person can type while the dialog is still up"
    );

    let released = reduce(next_prompt, completed("reviewer-a", later(6)));

    assert_eq!(
        released.phase,
        SessionPhase::Executing,
        "the owner's own stop ends what nothing else could"
    );
    assert!(!released.is_awaiting_answer());
}

/// A consequence of the owner rule worth pinning, because nothing else asserts it: a
/// subagent's call arriving after the parent's turn ended no longer drags the row back into
/// executing. The turn really has ended — the work is the child's, and waiting for children
/// is what says so.
#[test]
fn a_subagents_call_after_the_turn_ended_leaves_the_row_waiting_for_its_children() {
    let mut session = snapshot(SessionMode::Standard, SessionPhase::Executing);
    session = reduce(session, started(subagent("child", start()), start()));
    session = reduce(session, turn_completed(later(1)));
    assert_eq!(session.phase, SessionPhase::WaitingForChildren);

    let child_works = reduce(
        session,
        started(call_of("child", "child-bash", start()), later(2)),
    );

    assert_eq!(
        child_works.phase,
        SessionPhase::WaitingForChildren,
        "the parent's turn is over; this is the child's work"
    );
}

// MARK: - RateLimitTests, the cases that call the reducer

#[test]
fn limit_ends_foreground_calls_but_keeps_independent_work() {
    let now = moment(1_000);
    let child = subagent("child", now);
    let mut session = claude_session(SessionPhase::Executing, now);
    session.activities = vec![shell("shell", now), child.clone()];
    session.background_work = Some(vec![BackgroundWorkKind::Shell]);

    let limited = reduce(
        session,
        SessionEvent::RateLimited {
            at: now.after(seconds(1)),
        },
    );
    assert_eq!(limited.phase, SessionPhase::RateLimited);
    assert_eq!(limited.activities, [child]);
    assert_eq!(
        limited.background_work,
        Some(vec![BackgroundWorkKind::Shell])
    );

    let settled = reduce(limited, completed("child", now.after(seconds(2))));
    assert_eq!(
        settled.phase,
        SessionPhase::RateLimited,
        "a child finishing does not resume the main turn"
    );
    assert_eq!(settled.activities, []);
}

#[test]
fn limit_does_not_answer_a_subagents_dialog() {
    let now = moment(1_000);
    let child = dialog(Some("child"), Some("tool"), UserInputRequestKind::Approval);
    let mut session = claude_session(SessionPhase::WaitingForUser, now);
    session.set_awaited_dialogs(vec![
        dialog(None, None, UserInputRequestKind::Selection),
        child.clone(),
    ]);

    let limited = reduce(
        session,
        SessionEvent::RateLimited {
            at: now.after(seconds(1)),
        },
    );
    assert_eq!(limited.phase, SessionPhase::WaitingForUser);
    assert_eq!(limited.unanswered_dialogs(), [child]);

    let answer_at = now.after(seconds(2));
    for answer in [
        completed("child", answer_at),
        completed("tool", answer_at),
        SessionEvent::UserInputResolved { at: answer_at },
    ] {
        let settled = reduce(limited.clone(), answer.clone());
        assert_eq!(
            settled.phase,
            SessionPhase::RateLimited,
            "{answer:?} must not resume the foreground turn"
        );
        assert_eq!(settled.unanswered_dialogs(), []);
    }

    let resumed = reduce(limited, turn_started(SessionMode::Standard, answer_at));
    let answered = reduce(
        resumed,
        SessionEvent::UserInputResolved {
            at: now.after(seconds(3)),
        },
    );
    assert_eq!(
        answered.phase,
        SessionPhase::Executing,
        "a new foreground turn releases the limit"
    );
}

#[test]
fn only_foreground_work_releases_a_limit() {
    let now = moment(1_000);
    let limited = reduce(
        claude_session(SessionPhase::Executing, now),
        SessionEvent::RateLimited {
            at: now.after(seconds(1)),
        },
    );

    for activity in [
        SessionActivity {
            parent_id: Some("child".to_owned()),
            ..SessionActivity::new("child-tool", ActivityKind::Tool, now)
        },
        subagent("child", now),
    ] {
        let running = reduce(limited.clone(), started(activity, now.after(seconds(2))));
        assert_eq!(running.phase, SessionPhase::RateLimited);
    }

    let tool = SessionActivity::new("main-tool", ActivityKind::Tool, now);
    let resumed = reduce(limited, started(tool, now.after(seconds(2))));
    assert_eq!(resumed.phase, SessionPhase::Executing);
    assert_eq!(resumed.rate_limit_reached_at, None);
}

/// Without what the Swift case goes on to say about a session remembered across a launch:
/// that part is the session memory's.
#[test]
fn another_ending_or_loss_of_state_clears_the_limit() {
    let now = moment(1_000);
    let limited = reduce(
        claude_session(SessionPhase::Executing, now),
        SessionEvent::RateLimited {
            at: now.after(seconds(1)),
        },
    );
    assert_eq!(limited.rate_limit_reached_at, Some(now.after(seconds(1))));

    let at = now.after(seconds(2));
    for event in [
        turn_completed(at),
        SessionEvent::TurnInterrupted { at },
        SessionEvent::Failed { at },
        SessionEvent::SessionClosed { at },
        SessionEvent::TerminalClosed,
        SessionEvent::Disconnected { at },
        SessionEvent::SessionStarted { mode: None, at },
    ] {
        let ended = reduce(limited.clone(), event.clone());
        assert_eq!(ended.rate_limit_reached_at, None, "{event:?}");
        assert_ne!(ended.phase, SessionPhase::RateLimited, "{event:?}");
    }
}

// MARK: - SessionOrderingTests, the cases that call the reducer

#[test]
fn a_session_that_has_only_started_has_not_worked() {
    let started = reduce(
        claude_session(SessionPhase::Idle, start()),
        SessionEvent::SessionStarted {
            mode: None,
            at: start(),
        },
    );

    assert!(!started.has_worked());
}

/// Once is enough, and it is never taken back: finishing, resting, losing the signal and
/// closing all leave a session that has worked.
#[test]
fn a_turn_marks_a_session_as_having_worked_for_good() {
    let mut session = reduce(
        claude_session(SessionPhase::Idle, start()),
        turn_started(SessionMode::Standard, start()),
    );
    assert!(session.has_worked());

    for event in [
        turn_completed(later(1)),
        SessionEvent::SessionStarted {
            mode: None,
            at: later(2),
        },
        SessionEvent::Disconnected { at: later(3) },
        SessionEvent::SessionClosed { at: later(4) },
    ] {
        session = reduce(session, event.clone());
        assert!(session.has_worked(), "{event:?} took it back");
    }
}

/// The phases a session reaches only once a turn has begun, written out.
#[test]
fn every_phase_says_whether_a_session_in_it_has_worked() {
    let working = [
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
            working.contains(&phase),
            "{phase:?}"
        );
    }
}

// MARK: - ClosedTerminalTests, the case that calls the reducer

/// Whatever the row said was running went with the terminal: the agent is hung on its way
/// out, and a card still listing a subagent and a background task would be saying the
/// opposite of the lamp beside it.
#[test]
fn nothing_is_left_running_once_the_terminal_is_gone() {
    let started_at = moment(1_000);
    let mut row = claude_session(SessionPhase::Executing, started_at.after(seconds(5)));
    row.activities = vec![shell("call-1", started_at)];
    row.background_work = Some(vec![BackgroundWorkKind::Shell]);
    row.monitoring_fault = Some(MonitoringFault::UnexplainedSilence);

    let marked = reduce(row, SessionEvent::TerminalClosed);

    assert_eq!(marked.phase, SessionPhase::TerminalClosed);
    assert_eq!(marked.activities, []);
    assert_eq!(marked.background_work, None);
    assert_eq!(
        marked.monitoring_fault, None,
        "nothing claims work, so nothing can be missed"
    );
    assert_eq!(
        marked.last_observed_at,
        started_at.after(seconds(5)),
        "the app's own finding does not move the row's age"
    );
}

// MARK: - Held on the Swift side only through the engine

/// `None` says no turn has ended since; an empty list says one ended and left nothing
/// running. A row draws the difference, so every event has to leave the right one behind.
#[test]
fn what_a_turn_left_running_is_reported_whole_and_forgotten_by_the_next_turn() {
    let ended = reduce(in_phase(SessionPhase::Executing), turn_completed(start()));
    assert_eq!(
        ended.background_work, None,
        "the end of a turn alone says nothing"
    );

    let reported = reduce(
        ended,
        SessionEvent::BackgroundWorkReported {
            kinds: vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Monitor],
            at: start(),
        },
    );
    assert_eq!(reported.phase, SessionPhase::Completed, "the turn did end");
    assert_eq!(
        reported.background_work,
        Some(vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Monitor])
    );

    let nothing_running = reduce(
        reported.clone(),
        SessionEvent::BackgroundWorkReported {
            kinds: Vec::new(),
            at: later(60),
        },
    );
    assert_eq!(
        nothing_running.background_work,
        Some(Vec::new()),
        "an empty list is an answer"
    );

    let next_turn = reduce(reported, turn_started(SessionMode::Standard, later(30)));
    assert_eq!(
        next_turn.background_work, None,
        "back to nothing reported, not to an empty list"
    );
}

/// The next turn is where background work ends, because the notice of its ending is what
/// starts that turn. A subagent is the opposite case in the same sweep.
#[test]
fn the_next_turn_ends_background_work_but_not_a_subagent() {
    let mut session = in_phase(SessionPhase::Executing);
    session.activities = vec![
        background_shell("background", start()),
        subagent("agent", start()),
    ];

    let after_stop = reduce(session, turn_completed(later(29)));
    assert_eq!(
        ids(&after_stop),
        ["background", "agent"],
        "both outlive the turn"
    );
    assert_eq!(after_stop.phase, SessionPhase::WaitingForChildren);

    let after_next_turn = reduce(after_stop, turn_started(SessionMode::Standard, later(180)));
    assert_eq!(ids(&after_next_turn), ["agent"]);
    assert_eq!(after_next_turn.phase, SessionPhase::Executing);
}

/// An ending that names no call cannot answer a dialog that names none either, when it is
/// older than the question: it belongs to the turn before.
#[test]
fn a_late_ending_from_an_earlier_turn_does_not_answer_an_unnamed_dialog() {
    let waiting = reduce(
        claude_session(SessionPhase::Executing, start()),
        asked(UserInputRequestKind::Approval, None, None, later(10)),
    );
    assert_eq!(waiting.unanswered_dialogs()[0].activity_id, None);

    let late = reduce(waiting.clone(), completed("old-call", later(5)));
    assert_eq!(late.phase, SessionPhase::WaitingForUser);

    let current = reduce(waiting, completed("some-call", later(11)));
    assert_eq!(
        current.phase,
        SessionPhase::Executing,
        "with no call recorded, an ending after the question is the answer"
    );
}

/// The same ending says nothing about a subagent's unnamed dialog, however late it is: the
/// main thread's rule is the main thread's alone.
#[test]
fn an_ending_elsewhere_does_not_answer_a_subagents_unnamed_dialog() {
    let waiting = reduce(
        claude_session(SessionPhase::Executing, start()),
        asked(
            UserInputRequestKind::Approval,
            None,
            Some("reviewer"),
            later(1),
        ),
    );

    let elsewhere = reduce(waiting, completed("some-call", later(2)));

    assert_eq!(elsewhere.phase, SessionPhase::WaitingForUser);
}

/// One agent is asked one thing at a time, so a second question from the same agent is the
/// same dialog restated; another agent's is a second dialog, and the row names the oldest.
#[test]
fn a_repeated_question_replaces_its_own_and_joins_the_others() {
    let mut session = claude_session(SessionPhase::Executing, start());
    for (reason, agent) in [
        (UserInputRequestKind::Approval, None),
        (UserInputRequestKind::Selection, Some("reviewer")),
        (UserInputRequestKind::Elicitation, None),
    ] {
        session = reduce(session, asked(reason, None, agent, start()));
    }

    assert_eq!(
        session.unanswered_dialogs(),
        [
            dialog(Some("reviewer"), None, UserInputRequestKind::Selection),
            dialog(None, None, UserInputRequestKind::Elicitation),
        ]
    );
    assert_eq!(
        session.user_input_request_kind(),
        Some(UserInputRequestKind::Selection),
        "the oldest unanswered question's"
    );
}

/// A warning about watching a session expires the moment the session stops claiming work.
#[test]
fn a_fault_is_dropped_when_the_session_stops_claiming_work() {
    let mut working = in_phase(SessionPhase::Executing);
    working.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);

    let still_working = reduce(working.clone(), started(activity("call"), start()));
    assert_eq!(
        still_working.monitoring_fault,
        Some(MonitoringFault::TranscriptNotFound)
    );

    let ended = reduce(working, turn_completed(start()));
    assert_eq!(ended.monitoring_fault, None);
}

/// A desktop Codex session can ask a question and go on working, so its questions are kept
/// apart from the phase. Whatever resets the session forgets them, and a question that
/// arrives late claiming to be older than the reset is not taken up again.
#[test]
fn a_reset_forgets_the_questions_a_codex_session_had_open() {
    let questions = BTreeMap::from([
        ("before".to_owned(), later(1)),
        ("after".to_owned(), later(9)),
    ]);
    let mut codex = snapshot(SessionMode::Standard, SessionPhase::Executing);
    codex.set_pending_codex_questions(Some(questions.clone()));
    assert!(codex.needs_user_reply());

    let interrupted = reduce(
        codex.clone(),
        SessionEvent::TurnInterrupted { at: later(5) },
    );
    assert_eq!(
        interrupted
            .pending_codex_questions()
            .map(|questions| questions.keys().map(String::as_str).collect::<Vec<_>>()),
        Some(vec!["after"]),
        "a question asked after the interruption is still open"
    );
    assert!(!interrupted.can_track_codex_question(later(5)));
    assert!(interrupted.can_track_codex_question(later(6)));

    let closed = reduce(codex.clone(), SessionEvent::SessionClosed { at: later(5) });
    assert_eq!(closed.pending_codex_questions(), None);
    assert!(!closed.needs_user_reply());

    let mut claude = claude_session(SessionPhase::Executing, start());
    claude.set_pending_codex_questions(Some(questions));
    let untouched = reduce(claude, SessionEvent::TurnInterrupted { at: later(5) });
    assert_eq!(
        untouched.pending_codex_questions().map(BTreeMap::len),
        Some(2),
        "only a Codex session has such questions to forget"
    );

    let mut answered = codex;
    answered.note_codex_text_submitted(later(9));
    assert_eq!(
        answered.pending_codex_questions(),
        None,
        "what a person wrote answers everything asked up to then"
    );
    assert!(answered.can_track_codex_question(later(9)));
    assert!(!answered.can_track_codex_question(later(8)));
    answered.note_codex_text_submitted(later(3));
    assert!(
        !answered.can_track_codex_question(later(8)),
        "an older message does not move the mark back"
    );
}

/// A start is a session nothing is known about yet: whatever the row held belonged to the
/// session before it, and "nothing reported" is not the same claim as "nothing running".
#[test]
fn a_start_forgets_what_the_row_held() {
    let mut previous = snapshot(SessionMode::Plan, SessionPhase::WaitingForUser);
    previous.activities = vec![activity("left-over"), subagent("child", start())];
    previous.background_work = Some(vec![BackgroundWorkKind::Shell]);
    previous.set_awaited_dialogs(vec![dialog(None, None, UserInputRequestKind::Approval)]);

    let unstated = reduce(
        previous.clone(),
        SessionEvent::SessionStarted {
            mode: None,
            at: later(1),
        },
    );

    assert_eq!(unstated.phase, SessionPhase::Idle);
    assert_eq!(
        unstated.mode,
        SessionMode::Unknown,
        "a new session whose mode nobody has said"
    );
    assert_eq!(unstated.activities, []);
    assert_eq!(
        unstated.background_work, None,
        "nothing reported, not an empty list"
    );
    assert!(!unstated.is_awaiting_answer());
    assert_eq!(unstated.last_observed_at, later(1));

    let stated = reduce(
        previous,
        SessionEvent::SessionStarted {
            mode: Some(SessionMode::Plan),
            at: later(1),
        },
    );
    assert_eq!(stated.mode, SessionMode::Plan);
    assert_eq!(stated.phase, SessionPhase::Idle, "a start is not a turn");
}

/// A closed session has nothing left running, and says so by saying nothing.
#[test]
fn a_closed_session_reports_nothing_left_running() {
    let mut running = in_phase(SessionPhase::Completed);
    running.background_work = Some(vec![BackgroundWorkKind::Shell]);
    running.set_awaited_dialogs(vec![dialog(
        Some("reviewer"),
        None,
        UserInputRequestKind::Approval,
    )]);

    let closed = reduce(running, SessionEvent::SessionClosed { at: start() });

    assert_eq!(closed.background_work, None);
    assert!(!closed.is_awaiting_answer());
}
