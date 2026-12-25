//! The account's Codex quota as one chat's transcript last recorded it: the `rate_limits` Codex
//! writes into a `token_count` event.
//!
//! Only the default `codex` limit is taken, and of its windows only the five-hour and the
//! seven-day one, the two the widget shows. The chat's own token total comes with it, for the
//! profiles page. Reading the tail and deciding which folder is the default one are the caller's.
//!
//! A record is read whole or not at all, as Swift's `Decodable` read it before the rule moved here: a field of the wrong
//! type anywhere in the parts read costs the record, not just the field. How Swift takes a whole
//! number written as a float, or a fraction, was probed on a Mac (`Fixtures/CodexQuota`).

use serde::Deserialize;

use crate::time::Moment;
use crate::transcript_reader::timestamp;
use crate::usage::{AgentUsageLimits, UsageWindow};
use crate::wire::AgentSource;

/// One dated reading of the default Codex quota, from one chat.
#[derive(Debug, Clone, PartialEq)]
pub struct CodexProfileUsage {
    pub limits: AgentUsageLimits,
    /// The chat's own total, never the account's. `None` when not recorded or below zero.
    pub chat_tokens: Option<i64>,
    pub session_label: String,
}

const QUOTA_KEY: &[u8] = b"\"rate_limits\"";
const FIVE_HOURS_IN_MINUTES: i64 = 300;
const SEVEN_DAYS_IN_MINUTES: i64 = 10_080;

/// The newest reading in `tail`, a run of the transcript's lines. Of readings with the same
/// moment the later line wins.
pub fn latest_in_tail(tail: &[u8], session_label: &str) -> Option<CodexProfileUsage> {
    if !contains(tail, QUOTA_KEY) {
        return None;
    }
    let mut newest: Option<CodexProfileUsage> = None;
    for line in tail
        .split(|&byte| byte == b'\n')
        .filter(|line| contains(line, QUOTA_KEY))
    {
        let Some(reading) = reading(line, session_label) else {
            continue;
        };
        if newest
            .as_ref()
            .is_none_or(|held| held.limits.observed_at <= reading.limits.observed_at)
        {
            newest = Some(reading);
        }
    }
    newest
}

/// Which of several chats' readings of one account is taken, by its place: the newest, and the
/// first of those with the same moment.
pub fn newest_reading(observed_at: impl IntoIterator<Item = Moment>) -> Option<usize> {
    let mut newest: Option<(usize, Moment)> = None;
    for (place, moment) in observed_at.into_iter().enumerate() {
        if newest.is_none_or(|(_, held)| held < moment) {
            newest = Some((place, moment));
        }
    }
    newest.map(|(place, _)| place)
}

fn reading(line: &[u8], session_label: &str) -> Option<CodexProfileUsage> {
    let record: Record = serde_json::from_slice(line).ok()?;
    if record.kind != "event_msg" || record.payload.kind != "token_count" {
        return None;
    }
    let limits = record.payload.rate_limits?;
    if limits.limit_id.as_deref().is_some_and(|id| id != "codex") {
        return None;
    }
    let observed_at = timestamp(&record.timestamp)?;
    let windows = [limits.primary, limits.secondary];
    let window = |minutes: i64| {
        windows
            .iter()
            .flatten()
            .find(|window| window.window_minutes == Some(WholeNumber(minutes)))
            .and_then(RateWindow::usage)
    };
    let five_hour = window(FIVE_HOURS_IN_MINUTES);
    let seven_day = window(SEVEN_DAYS_IN_MINUTES);
    if five_hour.is_none() && seven_day.is_none() {
        return None;
    }
    let chat_tokens = record
        .payload
        .info
        .and_then(|info| info.total_token_usage)
        .and_then(|tokens| tokens.total_tokens)
        .map(|WholeNumber(tokens)| tokens)
        .filter(|&tokens| tokens >= 0);
    Some(CodexProfileUsage {
        limits: AgentUsageLimits {
            source: AgentSource::Codex,
            five_hour,
            seven_day,
            observed_at,
        },
        chat_tokens,
        session_label: session_label.to_owned(),
    })
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: String,
    timestamp: String,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    rate_limits: Option<Limits>,
    info: Option<Info>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Tokens>,
}

#[derive(Deserialize)]
struct Tokens {
    total_tokens: Option<WholeNumber>,
}

/// A number as `JSONDecoder` reads one into an `Int`: `300.0` and `3e2` are 300, and a fraction
/// or one past the largest is refused, which costs the record. A number too long for an `f64` is
/// rounded where Swift keeps every digit: past 2^53 with a decimal point, or below the smallest
/// `i64`. No token count or window comes near.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(try_from = "serde_json::Number")]
struct WholeNumber(i64);

impl TryFrom<serde_json::Number> for WholeNumber {
    type Error = &'static str;

