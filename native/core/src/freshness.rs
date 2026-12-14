//! How long ago a working session was last heard from, as a row shows it.
//!
//! A presentation-only measure. Neither `Quiet` nor `NoRecentActivity` changes a session's
//! phase: a quiet agent may still be doing legitimate long-running work. A much longer
//! threshold does change the phase, but that is `SessionStateEngine`'s and applies only to
//! sessions no watcher can vouch for — see `DEFAULT_DISCONNECT_AFTER`.

use std::time::Duration;

use crate::session::{SessionPhase, SessionSnapshot};
use crate::time::Moment;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionFreshness {
    Current,
    Quiet,
    NoRecentActivity,
}

pub const DEFAULT_QUIET_AFTER: Duration = Duration::from_secs(15);
pub const DEFAULT_STALE_AFTER: Duration = Duration::from_secs(60);

/// Deliberately far beyond the presentation thresholds above, and applied only to sessions no
/// watcher can vouch for.
///
/// It is not a claim that the session died. A single long build emits no hook while it runs,
/// so it will cross any threshold eventually; what the phase says is exactly what is known —
/// nothing has been heard — and one event brings the session straight back. Half an hour is
/// chosen so that ordinary long builds stay clear of it.
pub const DEFAULT_DISCONNECT_AFTER: Duration = Duration::from_mins(30);

/// How fresh a session looks at `now`. A stale threshold below the quiet one is no rule at
/// all, and answers `Current`.
pub fn evaluate(
    snapshot: &SessionSnapshot,
    now: Moment,
    quiet_after: Duration,
    stale_after: Duration,
) -> SessionFreshness {
    if stale_after < quiet_after || !tracks_freshness(snapshot.phase) {
        return SessionFreshness::Current;
    }
    match now.elapsed_since(snapshot.last_observed_at) {
        Some(elapsed) if elapsed >= stale_after => SessionFreshness::NoRecentActivity,
        Some(elapsed) if elapsed >= quiet_after => SessionFreshness::Quiet,
        _ => SessionFreshness::Current,
    }
}

/// Age is only worth showing where the session claims to be doing something: a phase that
/// explains its own quiet has nothing for a clock to add.
pub fn tracks_freshness(phase: SessionPhase) -> bool {
    phase.claims_work()
}
