//! What a session brings back from a previous launch of the app.
//!
//! The app learns of a session only from a hook, so after a restart the widget is empty until
//! every session happens to do something. Remembering the sessions closes that gap — but only
//! for the half of a session that is still true when nobody was watching.
//!
//! The rules only. How a remembered session is written to a file and read back is not here.

use std::collections::{BTreeMap, BTreeSet};

use crate::session::{AwaitedDialog, SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::transcript::TranscriptFact;
use crate::wire::AgentSource;

/// A wait a session was remembered in, held back until the session's own file can say whether
/// it still holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RememberedWait {
    /// Every dialog the session was waiting on, oldest first. All of them rather than one,
    /// because the wait is over only when the last of them is answered.
    pub dialogs: Vec<AwaitedDialog>,
    /// When the session was last heard from, used to reject older interruptions.
    pub observed_at: Moment,
    pub codex_questions: BTreeMap<String, Moment>,
}

/// One remembered dialog and what the tail of the transcript says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogEvidence {
    pub dialog: AwaitedDialog,
    /// The newest ending of the call this dialog is about, `None` when the tail has none. Per
    /// dialog and not per wait: one subagent's call reporting back says nothing about the
    /// question another subagent is still holding.
    pub call_ended_at: Option<Moment>,
}

/// What a session's own transcript says about the wait it was remembered in.
///
/// The awaited call ending or a current interruption retracts the wait. Unrelated calls can
/// finish while a permission dialog stays open, so their dates prove nothing about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RememberedWaitEvidence {
    /// The remembered dialogs, each with its own ending.
    pub dialogs: Vec<DialogEvidence>,
    /// A stop of the whole turn, by the person or by an error, judged against the age of the
    /// remembered wait.
    pub newest_interruption_at: Option<Moment>,
    pub open_codex_questions: BTreeSet<String>,
}

impl RememberedWaitEvidence {
    /// Reads one tail's worth of facts as evidence about one wait.
    ///
    /// Here rather than in whatever produced the facts: this is the whole interpretation
    /// step, and it is worth being able to exercise it without a file.
    pub fn from_facts(facts: &[TranscriptFact], dialogs: &[AwaitedDialog]) -> Self {
        let mut open_codex_questions = BTreeSet::new();
        for fact in facts {
            match fact {
                TranscriptFact::CodexQuestionAsked { activity_id, .. } => {
                    open_codex_questions.insert(activity_id.clone());
                }
                TranscriptFact::CodexQuestionAnswered { activity_id, .. } => {
                    open_codex_questions.remove(activity_id);
                }
                TranscriptFact::TurnInterrupted { .. }
                | TranscriptFact::TurnFailed { .. }
                | TranscriptFact::CodexTextSubmitted { .. } => open_codex_questions.clear(),
                TranscriptFact::TurnRateLimited { .. }
                | TranscriptFact::CallReturned { .. }
                | TranscriptFact::CallFailed { .. }
                | TranscriptFact::WorkEnded { .. }
                | TranscriptFact::CallStarted { .. } => {}
            }
        }
        Self {
            dialogs: dialogs
                .iter()
                .map(|dialog| DialogEvidence {
                    dialog: dialog.clone(),
                    call_ended_at: facts
                        .iter()
                        .filter(|fact| fact.ends(dialog))
                        .map(TranscriptFact::at)
                        .max(),
                })
                .collect(),
            newest_interruption_at: facts
                .iter()
                .filter_map(|fact| match fact {
                    TranscriptFact::TurnInterrupted { at }
                    | TranscriptFact::TurnRateLimited { at }
                    | TranscriptFact::TurnFailed { at } => Some(*at),
                    _ => None,
                })
                .max(),
            open_codex_questions,
        }
    }
}

/// What of a session list is worth keeping until the next launch.
///
/// A closed session is left out: its host is gone, so nothing could vouch for the row on the
/// next launch. A row built from a live process is left out for the opposite reason — nothing
/// about it is worth remembering, because the next launch looks for the process itself.
///
/// `awaiting` is the waits the engine has set aside, by session identifier. A wait under check
/// lives in memory only, so the file has to go on carrying it — see `remembered`.
pub fn records<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    awaiting: &BTreeMap<String, RememberedWait>,
) -> Vec<SessionSnapshot> {
    sessions
        .into_iter()
        .filter(|session| {
            session.phase != SessionPhase::SessionClosed && session.discovered_process.is_none()
        })
        .map(|session| remembered(session, awaiting.get(session.id())))
        .collect()
}

