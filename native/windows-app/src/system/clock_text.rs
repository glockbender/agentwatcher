//! A moment as the person's Windows writes it: the time of day without seconds, or the short
//! name of the weekday, in the region their settings name. The twin of Swift's
//! `widgetClockText`, which asks `DateFormatter` for `jmm` and `EEE`.

use agent_watch_core::time::Moment;
use agent_watch_core::widget_text::ClockText;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// What stands for a moment Windows would not write, so a line never ends in "till ".
const UNWRITTEN: &str = "?";

/// 1 January 1970 as Windows counts time: hundreds of nanoseconds since 1601.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;

/// `moment` in the local time zone, with the daylight saving in force at that moment.
pub fn clock_text(moment: Moment, style: ClockText) -> String {
    local_time(moment)
        .and_then(|time| written(&time, style))
        .unwrap_or_else(|| UNWRITTEN.to_owned())
}

/// `moment` as a date and a time of day without seconds, both in the region's short form.
pub fn date_and_time_text(moment: Moment) -> String {
    local_time(moment)
        .and_then(|time| {
            let clock = written(&time, ClockText::TimeOfDay)?;
            Some(format!("{} {clock}", short_date(&time)?))
        })
        .unwrap_or_else(|| UNWRITTEN.to_owned())
}

fn local_time(moment: Moment) -> Option<SYSTEMTIME> {
    let ticks = u64::try_from(moment.unix_nanoseconds() / 100 + UNIX_EPOCH_TICKS).ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the low half of the ticks, whose high half is beside it"
    )]
    let time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut universal = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: each call reads one structure and fills another, and all outlive the calls; no
    // time zone given means the one in force.
    unsafe {
        if FileTimeToSystemTime(&raw const time, &raw mut universal) == 0
            || SystemTimeToTzSpecificLocalTime(
                std::ptr::null(),
                &raw const universal,
                &raw mut local,
            ) == 0
        {
            return None;
        }
    }
    Some(local)
}

fn short_date(time: &SYSTEMTIME) -> Option<String> {
    let mut buffer = [0_u16; 64];
    // SAFETY: as in `written`.
    let length = unsafe {
        GetDateFormatEx(
            std::ptr::null(),
            DATE_SHORTDATE,
            time,
            std::ptr::null(),
            buffer.as_mut_ptr(),
            i32::try_from(buffer.len()).ok()?,
            std::ptr::null(),
        )
    };
    text_of(&buffer, length)
}

fn written(time: &SYSTEMTIME, style: ClockText) -> Option<String> {
    /// `ddd`, the short name of the day of the week, ended with a zero.
    const WEEKDAY: [u16; 4] = [b'd' as u16, b'd' as u16, b'd' as u16, 0];
    let mut buffer = [0_u16; 64];
    let room = i32::try_from(buffer.len()).ok()?;
    // SAFETY: no locale given means the person's own; the time and the picture outlive the
    // calls, and the length handed over is the buffer's.
    let length = unsafe {
        match style {
            ClockText::TimeOfDay => GetTimeFormatEx(
                std::ptr::null(),
                TIME_NOSECONDS,
                time,
                std::ptr::null(),
                buffer.as_mut_ptr(),
                room,
            ),
            ClockText::Weekday => GetDateFormatEx(
                std::ptr::null(),
                0,
                time,
                WEEKDAY.as_ptr(),
                buffer.as_mut_ptr(),
                room,
                std::ptr::null(),
            ),
        }
    };
    text_of(&buffer, length)
}

/// What Windows wrote into `buffer`: the length counts the zero at the end, and nothing written is
/// a length of 0.
fn text_of(buffer: &[u16], length: i32) -> Option<String> {
    let end = usize::try_from(length).ok()?.checked_sub(1)?;
    let text = String::from_utf16_lossy(buffer.get(..end)?);
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The region is the machine's, so the words are not pinned: what is, that a time names its
    /// minutes, which no time zone of today moves by less than a quarter, and that a week later
    /// is the same weekday and a day later another.
    #[test]
    fn a_time_names_its_minutes_and_a_weekday_comes_back_after_a_week() {
        // 15 January 2027, 08:00 UTC.
        let moment = Moment::from_unix_seconds(1_800_000_000);
        let time = clock_text(moment, ClockText::TimeOfDay);
        assert!(
            ["00", "15", "30", "45"]
                .iter()
                .any(|minutes| time.contains(minutes)),
            "{time}"
        );
        let day = Duration::from_hours(24);
        let weekday = |days: u32| clock_text(moment.after(day * days), ClockText::Weekday);
        assert_ne!(weekday(0), UNWRITTEN);
        assert_eq!(weekday(0), weekday(7));
        assert_ne!(weekday(0), weekday(1));
        // The date stands before the same time of day, and a day later is another date.
        let dated = date_and_time_text(moment);
        assert!(dated.ends_with(&format!(" {time}")), "{dated}");
        assert_ne!(dated, date_and_time_text(moment.after(day)));
    }

    /// The earliest moment the core can name still has a time in Windows; a day no calendar has
    /// is not written.
    #[test]
    fn the_earliest_moment_is_written_and_no_day_at_all_is_not() {
        assert!(local_time(Moment::from_unix_nanoseconds(i64::MIN)).is_some());
        assert_eq!(written(&SYSTEMTIME::default(), ClockText::Weekday), None);
    }
}
