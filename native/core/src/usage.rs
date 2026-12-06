//! How much of an account's allowance has been spent.
//!
//! Account-level, and deliberately apart from a session's context: no provider should be
//! presented as having a per-session quota it does not expose.

use crate::time::Moment;
use crate::wire::AgentSource;

/// How much of an account-level window has been spent, and when it starts again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsageWindow {
    pub used_percentage: f64,
    pub resets_at: Option<Moment>,
}

impl UsageWindow {
    /// The last second a reset may name: the end of the year 9999.
    const LAST_RESET_SECOND: f64 = 253_402_300_799.0;

    /// The moment a reset time names, when it is a whole number of seconds in a range a date
    /// can be: anything else is not a reset time, whatever wrote it.
    pub fn reset_date(unix_seconds: Option<f64>) -> Option<Moment> {
        let seconds = unix_seconds?;
        if seconds.fract() != 0.0 || !(1.0..=Self::LAST_RESET_SECOND).contains(&seconds) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number between 1 and the end of the year 9999"
        )]
        let whole = seconds as i64;
        Some(Moment::from_unix_seconds(whole))
    }
}

/// What one account is known to have spent, as of one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentUsageLimits {
    pub source: AgentSource,
    pub five_hour: Option<UsageWindow>,
    pub seven_day: Option<UsageWindow>,
    pub observed_at: Moment,
}
