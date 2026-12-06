//! Whether a session's quiet is accounted for.
//!
//! A monitor that goes quiet is telling you one of two very different things: the work ended,
//! or it has lost track. This is the rule that separates them. A second rule beside it,
//! `may_end_without_a_hook`, decides when there is any point reading a transcript — and the
//! two are not the same question.

use std::time::Duration;

use crate::session::{MonitoringFault, SessionPhase, SessionSnapshot};
use crate::time::Moment;

/// Three minutes. A turn spent thinking rather than calling anything is real and can run
/// long, so the threshold is set well past what that takes.
///
/// It still does not cover the longest silent call there is, a consultation with a stronger
/// reviewer, and that is deliberate: it delays the warning rather than abolishing it, because
/// a threshold past every honest pause never reports a real loss either.
pub const DEFAULT_UNEXPLAINED_AFTER: Duration = Duration::from_secs(180);

/// True when the phase itself says why nothing is happening.
///
/// The turn ended, a person is being waited for, the session is closed or lost, or it is at
/// rest between turns. Quiet there is nobody's fault, and a timer has nothing to wake for on
/// its account.
pub fn is_expected(snapshot: &SessionSnapshot) -> bool {
    !snapshot.phase.claims_work()
}

/// True when the quiet might end with no hook announcing it — the reason a transcript is read
/// at all.
///
/// A session claiming work can be interrupted, and a call of its can succeed, with no
/// registered hook saying so. A session waiting for a person can lose its dialog the same way:
/// a dismissed permission prompt fires nothing. Its quiet is still no fault (`is_expected`),
/// and still worth a look.
///
/// Everything else — at rest, completed, failed, lost, closed — changes only by a hook, and
/// reading its file would be polling in the resting state.
pub fn may_end_without_a_hook(snapshot: &SessionSnapshot) -> bool {
    snapshot.phase.claims_work() || snapshot.phase == SessionPhase::WaitingForUser
}

/// True when a session's quiet is accounted for by nothing at all.
///
/// The open activities are what make this usable. A long build is silent for minutes and is
/// completely explained — the shell call it is running is right there in the session's own
/// list — so silence only becomes a fault when the phase claims work and the list is empty.
///
/// The threshold measures from the last thing observed from either source, so a session whose
/// hooks have stopped but whose transcript is still being read stays quiet here. A threshold
/// of nothing reports nothing.
pub fn is_unexplained(snapshot: &SessionSnapshot, now: Moment, after: Duration) -> bool {
    if after.is_zero() || is_expected(snapshot) || !snapshot.activities.is_empty() {
        return false;
    }
    now.elapsed_since(snapshot.last_observed_at)
        .is_some_and(|quiet_for| quiet_for >= after)
}

/// Whether a session's quiet should be reported as a fault this moment, and the order the
/// reasons not to report it are asked in.
///
/// - `already_faulted`: the reading itself reported a problem. That wins: it says why nothing
///   is known, which is a better answer than saying nothing is known.
/// - `saw_fresh_record`: something was read for this session this moment. The snapshot is one
///   publish old, so a session just heard from still looks as quiet as it was a tick ago.
/// - `is_being_read`: a file for this session is in hand. Without one nothing is being read at
///   all, and the age stops moving for that reason alone; calling that silence would replace
///   the honest complaint already on the row with a wrong one.
pub fn fault(
    snapshot: &SessionSnapshot,
    already_faulted: bool,
    saw_fresh_record: bool,
    is_being_read: bool,
    now: Moment,
    after: Duration,
) -> Option<MonitoringFault> {
    if already_faulted || saw_fresh_record || !is_being_read {
        return None;
    }
    is_unexplained(snapshot, now, after).then_some(MonitoringFault::UnexplainedSilence)
}
