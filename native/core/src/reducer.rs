//! What one event does to one session.
//!
//! A function of a snapshot and an event, and nothing else: it keeps no state, reads no clock
//! and knows no other session. Which row an event belongs to, and whether a late one may still
//! speak, is decided by whoever calls it.

use std::collections::BTreeSet;

use crate::session::{
    ActivityKind, AwaitedDialog, SessionActivity, SessionMode, SessionPhase, SessionSnapshot,
    UserInputRequestKind,
};
use crate::silence;
use crate::time::Moment;
use crate::wire::{AgentSource, BackgroundWorkKind};

#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    SessionStarted {
        mode: Option<SessionMode>,
        at: Moment,
    },
    TurnStarted {
        mode: SessionMode,
        at: Moment,
    },
    ModeChanged {
        mode: SessionMode,
        at: Moment,
    },
    ActivityStarted {
        activity: SessionActivity,
        at: Moment,
    },
    /// A call the transcript reported after the fact.
    ///
    /// Deliberately narrower than `ActivityStarted`: it adds the call to the list and moves
    /// the age, and touches nothing else. The transcript is read seconds late, and by then the
    /// session may have gone on to wait for a person — so letting it set the phase would undo
    /// a newer, better-sourced fact. Lifecycle belongs to the hooks.
    ///
    /// The age it sets can be older than what the session already knows, for the same reason.
    /// Holding it forward is the caller's job; this function, here as everywhere, states what
    /// the record said.
    ActivityObserved {
        activity: SessionActivity,
        at: Moment,
    },
    ActivityCompleted {
        id: String,
        at: Moment,
    },
    /// Work that outlived its own call has really ended.
    WorkEnded {
        id: String,
        at: Moment,
    },
    ActivityFailed {
        id: String,
        at: Moment,
    },
    /// Somebody is being asked something. `agent_id` names which agent was asked — `None` for
    /// the session's main thread — and `activity_id` the call, when the hook gave one.
    UserInputRequired {
        reason: UserInputRequestKind,
        activity_id: Option<String>,
        agent_id: Option<String>,
        at: Moment,
    },
    /// The dialog the session was waiting on is gone — answered, or dismissed.
    ///
    /// Deliberately not "the person said yes": what is observed is that nothing is being
    /// asked any more, and the difference between an answer and a dismissal is not in the
    /// record. Either way the session is no longer waiting for anybody.
    UserInputResolved {
        at: Moment,
    },
    TurnCompleted {
        at: Moment,
    },
    /// What the session still has running, as the hook that ended the turn listed it.
    ///
    /// Its own event rather than a second value on `TurnCompleted`, because it is a second
    /// fact: the turn ending is one observation and what it left behind is another, and an
    /// end of turn from a sender too old to report the list must still end the turn. Every
    /// list replaces the one before it.
    BackgroundWorkReported {
        kinds: Vec<BackgroundWorkKind>,
        at: Moment,
    },
    /// A person stopped the turn. Distinct from `TurnCompleted` because nothing completed.
    TurnInterrupted {
        at: Moment,
    },
    Failed {
        at: Moment,
    },
    RateLimited {
        at: Moment,
    },
    /// The session's terminal was closed and its agent stayed behind, hung on its way out.
    ///
    /// No moment, unlike every case beside it: this is the app's finding about the process,
    /// not something the session did, and the row's age keeps saying how long it has been
    /// silent.
    TerminalClosed,
    Disconnected {
        at: Moment,
    },
    SessionClosed {
        at: Moment,
    },
}

