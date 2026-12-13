//! What a person can still do about a row, and when.
//!
//! The cases of `SessionPresenceTests` on the Swift side, under the same names;
//! `silence_and_freshness_agree_on_every_phase` is here alone, since Swift no longer holds the
//! silence rules. These two rules
//! used to live as statics on the row that drew them, reachable only through the `AppKit`
//! target. Here they are, being exercised without one.

mod support;

use agent_watch_core::freshness::{self, DEFAULT_DISCONNECT_AFTER};
use agent_watch_core::{
    AgentSource, Moment, MonitoringFault, RowDismissal, SessionMode, SessionPhase, SessionSnapshot,
    presence, silence,
};
use support::{moment, seconds, session};

fn now() -> Moment {
    moment(1_700_000_000)
}

/// Every phase there is, so a phase added later is checked without anybody listing it here.
fn all_phases() -> impl Iterator<Item = SessionPhase> {
    SessionPhase::ALL.into_iter()
}

fn snapshot(phase: SessionPhase) -> SessionSnapshot {
    session(AgentSource::Claude, SessionMode::Standard, phase, now())
}

/// Two rules answered the same question with their own switch, in opposite directions, and
/// nothing checked that they agreed. Now one of them is the definition — so this is what would
/// catch a phase classified one way here and the other way there.
#[test]
fn silence_and_freshness_agree_on_every_phase() {
    for phase in all_phases() {
        let mut row = snapshot(phase);
        row.phase = phase;
        assert_eq!(
            silence::is_expected(&row),
            !freshness::tracks_freshness(phase),
            "{phase:?} is classified differently by the two rules"
        );
    }
}

#[test]
fn a_row_the_app_will_never_revisit_on_its_own_can_be_dismissed_by_hand() {
    assert_eq!(
        presence::dismissal(&snapshot(SessionPhase::SessionClosed), now()),
        RowDismissal::Now
    );
    assert_eq!(
        presence::dismissal(&snapshot(SessionPhase::Disconnected), now()),
        RowDismissal::Now
    );

    // Waiting for a person is not tracked for freshness — an answer can take an hour — so
    // without the silence rule a session waiting on a completion that never came would blink
    // for attention with nothing able to clear it.
    assert_eq!(
        presence::dismissal(&snapshot(SessionPhase::WaitingForUser), now()),
        RowDismissal::NotOffered {
            until: now().after(DEFAULT_DISCONNECT_AFTER)
        }
    );
    let mut long_silent = snapshot(SessionPhase::WaitingForUser);
    long_silent.last_observed_at = now().before(DEFAULT_DISCONNECT_AFTER);
    assert_eq!(presence::dismissal(&long_silent, now()), RowDismissal::Now);

    // A fault waits out nothing: every case above waits because the app still believes the
    // row, and a fault is the app saying it does not.
    let mut faulted = snapshot(SessionPhase::Executing);
    faulted.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);
    assert_eq!(presence::dismissal(&faulted, now()), RowDismissal::Now);
}

/// The half of the answer the old `bool` could not carry: a row whose turn has ended offers
/// its `×` greyed, with the moment it starts working — and a row still live offers none at
/// all, `idle` included: resting between turns is not finished.
///
/// A limit is an ended turn like the other two, and no more than they are: offered, greyed,
/// and working only once the same silence has passed.
#[test]
fn a_row_that_is_over_but_still_held_says_when_its_button_starts_working() {
    for phase in [
        SessionPhase::Completed,
        SessionPhase::Failed,
        SessionPhase::RateLimited,
    ] {
        assert_eq!(
            presence::dismissal(&snapshot(phase), now()),
            RowDismissal::NotYet {
                at: now().after(DEFAULT_DISCONNECT_AFTER)
            },
            "{phase:?} is over, so the button is offered — greyed until then"
        );
    }

    for phase in [
        SessionPhase::Planning,
        SessionPhase::Executing,
        SessionPhase::WaitingForChildren,
        SessionPhase::WaitingForUser,
        SessionPhase::Idle,
    ] {
        assert_eq!(
            presence::dismissal(&snapshot(phase), now()),
            RowDismissal::NotOffered {
                until: now().after(DEFAULT_DISCONNECT_AFTER)
            },
            "{phase:?} is live work, and a button for it would promise something else"
        );
    }
}

/// Reaching a limit says nothing about whether anybody is coming back to the session, so its
/// row is closed by hand only after the silence every other ended turn waits out.
#[test]
fn a_limited_row_becomes_dismissible_only_after_the_silence() {
    let limited = snapshot(SessionPhase::RateLimited);
    let silence = DEFAULT_DISCONNECT_AFTER;
    assert_eq!(
        presence::dismissal(&limited, now()),
        RowDismissal::NotYet {
            at: now().after(silence)
        }
    );
    assert_eq!(
        presence::dismissal(&limited, now().after(silence).before(seconds(1))),
        RowDismissal::NotYet {
            at: now().after(silence)
        }
    );
    assert_eq!(
        presence::dismissal(&limited, now().after(silence)),
        RowDismissal::Now
    );
}

/// Every phase lands in exactly one of the three, and the two that mean "no button now" are
/// never the same answer — the whole point of splitting the old `bool` in two.
#[test]
fn every_phase_gets_one_of_the_three_answers() {
    for phase in all_phases() {
        let answer = presence::dismissal(&snapshot(phase), now());
        match answer {
            RowDismissal::Now => assert_eq!(
                answer.becomes_dismissible_at(),
                None,
                "{phase:?} already offers a working button"
            ),
            RowDismissal::NotYet { at } | RowDismissal::NotOffered { until: at } => {
                assert_eq!(at, now().after(DEFAULT_DISCONNECT_AFTER), "{phase:?}");
                assert_eq!(answer.becomes_dismissible_at(), Some(at), "{phase:?}");
            }
        }
    }
}
