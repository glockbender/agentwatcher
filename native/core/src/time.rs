//! A moment something was observed at.
//!
//! This crate reads no clock: every moment is handed in by whoever heard the event or read the
//! record. What the rules here need of one is an order — "not older than what the row already
//! knows" — and a distance, and nothing else.

use std::time::Duration;

/// A point in time, counted in nanoseconds from the start of 1970 UTC.
///
/// A whole number rather than seconds with a fraction, so that two moments are equal or
/// ordered and never neither. A nanosecond is finer than the clock the Swift app reads, so two
/// moments that differ there differ here, the same way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment {
    nanoseconds: i64,
}

impl Moment {
    pub const fn from_unix_nanoseconds(nanoseconds: i64) -> Self {
        Self { nanoseconds }
    }

    pub const fn from_unix_seconds(seconds: i64) -> Self {
        Self {
            nanoseconds: seconds.saturating_mul(1_000_000_000),
        }
    }

    pub const fn unix_nanoseconds(self) -> i64 {
        self.nanoseconds
    }

    /// This moment, later by `duration`.
    #[must_use]
    pub fn after(self, duration: Duration) -> Self {
        Self {
            nanoseconds: self.nanoseconds.saturating_add(nanoseconds_in(duration)),
        }
    }

    /// This moment, earlier by `duration`.
    #[must_use]
    pub fn before(self, duration: Duration) -> Self {
        Self {
            nanoseconds: self.nanoseconds.saturating_sub(nanoseconds_in(duration)),
        }
    }

    /// How long after `earlier` this moment is, or `None` when it is not after it at all.
    pub fn elapsed_since(self, earlier: Self) -> Option<Duration> {
        let nanoseconds = self.nanoseconds.checked_sub(earlier.nanoseconds)?;
        u64::try_from(nanoseconds).ok().map(Duration::from_nanos)
    }
}

fn nanoseconds_in(duration: Duration) -> i64 {
    i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_ordered_and_moved_by_a_distance() {
        let start = Moment::from_unix_seconds(1_000);
        let later = start.after(Duration::from_millis(1_500));

        assert!(later > start);
        assert_eq!(later.unix_nanoseconds(), 1_001_500_000_000);
        assert_eq!(later.before(Duration::from_millis(1_500)), start);
        assert_eq!(
            later.elapsed_since(start),
            Some(Duration::from_millis(1_500))
        );
        assert_eq!(start.elapsed_since(start), Some(Duration::ZERO));
        assert_eq!(start.elapsed_since(later), None, "not after it at all");
    }

    #[test]
    fn a_distance_past_the_end_of_the_count_stops_there() {
        let end = Moment::from_unix_nanoseconds(i64::MAX);

        assert_eq!(end.after(Duration::from_secs(1)), end);
        assert_eq!(Moment::from_unix_seconds(i64::MAX), end);
        assert_eq!(
            Moment::from_unix_seconds(0).after(Duration::MAX),
            end,
            "a distance longer than the count holds"
        );
    }
}