    fn try_from(number: serde_json::Number) -> Result<Self, Self::Error> {
        /// Two to the power of 63, the first number past the largest `i64`.
        const LIMIT: f64 = 9_223_372_036_854_775_808.0;
        if let Some(whole) = number.as_i64() {
            return Ok(Self(whole));
        }
        let value = number.as_f64().ok_or("not a number")?;
        if value.fract() != 0.0 || !(-LIMIT..LIMIT).contains(&value) {
            return Err("not a whole number of this size");
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number within the limits, both checked above"
        )]
        let whole = value as i64;
        Ok(Self(whole))
    }
}

#[derive(Deserialize)]
struct Limits {
    limit_id: Option<String>,
    primary: Option<RateWindow>,
    secondary: Option<RateWindow>,
}

#[derive(Deserialize)]
struct RateWindow {
    used_percent: f64,
    window_minutes: Option<WholeNumber>,
    resets_at: Option<f64>,
}

impl RateWindow {
    /// A share outside 0–100 is no reading of this window.
    fn usage(&self) -> Option<UsageWindow> {
        (0.0..=100.0)
            .contains(&self.used_percent)
            .then(|| UsageWindow {
                used_percentage: self.used_percent,
                resets_at: UsageWindow::reset_date(self.resets_at),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Moment;

    fn line(
        timestamp: &str,
        limit_id: &str,
        primary: &str,
        secondary: &str,
        tokens: &str,
    ) -> String {
        format!(
            r#"{{"type":"event_msg","timestamp":"{timestamp}","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{tokens}}}}},"rate_limits":{{{limit_id}"primary":{primary},"secondary":{secondary}}}}}}}"#
        )
    }

    const FIVE: &str = r#"{"used_percent":12.5,"window_minutes":300,"resets_at":1800003600}"#;
    const SEVEN: &str = r#"{"used_percent":40,"window_minutes":10080,"resets_at":1800500000}"#;

    #[test]
    fn the_newest_default_reading_wins_with_both_windows_and_the_chat_s_tokens() {
        let tail = [
            line("2027-01-15T08:00:00Z", "", FIVE, SEVEN, "100"),
            line(
                "2027-01-15T08:10:00.250Z",
                r#""limit_id":"codex","#,
                SEVEN,
                FIVE,
                "250",
            ),
            line(
                "2027-01-15T08:20:00Z",
                r#""limit_id":"other","#,
                FIVE,
                SEVEN,
                "999",
            ),
            "not json \"rate_limits\"".to_owned(),
        ]
        .join("\n");
        let reading = latest_in_tail(tail.as_bytes(), "label").expect("a reading");
        assert_eq!(
            reading.limits.observed_at,
            Moment::from_unix_milliseconds(1_800_000_600_250.0).unwrap()
        );
        assert_eq!(
            reading.limits.five_hour,
            Some(UsageWindow {
                used_percentage: 12.5,
                resets_at: Some(Moment::from_unix_seconds(1_800_003_600)),
            })
        );
        assert_eq!(
            reading.limits.seven_day,
            Some(UsageWindow {
                used_percentage: 40.0,
                resets_at: Some(Moment::from_unix_seconds(1_800_500_000)),
            })
        );
        assert_eq!(reading.chat_tokens, Some(250));
        assert_eq!(reading.session_label, "label");
    }

    #[test]
    fn a_reading_without_either_window_or_out_of_range_is_none() {
        let hourly = r#"{"used_percent":5,"window_minutes":60}"#;
        let over = r#"{"used_percent":101,"window_minutes":300}"#;
        let tail = [
            line("2027-01-15T08:00:00Z", "", hourly, "null", "1"),
            line("2027-01-15T08:00:00Z", "", over, "null", "1"),
        ]
        .join("\n");
        assert_eq!(latest_in_tail(tail.as_bytes(), "label"), None);
    }

    #[test]
    fn a_field_of_the_wrong_type_costs_the_record_and_negative_tokens_are_dropped() {
        let wrong = line("2027-01-15T08:30:00Z", r#""limit_id":7,"#, FIVE, SEVEN, "1");
        let negative = line("2027-01-15T08:00:00Z", "", FIVE, "null", "-3");
        let reading = latest_in_tail(format!("{negative}\n{wrong}").as_bytes(), "label").unwrap();
        assert_eq!(
            reading.limits.observed_at,
            Moment::from_unix_seconds(1_800_000_000)
        );
        assert_eq!(reading.chat_tokens, None);
        assert_eq!(reading.limits.seven_day, None);
    }

    #[test]
    fn of_two_readings_at_the_same_moment_the_later_line_wins() {
        let tail = [
            line("2027-01-15T08:00:00Z", "", FIVE, "null", "1"),
            line("2027-01-15T08:00:00Z", "", SEVEN, "null", "2"),
        ]
        .join("\n");
        let reading = latest_in_tail(tail.as_bytes(), "label").unwrap();
        assert_eq!(reading.chat_tokens, Some(2));
    }

    #[test]
    fn a_tail_without_the_key_is_not_parsed() {
        assert_eq!(latest_in_tail(b"{\"type\":\"event_msg\"}", "label"), None);
    }
}
