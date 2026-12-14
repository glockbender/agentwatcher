//! What a person can still do about a row, and when.
//!
//! A statement about sessions rather than about views, so that the rule can be checked without
//! an application. Whether a click can reach a session is not asked here: every row answers a
//! click, and what one reaches is reported afterwards by whoever tried.

use crate::freshness::DEFAULT_DISCONNECT_AFTER;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::time::Moment;

/// What a person can still do about a row, and when.
///
/// Three answers rather than two, and the third is the one a `bool` could not give: a row that
/// is over but still held says so, with the moment its `×` starts working. Hiding the button
/// instead answered a question nobody asked — "is there a button?" — in place of the one a
/// person actually asks, which is "why can I not close this?".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowDismissal {
    /// By hand, now.
    Now,
    /// Offered, and greyed until this moment: the session has stopped, and the row is kept in
    /// case it speaks again.
    NotYet { at: Moment },
    /// Not offered at all until this moment. The session is at work or waiting for a person,
    /// and there is nothing here to dismiss — a button for it, greyed or not, would promise
    /// otherwise. Long enough silence still ends it, which is what the moment says.
    NotOffered { until: Moment },
}

impl RowDismissal {
    /// When this row's `×` starts working, or `None` because it already does.
    ///
    /// Carried on the answer so that a caller who has to wake up for the moment takes it from
    /// here rather than working it out again. The same arithmetic in two places is how a
    /// threshold changed in one of them leaves a timer firing at the wrong moment, with
    /// nothing to notice.
    pub const fn becomes_dismissible_at(self) -> Option<Moment> {
        match self {
            Self::Now => None,
            Self::NotYet { at } | Self::NotOffered { until: at } => Some(at),
        }
    }
}

/// What a person can do about this session's row at `now`.
///
/// A session the app will never revisit on its own needs a way out by hand. `closed` is
/// terminal. `no signal` is reversible in principle, but nothing sweeps it: freshness stops
/// tracking that phase and retention only retires closed sessions.
///
/// The third case is any phase at all once the session has been silent for longer than the
/// disconnect threshold. Freshness deliberately does not track `waiting for user` — a person
/// may take an hour to answer — so a session left waiting on a completion that never arrived
/// could otherwise sit at an urgent blinking lamp with nothing able to clear it. Half an hour
/// of total silence is enough to say nobody is coming.
///
/// The fourth is a row the app has stopped being sure of. Every case above waits out a
/// threshold because the app still believes what the row says; a fault is the app saying it
/// does not, and a person should not have to wait half an hour to clear a row that has already
/// announced it may be wrong.
///
/// A closed terminal is the fifth, and needs no threshold: its agent is hung on the way out
/// and cannot speak again, which the app has read off the process rather than inferred from a
/// silence.
///
/// Everything else splits by whether the session's turn has ended. A row whose turn has —
/// completed, failed, or stopped by a limit — is offered its button greyed, because the
/// question "why can I not close this?" is asked exactly there. A limit gets no more than
/// that: the session is still there and resumes with the next prompt, so reaching one does not
/// make it closable at once. Anything still live is offered nothing, `idle` included: resting
/// between turns is a session waiting for its person to type, and a button on a session that
/// started a moment ago is a control nobody was looking for.
pub fn dismissal(snapshot: &SessionSnapshot, now: Moment) -> RowDismissal {
    if matches!(
        snapshot.phase,
        SessionPhase::SessionClosed | SessionPhase::Disconnected | SessionPhase::TerminalClosed
    ) || snapshot.monitoring_fault.is_some()
    {
        return RowDismissal::Now;
    }
    let silent_until = silence_ends(snapshot);
    if now >= silent_until {
        return RowDismissal::Now;
    }
    if matches!(
        snapshot.phase,
        SessionPhase::Completed | SessionPhase::Failed | SessionPhase::RateLimited
    ) {
        RowDismissal::NotYet { at: silent_until }
    } else {
        RowDismissal::NotOffered {
            until: silent_until,
        }
    }
}

/// When a session has been silent long enough to say nobody is coming.
///
/// Two rules wait for this moment — the `×` above, and a session that never worked dropping
/// out of the active ones (`ordering::SessionBlock`) — and they are meant to be one. Written
/// once so that they stay one, and so a single timer for the first also serves the second.
pub fn silence_ends(snapshot: &SessionSnapshot) -> Moment {
    snapshot.last_observed_at.after(DEFAULT_DISCONNECT_AFTER)
}