/// The snapshot after the event.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per event, and the rules of each are read beside the others"
)]
pub fn reduce(snapshot: SessionSnapshot, event: SessionEvent) -> SessionSnapshot {
    let mut next = snapshot;

    match event {
        SessionEvent::SessionStarted { mode, at } => {
            next.clear_codex_questions(at);
            next.rate_limit_reached_at = None;
            next.mode = mode.unwrap_or(SessionMode::Unknown);
            next.phase = SessionPhase::Idle;
            next.clear_awaited();
            next.activities.clear();
            // Nothing reported rather than nothing running — see `TurnStarted` below, where
            // the difference between the two is spelled out.
            next.background_work = None;
            next.last_observed_at = at;
        }

        SessionEvent::TurnStarted { mode, at } => {
            next.rate_limit_reached_at = None;
            next.resting_phase = None;
            next.mode = mode;
            // A new prompt ends the previous turn whatever became of it, so the same sweep as
            // `TurnCompleted` runs here — and for the same reason, with the same exception for
            // a subagent that is still working.
            //
            // Not a duplicate of that sweep but the other half of it: the end of a turn is not
            // delivered for every turn. An interrupted turn reports nothing, and hooks are
            // fail-open besides. Without this a call whose ending never arrived was counted
            // through every following turn until some later end of turn happened to fire.
            //
            // Background work is swept here and not by the end of the turn, which is the
            // difference between the two sweeps. A background shell keeps running after the
            // turn that started it ends, and nothing reports its real end — but the
            // notification of that end is itself what starts the next turn. So the start of
            // the next turn is the latest moment the work can still honestly be called
            // running. It is not proof — a person typing while the task runs starts a turn
            // too, and drops the row early — but that errs towards claiming too little rather
            // than accumulating work that finished long ago.
            next.activities
                .retain(|activity| activity.outlives_turn && !activity.ends_unreported());
            // And the list of what the last turn left running goes with them, for the reason
            // just given.
            //
            // Back to nothing reported, not to an empty list. The two are different claims —
            // `None` says no turn has ended since, an empty list says one ended and said
            // there was nothing — and the difference is what a row draws: with nothing
            // reported it falls back to the background calls this app counted for itself, and
            // an empty list overrules them. Emptied here, a shell started in this very turn
            // was drawn by nobody until the turn ended.
            next.background_work = None;
            // Only the main thread's own dialog. A person can type a new prompt while a
            // subagent's permission dialog is still on screen, and doing so answers nothing.
            // A second subagent's dialog is no more answered than the first, which is why
            // what is left decides the phase.
            next.end_dialogs(|dialog| dialog.agent_id.is_none());
            if !next.is_awaiting_answer() {
                // `Unknown` is not `Standard`. A turn whose mode nobody stated is still work
                // in progress, and calling it planning would be a claim; executing says only
                // what is known — a turn is running.
                next.phase = working_phase(mode);
            }
            next.last_observed_at = at;
        }

        SessionEvent::ModeChanged { mode, at } => {
            next.mode = mode;
            if matches!(next.phase, SessionPhase::Planning | SessionPhase::Executing) {
                next.phase = working_phase(mode);
            }
            next.last_observed_at = at;
        }

        SessionEvent::ActivityStarted { activity, at } => {
            let owner = activity.parent_id.clone();
            if owner.is_none() && activity.kind != ActivityKind::Subagent {
                next.rate_limit_reached_at = None;
                next.resting_phase = None;
            }
            next.activities.retain(|known| known.id != activity.id);
            next.activities.push(activity);
            // A new call starting does end a wait, and it is the exit that matters most: the
            // agent being asked is paused, so it issues nothing new until it is answered.
            // Calls already in flight keep completing — that is why a completion is checked
            // against the awaited call below and a start is not.
            //
            // Without this exit a session whose awaited completion never arrived — the app
            // was down for a moment, and hooks are fail-open by design — stayed at an urgent
            // lamp forever, with nothing to sweep it and no way to dismiss it.
            //
            // The agent being asked, not the session: a second subagent goes on working while
            // the first one waits, and its calls say nothing about a dialog it never saw.
            // With two agents asked at once it ends one dialog and leaves the other, so the
            // session goes on waiting until the list is empty.
            let was_awaiting = next.is_awaiting_answer();
            next.end_dialogs(|dialog| dialog.agent_id == owner);
            // The second half of the condition is the ordinary case, with nothing asked at
            // all: a call from the main thread means the session is working. A subagent's
            // does not, since it says nothing about what the session as a whole is doing.
            if !next.is_awaiting_answer() && (was_awaiting || owner.is_none()) {
                next.phase = phase_after_answer(&next);
            }
            next.last_observed_at = at;
        }

        SessionEvent::ActivityObserved { activity, at } => {
            // Replaced rather than duplicated, the same way a start does it: the transcript
            // can report the same call twice when a read is re-synchronised.
            next.activities.retain(|known| known.id != activity.id);
            next.activities.push(activity);
            next.last_observed_at = at;
        }

        SessionEvent::ActivityCompleted { id, at } => {
            // A call reporting success does not always mean its work is over. A background
            // shell hands back a handle and runs on; nothing reports its real end, so only
            // the start of the next turn clears it.
            //
            // A subagent takes its own calls with it: no hook that is asked for ends them, and
            // left behind they held the row waiting for a child that had stopped.
            next.activities.retain(|activity| {
                activity.parent_id.as_ref() != Some(&id)
                    && (activity.id != id || activity.ends_unreported())
            });
            end_wait(&mut next, &id, at);
            next.last_observed_at = at;
        }

        SessionEvent::WorkEnded { id, at } => {
            // The one case that closes background work. A completion must not: the call it
            // reports hands back a handle while the command runs on, so treating that as the
            // end would close the work as it started. Here the agent has said the work itself
            // finished or was killed. An end older than the start is of an earlier run: a subagent
            // sent a message starts again under its own identifier, and the end of its first run
            // may be read after that. Measured on Claude Code 2.1.354.
            if next
                .activities
                .iter()
                .any(|activity| activity.id == id && activity.started_at > at)
            {
                return next;
            }
            // A subagent takes its own calls with it, as above.
            next.activities
                .retain(|activity| activity.id != id && activity.parent_id.as_ref() != Some(&id));
            end_wait(&mut next, &id, at);
            next.last_observed_at = at;
        }

        SessionEvent::ActivityFailed { id, at } => {
            // A call that failed or was refused started no work at all, so nothing of it can
            // outlive it — which is why this is a separate event and not a completion.
            next.activities.retain(|activity| activity.id != id);
            end_wait(&mut next, &id, at);
            next.last_observed_at = at;
        }

        SessionEvent::UserInputRequired {
            reason,
            activity_id,
            agent_id,
            at,
        } => {
            next.wait_for_user();
            if agent_id.is_none() {
                next.rate_limit_reached_at = None;
                next.resting_phase = None;
            }
            // Claude Code reports a question of its own twice: the call, by name, and then a
            // permission request that names nothing. The second is the same dialog. Guessed at
            // below, it was tied to the command before the question, and the late end of that
            // command took the wait away with the question still open.
            if reason == UserInputRequestKind::Selection
                && activity_id.is_none()
                && next.has_open_choice(agent_id.as_deref())
            {
                next.last_observed_at = at;
                return next;
            }
            // A permission request names no call of its own — measured on Claude Code
            // 2.1.272, it is the one tool hook with no `tool_use_id` — but it always follows the
            // start of the call it is asking about, in that same agent. So the asking agent's
            // most recent call is the one being waited on. An inference, but from event order,
            // not from any model's words.
            //
            // Filtered by owner, because the session's own last call belongs to whichever
            // agent happened to speak last, which on a session running several subagents is
            // almost never the one being asked.
            let activity_id = activity_id.or_else(|| {
                next.activities
                    .iter()
                    .rev()
                    .find(|activity| activity.parent_id == agent_id)
                    .map(|activity| activity.id.clone())
            });
            next.await_answer(AwaitedDialog {
                agent_id,
                activity_id,
                kind: Some(reason),
            });
            next.last_observed_at = at;
        }

        SessionEvent::UserInputResolved { at } => {
            // Every dialog at once, and this is the one exit that may: the observation behind
            // it is the session's own record saying nothing is being asked of anybody
            // (ADR-0010), not one call or one agent reporting for itself.
            if next.phase == SessionPhase::WaitingForUser {
                next.phase = phase_after_answer(&next);
                next.clear_awaited();
            }
            next.last_observed_at = at;
        }

        SessionEvent::TurnCompleted { at } => {
            next.rate_limit_reached_at = None;
            // The end of a turn settles it: whatever it issued is over. Only a call that
            // outlives its turn can still be running, so every other open call is dropped
            // rather than kept as a child.
            //
            // Without this, a call whose ending never arrived pinned the session waiting for
            // children with no event that could ever release it. Nothing reports the ending
            // of an interrupted call, and a denied one reports a denial, not a completion —
            // so the session showed subagents it never had and claimed to be waiting for
            // subtasks while it was in fact waiting for a person.
            next.activities.retain(|activity| activity.outlives_turn);
            // A subagent's dialog outlives the turn that spawned it, and the end of the turn
            // is the main thread's own event — it answers nothing that was asked of a child.
            // Its wait is released by that child's own stop, by the ending of the call being
            // asked about, or by the session's own record (ADR-0010).
            next.end_dialogs(|dialog| dialog.agent_id.is_none());
            if next.is_awaiting_answer() {
                next.resting_phase = Some(SessionPhase::WaitingForChildren);
            } else {
                next.phase = phase_after_turn(&next);
            }
            next.last_observed_at = at;
        }

        SessionEvent::BackgroundWorkReported { kinds, at } => {
            next.background_work = Some(kinds);
            next.last_observed_at = at;
        }

        SessionEvent::TurnInterrupted { at } => {
            next.clear_codex_questions(at);
            next.rate_limit_reached_at = None;
            // What the turn waited for stops with it, a subagent included, and no hook reports
            // that end. That is the difference from `TurnCompleted`, where a subagent goes on
            // working and reports its own.
            //
            // What was sent to the background goes on, a subagent with the calls it made
            // included, and its end is reported later. Measured on Claude Code 2.1.354.
            // Every Codex subagent goes on, one the turn waited for included, and reports its
            // own stop. Measured on Codex 0.180.0-alpha.5.
            //
            // Idle, not completed: nothing completed. A green lamp on a turn a person stopped
            // states the opposite of what happened, while idle says what is true — the
            // session is at rest, as it is between a start and the first prompt.
            let going_on: BTreeSet<String> = next
                .activities
                .iter()
                .filter(|activity| {
                    activity.outlives_its_call
                        || (next.source() == AgentSource::Codex
                            && activity.kind == ActivityKind::Subagent)
                })
                .map(|activity| activity.id.clone())
                .collect();
            let goes_on = |id: Option<&String>| id.is_some_and(|id| going_on.contains(id));
            next.activities.retain(|activity| {
                goes_on(Some(&activity.id)) || goes_on(activity.parent_id.as_ref())
            });
            // A background subagent's question may have come after the marker, and nothing would
            // ask it again. One the person did close is ended by the session's record.
            // Measured on Claude Code 2.1.354.
            next.end_dialogs(|dialog| !goes_on(dialog.agent_id.as_ref()));
            if next.is_awaiting_answer() {
                next.phase = SessionPhase::WaitingForUser;
                next.resting_phase = Some(SessionPhase::Idle);
                // Never back: a record from between the two would then end the wait.
                next.last_observed_at = next.last_observed_at.max(at);
            } else {
                next.phase = SessionPhase::Idle;
                next.last_observed_at = at;
            }
        }

        SessionEvent::RateLimited { at } => {
            next.rate_limit_reached_at = Some(at);
            next.end_dialogs(|dialog| dialog.agent_id.is_none());
            if !next.is_awaiting_answer() {
                next.phase = SessionPhase::RateLimited;
            }
            // The foreground turn stopped; independently running work may survive it.
            next.activities.retain(|activity| activity.outlives_turn);
            next.last_observed_at = at;
        }

        SessionEvent::Failed { at } => {
            next.clear_codex_questions(at);
            next.rate_limit_reached_at = None;
            next.phase = SessionPhase::Failed;
            next.clear_awaited();
            // As at the turn's end: its calls went with it, and nothing reads their ends later.
            next.activities.retain(|activity| activity.outlives_turn);
            next.last_observed_at = at;
        }

        SessionEvent::Disconnected { at } => {
            next.clear_codex_questions(at);
            next.rate_limit_reached_at = None;
            next.phase = SessionPhase::Disconnected;
            next.clear_awaited();
            next.last_observed_at = at;
        }

        SessionEvent::TerminalClosed => {
            next.clear_codex_questions(next.last_observed_at);
            next.rate_limit_reached_at = None;
            // What was running went with the terminal, exactly as when a session closes: the
            // dialogs were on the screen that is gone, and the calls belong to an agent that
            // can no longer do anything but finish exiting.
            next.phase = SessionPhase::TerminalClosed;
            next.clear_awaited();
            next.activities.clear();
            next.background_work = None;
        }

        SessionEvent::SessionClosed { at } => {
            next.set_pending_codex_questions(None);
            next.rate_limit_reached_at = None;
            next.phase = SessionPhase::SessionClosed;
            next.clear_awaited();
            next.activities.clear();
            next.background_work = None;
            next.last_observed_at = at;
        }
    }

    // A complaint about watching a session expires the moment that session stops claiming to
    // work. Nothing more can be missed, so a warning left standing would be a warning about
    // nothing.
    //
    // Here rather than in the reader that raised it, because every way out of a working phase
    // runs through this function, and the reader can be switched off between the fault and
    // the phase change that ends it.
    if silence::is_expected(&next) {
        next.monitoring_fault = None;
    }

    if next.phase != SessionPhase::WaitingForUser {
        next.resting_phase = None;
    }

    // Here for the reason just given: every way into a phase of a turn runs through this
    // function. Only ever set — a session that has worked stays one that has.
    if next.phase.means_the_session_has_worked() {
        next.worked_once = Some(true);
    }

    next
}

