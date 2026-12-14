//! How long ago a working session was last heard from, as a row shows it.
//!
//! The cases of `SessionFreshnessTests` on the Swift side, under the same names.

mod support;

use agent_watch_core::freshness::{self, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER};
use agent_watch_core::{Moment, SessionFreshness, SessionPhase, SessionSnapshot};
use support::{claude_session, moment, seconds};

fn start() -> Moment {
    moment(1_000)
}

fn snapshot(phase: SessionPhase) -> SessionSnapshot {
    claude_session(phase, start())
}

/// How fresh the session looks `count` seconds after it was last heard from, by the thresholds
/// a row uses when none are named.
fn freshness_after(session: &SessionSnapshot, count: u64) -> SessionFreshness {
    freshness::evaluate(
        session,
        start().after(seconds(count)),
        DEFAULT_QUIET_AFTER,
        DEFAULT_STALE_AFTER,
    )
}

#[test]
fn working_session_transitions_from_current_to_quiet_then_no_recent_activity() {
    let session = snapshot(SessionPhase::Executing);

    assert_eq!(freshness_after(&session, 14), SessionFreshness::Current);
    assert_eq!(freshness_after(&session, 15), SessionFreshness::Quiet);
    assert_eq!(
        freshness_after(&session, 60),
        SessionFreshness::NoRecentActivity
    );
}

#[test]
fn user_and_completed_states_never_become_stale() {
    for phase in [
        SessionPhase::WaitingForUser,
        SessionPhase::Completed,
        SessionPhase::SessionClosed,
    ] {
        assert_eq!(
            freshness_after(&snapshot(phase), 600),
            SessionFreshness::Current
        );
    }
}
