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

    /// The moment a Windows file time names: hundreds of nanoseconds since the start of 1601 UTC,
    /// as `GetProcessTimes` and Claude Code's `procStart` there count, or `None` past what a
    /// moment holds.
    pub fn from_windows_file_time(ticks: u64) -> Option<Self> {
        /// Hundreds of nanoseconds from 1601-01-01 to 1970-01-01.
        const AT_UNIX_EPOCH: i64 = 116_444_736_000_000_000;
        let since_unix = i64::try_from(ticks).ok()?.checked_sub(AT_UNIX_EPOCH)?;
        Some(Self::from_unix_nanoseconds(since_unix.checked_mul(100)?))
    }

    /// The moment a count of milliseconds from the start of 1970 names, fractions of one
    /// included, or `None` when no moment here can hold it.
    pub fn from_unix_milliseconds(milliseconds: f64) -> Option<Self> {
        if !milliseconds.is_finite() {
            return None;
        }
        // The whole milliseconds and the fraction apart: a double holds either exactly, and
        // does not hold their product with a million — at today's dates it would be out by
        // up to 128 nanoseconds, and two moments that name one millisecond would differ.
        let whole = milliseconds.trunc();
        let fraction = ((milliseconds - whole) * 1_000_000.0).round();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number too large for the count stops at its end, where the \
                      multiplication below refuses it, and the other is below a million"
        )]
        let (whole, fraction) = (whole as i64, fraction as i64);
        whole
            .checked_mul(1_000_000)?
            .checked_add(fraction)
            .map(|nanoseconds| Self { nanoseconds })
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
        // The two ends of what a moment holds are further apart than a signed count reaches.
        (self.nanoseconds >= earlier.nanoseconds)
            .then(|| Duration::from_nanos(self.nanoseconds.abs_diff(earlier.nanoseconds)))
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

    /// The ends of what a moment holds are further apart than a signed count of nanoseconds
    /// reaches. The later one is still later: a row last heard from that long ago is old,
    /// not new.
    #[test]
    fn moments_as_far_apart_as_can_be_are_still_one_after_the_other() {
        let earliest = Moment::from_unix_nanoseconds(i64::MIN);
        let latest = Moment::from_unix_nanoseconds(i64::MAX);

        assert_eq!(
            latest.elapsed_since(earliest),
            Some(Duration::from_nanos(u64::MAX))
        );
        assert_eq!(earliest.elapsed_since(latest), None);
    }

    #[test]
    fn milliseconds_name_a_moment_only_inside_what_one_holds() {
        assert_eq!(
            Moment::from_unix_milliseconds(1_789_483_499_020.0),
            Some(Moment::from_unix_nanoseconds(1_789_483_499_020_000_000))
        );
        assert_eq!(
            Moment::from_unix_milliseconds(1_789_483_499_021.0),
            Some(Moment::from_unix_nanoseconds(1_789_483_499_021_000_000)),
            "a whole millisecond is that many nanoseconds exactly"
        );
        assert_eq!(
            Moment::from_unix_milliseconds(-1.5),
            Some(Moment::from_unix_nanoseconds(-1_500_000))
        );
        assert_eq!(
            Moment::from_unix_milliseconds(9_223_372_036_854.0),
            Some(Moment::from_unix_nanoseconds(9_223_372_036_854_000_000))
        );
        assert_eq!(Moment::from_unix_milliseconds(9_223_372_036_855.0), None);
        assert_eq!(Moment::from_unix_milliseconds(1e300), None);
        assert_eq!(Moment::from_unix_milliseconds(-1e300), None);
        assert_eq!(Moment::from_unix_milliseconds(f64::NAN), None);
        assert_eq!(Moment::from_unix_milliseconds(f64::INFINITY), None);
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