fn working_phase(mode: SessionMode) -> SessionPhase {
    if mode == SessionMode::Plan {
        SessionPhase::Planning
    } else {
        SessionPhase::Executing
    }
}

fn phase_after_answer(snapshot: &SessionSnapshot) -> SessionPhase {
    if snapshot.rate_limit_reached_at.is_some() {
        SessionPhase::RateLimited
    } else {
        match snapshot.resting_phase {
            Some(SessionPhase::Idle) => SessionPhase::Idle,
            Some(_) => phase_after_turn(snapshot),
            None => working_phase(snapshot.mode),
        }
    }
}

/// Where a turn that ended leaves the row: done, unless something it started still runs.
fn phase_after_turn(snapshot: &SessionSnapshot) -> SessionPhase {
    if snapshot.activities.is_empty() {
        SessionPhase::Completed
    } else {
        SessionPhase::WaitingForChildren
    }
}

/// What the end of one activity means for one dialog.
///
/// Only the call the dialog is about answers it. With no call recorded there is nothing to
/// compare against, and any ending has to be taken as the answer.
///
/// That last rule belongs to the main thread alone, and the dialog's owner is what says so.
/// On a session running subagents it would hand the answer to whichever other subagent
/// finished next — the very bug the owner exists to stop, on the path a missed start of a call
/// leads to. A subagent's dialog with no known call is released by its own next call or by its
/// own end instead, both of which name it.
pub(crate) fn dialog_ends(dialog: &AwaitedDialog, ending_activity_id: &str) -> bool {
    match &dialog.activity_id {
        Some(activity_id) => activity_id == ending_activity_id,
        None => dialog.agent_id.is_none(),
    }
}

fn end_wait(next: &mut SessionSnapshot, id: &str, at: Moment) {
    if next.phase != SessionPhase::WaitingForUser {
        if next.phase == SessionPhase::WaitingForChildren && next.activities.is_empty() {
            // The turn ended before this child did — that is the only way into waiting for
            // children — so the session is finished, not back at work.
            next.phase = SessionPhase::Completed;
        }
        return;
    }
    let last_observed_at = next.last_observed_at;
    next.end_dialogs(|dialog| {
        // The asked agent itself ending releases its dialog whatever became of the call. It
        // is the only release left for a subagent whose dialog was dismissed rather than
        // answered, now that the main thread's own events no longer speak for it.
        if dialog.agent_id.as_deref() == Some(id) {
            return true;
        }
        // Without an identity, a late ending from a previous turn cannot answer this dialog.
        // Named calls still close out of order by their own identity.
        if dialog.activity_id.is_none() && at < last_observed_at {
            return false;
        }
        dialog_ends(dialog, id)
    });
    if !next.is_awaiting_answer() {
        next.phase = phase_after_answer(next);
    }
}