/// One session reduced to what outlives a restart.
///
/// Everything describing the session stays: it is a person's project, branch and model, and
/// none of that changes because this app was not running. Everything describing what the
/// session was *doing* goes. A session restored as working would come back with an empty
/// activity list and an age of however long the app was down — which is precisely the shape
/// `silence::is_unexplained` reports as a fault, so every restart would raise a warning over
/// every session that had been working.
///
/// `Disconnected` rather than `Idle` for the same reason spelled the other way: `Idle` claims
/// the session is at rest between turns, which nobody observed.
///
/// `awaiting` is a wait `SessionStateEngine::restore` has set aside for this session, if
/// there is one. The engine demotes such a row to `Disconnected` and holds the wait in memory
/// until the session's transcript answers for it — and the app writes its file inside that
/// window. Taking the demoted row at face value there would make the launch that exists to
/// bring the wait back the very thing that erased it, so while the question is open the file
/// keeps saying what it said before.
pub fn remembered(
    snapshot: &SessionSnapshot,
    awaiting: Option<&RememberedWait>,
) -> SessionSnapshot {
    let mut remembered = snapshot.clone();
    remembered.activities.clear();
    remembered.forget_codex_boundaries();
    remembered.rate_limit_reached_at = None;
    // What the last turn left running goes with them, for the same reason: the row draws that
    // list as something happening now, and after a restart nobody is left to correct it until
    // the session speaks again.
    remembered.background_work = None;
    remembered.monitoring_fault = None;
    // The transcript supplies Claude's per-request count. An older row with a percentage has
    // a cumulative count instead, so wait for the transcript to refresh it.
    if snapshot.source() == AgentSource::Claude
        && snapshot
            .context_telemetry
            .is_some_and(|telemetry| telemetry.used_percentage.is_some())
    {
        remembered.context_telemetry = None;
    }
    // A row is only ever built from a process while that process is running, and the next
    // launch decides that for itself. Cleared here as well as filtered by `records`, so a file
    // edited by hand cannot restore a row that claims to be a process nobody looked for.
    remembered.discovered_process = None;

    if let Some(awaiting) = awaiting {
        let mut questions = snapshot
            .pending_codex_questions()
            .cloned()
            .unwrap_or_default();
        for (question, asked_at) in &awaiting.codex_questions {
            if snapshot.can_track_codex_question(*asked_at) {
                questions.entry(question.clone()).or_insert(*asked_at);
            }
        }
        remembered.set_pending_codex_questions(Some(questions));
        remembered.phase = if awaiting.dialogs.is_empty() {
            SessionPhase::Disconnected
        } else {
            SessionPhase::WaitingForUser
        };
        remembered.set_awaited_dialogs(awaiting.dialogs.clone());
        return remembered;
    }

    // One phase is worth keeping, and the file keeps it as a question rather than as an
    // answer. A session waiting for a person is the one state that does not decay: it was true
    // when the app stopped, and nothing but that person can end it — which is also why it is
    // the state a restart most needs back, since no hook is coming to announce it again.
    //
    // `SessionStateEngine::restore` still refuses to claim it. This function says what the
    // file keeps; the engine says what a row may assert.
    if snapshot.phase != SessionPhase::WaitingForUser {
        remembered.phase = SessionPhase::Disconnected;
        remembered.clear_awaited();
    }
    remembered
}

/// Whether a remembered wait may be put back on the row.
///
/// No evidence is not weak evidence: a transcript that could not be found or read says
/// nothing, and a row must not claim a person is being waited for on the strength of a memory
/// alone. `false` is the answer that costs nothing — the row stays `no signal`, and the
/// session's next hook says what it is really doing.
pub fn wait_still_holds(wait: &RememberedWait, evidence: Option<&RememberedWaitEvidence>) -> bool {
    let Some(evidence) = evidence else {
        return false;
    };
    // One dialog still unanswered is enough: the session is waiting for its person until the
    // last of them is answered. A call that ended before the wait was observed is some earlier
    // call of the same identity, not an answer to this question.
    let still_unanswered = evidence.dialogs.iter().any(|dialog| {
        dialog
            .call_ended_at
            .is_none_or(|ended_at| ended_at < wait.observed_at)
    });
    still_unanswered
        && evidence
            .newest_interruption_at
            .is_none_or(|interrupted_at| interrupted_at < wait.observed_at)
}
