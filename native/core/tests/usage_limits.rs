//! Plan limits can arrive from Claude Code's snapshot or a fresh query.
//!
//! The cases of `UsageLimitsMergeTests` on the Swift side, under the same names.

mod support;

use agent_watch_core::{AgentSource, AgentUsageLimits, Moment, SessionStateEngine, UsageWindow};
use support::{moment, seconds};

fn start() -> Moment {
    moment(1_800_000_000)
}

fn resets() -> Moment {
    start().after(seconds(3 * 60 * 60))
}

/// A report of the five-hour window alone.
fn limits(five_hour: f64, resets_at: Option<Moment>, at: Moment) -> AgentUsageLimits {
    AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour: Some(UsageWindow {
            used_percentage: five_hour,
            resets_at,
        }),
        seven_day: None,
        observed_at: at,
    }
}

fn five_hour(engine: &SessionStateEngine) -> Option<UsageWindow> {
    engine
        .usage_limits(AgentSource::Claude)
        .and_then(|limits| limits.five_hour)
}

fn seven_day(engine: &SessionStateEngine) -> Option<UsageWindow> {
    engine
        .usage_limits(AgentSource::Claude)
        .and_then(|limits| limits.seven_day)
}

#[test]
fn the_first_report_is_taken() {
    let mut engine = SessionStateEngine::new();

    assert!(engine.merge_usage_limits(limits(20.0, None, start())));
    assert_eq!(
        five_hour(&engine).map(|window| window.used_percentage),
        Some(20.0)
    );
}

#[test]
fn an_older_report_does_not_replace_a_newer_one() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(limits(30.0, None, start()));

    assert!(!engine.merge_usage_limits(limits(20.0, None, start().before(seconds(60)))));
    assert_eq!(
        five_hour(&engine).map(|window| window.used_percentage),
        Some(30.0)
    );
}

#[test]
fn a_newer_report_without_a_reset_time_keeps_the_known_one() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(limits(20.0, Some(resets()), start()));

    engine.merge_usage_limits(limits(25.0, None, start().after(seconds(60))));

    assert_eq!(
        five_hour(&engine),
        Some(UsageWindow {
            used_percentage: 25.0,
            resets_at: Some(resets()),
        })
    );
    assert_eq!(
        engine
            .usage_limits(AgentSource::Claude)
            .map(|limits| limits.observed_at),
        Some(start().after(seconds(60)))
    );
}

/// A window that has started again since says nothing about the new one's end.
#[test]
fn a_reset_time_already_passed_is_not_carried() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(limits(90.0, Some(resets()), start()));

    engine.merge_usage_limits(limits(2.0, None, resets().after(seconds(60))));

    assert_eq!(
        five_hour(&engine),
        Some(UsageWindow {
            used_percentage: 2.0,
            resets_at: None,
        })
    );
}

#[test]
fn a_window_a_newer_report_leaves_out_stays_until_it_resets() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour: Some(UsageWindow {
            used_percentage: 20.0,
            resets_at: Some(resets()),
        }),
        seven_day: Some(UsageWindow {
            used_percentage: 40.0,
            resets_at: Some(start().after(seconds(4 * 24 * 60 * 60))),
        }),
        observed_at: start(),
    });

    engine.merge_usage_limits(limits(25.0, None, start().after(seconds(60))));

    assert_eq!(
        seven_day(&engine).map(|window| window.used_percentage),
        Some(40.0)
    );
}

/// Not a case of `UsageLimitsMergeTests`: the other end of the case above. A window the newer
/// report leaves out has started again by then, and what was known was about the last one.
#[test]
fn a_window_a_newer_report_leaves_out_is_gone_once_it_has_reset() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour: Some(UsageWindow {
            used_percentage: 20.0,
            resets_at: Some(resets()),
        }),
        seven_day: Some(UsageWindow {
            used_percentage: 40.0,
            resets_at: Some(resets()),
        }),
        observed_at: start(),
    });

    engine.merge_usage_limits(limits(2.0, None, resets().after(seconds(60))));

    assert_eq!(seven_day(&engine), None);
}

/// Not a case of `UsageLimitsMergeTests`: each agent has an account of its own, and a report
/// about one says nothing about the other.
#[test]
fn the_limits_of_one_agent_leave_the_other_agents_alone() {
    let mut engine = SessionStateEngine::new();
    let of_codex = AgentUsageLimits {
        source: AgentSource::Codex,
        ..limits(70.0, Some(resets()), start())
    };
    engine.merge_usage_limits(limits(20.0, Some(resets()), start()));

    assert!(engine.merge_usage_limits(of_codex));
    assert!(engine.merge_usage_limits(limits(25.0, None, start().after(seconds(60)))));

    assert_eq!(engine.usage_limits(AgentSource::Codex), Some(&of_codex));
    assert_eq!(
        five_hour(&engine),
        Some(UsageWindow {
            used_percentage: 25.0,
            resets_at: Some(resets()),
        })
    );
}

#[test]
fn a_window_without_a_reset_time_is_not_kept_when_left_out() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour: Some(UsageWindow {
            used_percentage: 20.0,
            resets_at: None,
        }),
        seven_day: Some(UsageWindow {
            used_percentage: 40.0,
            resets_at: None,
        }),
        observed_at: start(),
    });

    engine.merge_usage_limits(limits(25.0, None, start().after(seconds(60))));

    assert_eq!(seven_day(&engine), None);
}

#[test]
fn the_same_report_again_changes_nothing() {
    let mut engine = SessionStateEngine::new();
    engine.merge_usage_limits(limits(20.0, Some(resets()), start()));

    assert!(!engine.merge_usage_limits(limits(20.0, Some(resets()), start())));
}

/// Not a case of `UsageLimitsMergeTests`: what a reset time has to be before it is taken for
/// a date at all.
#[test]
fn a_reset_time_is_a_whole_second_a_date_can_name() {
    assert_eq!(UsageWindow::reset_date(None), None);
    assert_eq!(
        UsageWindow::reset_date(Some(1.0)),
        Some(Moment::from_unix_seconds(1))
    );
    assert_eq!(
        UsageWindow::reset_date(Some(253_402_300_799.0)),
        Some(Moment::from_unix_seconds(253_402_300_799))
    );
    for refused in [
        0.0,
        -1.0,
        1.5,
        1_700_000_000.25,
        253_402_300_800.0,
        f64::NAN,
        f64::INFINITY,
    ] {
        assert_eq!(UsageWindow::reset_date(Some(refused)), None, "{refused}");
    }
}
