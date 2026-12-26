//! Claude's plan limits from `.claude.json` and from a `get_usage` reply, and when to ask.
//!
//! `ClaudeUsageRulesTests` holds what crosses the bridge to the Mac app.

use std::time::Duration;

use agent_watch_core::claude_usage::{self, CLOCK_TOLERANCE, MAXIMUM_AGE};
use agent_watch_core::{
    AgentSource, AgentUsageLimits, ClaudeUsageProbePolicy, ClaudeUsageReply, Moment, UsageWindow,
};

const ACCOUNT: &str = "11111111-2222-3333-4444-555555555555";
const DEFAULT_FIVE_HOUR: &str =
    r#"{"utilization":18,"resets_at":"2026-11-20T22:29:59.750056+00:00","limit_dollars":null}"#;

fn fetched_at() -> Moment {
    Moment::from_unix_milliseconds(1_795_210_525_765.0).expect("a moment")
}

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn config_file(signed_in: Option<&str>, five_hour: &str) -> Vec<u8> {
    let signed_in = signed_in.unwrap_or(ACCOUNT);
    format!(
        r#"{{
  "numStartups": 412,
  "oauthAccount": {{"accountUuid": "{signed_in}"}},
  "cachedUsageUtilization": {{
    "fetchedAtMs": 1795210525765,
    "accountUuid": "{ACCOUNT}",
    "utilization": {{
      "five_hour": {five_hour},
      "seven_day": {{"utilization": 3, "resets_at": "2026-11-27T19:00:00+00:00"}},
      "seven_day_opus": null,
      "amber_gauge": null
    }}
  }}
}}"#
    )
    .into_bytes()
}

fn default_config_file() -> Vec<u8> {
    config_file(None, DEFAULT_FIVE_HOUR)
}

fn reply(body: &str) -> Vec<u8> {
    format!(
        r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"r-1","response":{body}}}}}"#
    )
    .into_bytes()
}

fn window(used_percentage: f64, resets_at: Option<i64>) -> UsageWindow {
    UsageWindow {
        used_percentage,
        resets_at: resets_at.map(Moment::from_unix_seconds),
    }
}

// The snapshot in .claude.json

#[test]
fn reads_both_windows_with_their_reset_times_as_of_the_fetch() {
    let limits = claude_usage::limits_in_config_file(
        &default_config_file(),
        fetched_at().after(seconds(120)),
    )
    .expect("limits");

    assert_eq!(limits.source, AgentSource::Claude);
    assert_eq!(limits.observed_at, fetched_at());
    assert_eq!(limits.five_hour, Some(window(18.0, Some(1_795_213_799))));
    assert_eq!(limits.seven_day, Some(window(3.0, Some(1_795_806_000))));
}

#[test]
fn a_snapshot_past_an_hour_is_not_trusted() {
    let now = fetched_at().after(MAXIMUM_AGE + seconds(1));
    assert_eq!(
        claude_usage::limits_in_config_file(&default_config_file(), now),
        None
    );
}

/// A clock that ran backwards is no reason to call an old figure new.
#[test]
fn a_snapshot_far_in_the_future_is_not_trusted() {
    let now = fetched_at().before(CLOCK_TOLERANCE + seconds(1));
    assert_eq!(
        claude_usage::limits_in_config_file(&default_config_file(), now),
        None
    );
}

/// The file is read right after Claude Code writes it; the moment the app took for "now" can
/// be a little earlier than the fetch.
#[test]
fn a_snapshot_moments_ahead_of_the_clock_is_read() {
    let now = fetched_at().before(seconds(5));
    assert!(claude_usage::limits_in_config_file(&default_config_file(), now).is_some());
}

/// Claude Code drops a snapshot of another account on its own next read; until then the file
/// still holds it.
#[test]
fn a_snapshot_of_another_account_is_not_read() {
    let data = config_file(
        Some("99999999-2222-3333-4444-555555555555"),
        DEFAULT_FIVE_HOUR,
    );
    assert_eq!(
        claude_usage::limits_in_config_file(&data, fetched_at()),
        None
    );
}

#[test]
fn a_file_caught_mid_write_is_not_read() {
    let data = default_config_file();
    assert_eq!(
        claude_usage::limits_in_config_file(&data[..data.len() / 2], fetched_at()),
        None
    );
}

#[test]
fn a_file_without_a_snapshot_is_not_read() {
    assert_eq!(
        claude_usage::limits_in_config_file(br#"{"numStartups":3}"#, fetched_at()),
        None
    );
}

#[test]
fn a_window_spent_past_its_limit_reads_as_full() {
    let data = config_file(None, r#"{"utilization":104,"resets_at":null}"#);
    let limits = claude_usage::limits_in_config_file(&data, fetched_at()).expect("limits");
    assert_eq!(limits.five_hour, Some(window(100.0, None)));
}

#[test]
fn a_window_the_server_left_empty_is_left_out() {
    let data = config_file(None, "null");
    let limits = claude_usage::limits_in_config_file(&data, fetched_at()).expect("limits");
    assert_eq!(limits.five_hour, None);
    assert!(limits.seven_day.is_some());
}

// The get_usage reply

#[test]
fn the_request_is_one_line_asking_only_for_the_limits() {
    let data = claude_usage::request("r-1");
    assert_eq!(data.last(), Some(&b'\n'));
    assert!(!data[..data.len() - 1].contains(&b'\n'));
    let message: serde_json::Value = serde_json::from_slice(&data).expect("JSON");
    assert_eq!(message["type"], "control_request");
    assert_eq!(message["request_id"], "r-1");
    assert_eq!(message["request"]["subtype"], "get_usage");
    // Without it Claude Code scans every transcript of the last seven days.
    assert_eq!(message["request"]["skip_behaviors"], true);
}

#[test]
fn a_reply_with_limits_is_read_as_of_its_arrival() {
    let arrived = fetched_at().after(seconds(5));
    let line = reply(
        r#"{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":21,"resets_at":"2026-11-20T22:29:59.750056+00:00"},"seven_day":null}}"#,
    );

    assert_eq!(
        claude_usage::reply(&line, "r-1", arrived),
        ClaudeUsageReply::Limits(AgentUsageLimits {
            source: AgentSource::Claude,
            five_hour: Some(window(21.0, Some(1_795_213_799))),
            seven_day: None,
            observed_at: arrived,
        })
    );
}

#[test]
fn a_sign_in_without_plan_limits_is_said_so() {
    let line = reply(r#"{"rate_limits_available":false,"rate_limits":null}"#);
    assert_eq!(
        claude_usage::reply(&line, "r-1", fetched_at()),
        ClaudeUsageReply::NoPlanLimits
    );
}

#[test]
fn a_refusal_is_said_so() {
    let line = br#"{"type":"control_response","response":{"subtype":"error","request_id":"r-1","error":"Unsupported control request subtype: get_usage"}}"#;
    assert_eq!(
        claude_usage::reply(line, "r-1", fetched_at()),
        ClaudeUsageReply::Refused
    );
}

/// Offline, or held back after a 429: Claude Code still answers `success`, with no limits. That
/// is no reason to stop asking.
#[test]
fn a_reply_without_limits_this_time_is_temporary() {
    let line = reply(r#"{"rate_limits_available":true,"rate_limits":null}"#);
    assert_eq!(
        claude_usage::reply(&line, "r-1", fetched_at()),
        ClaudeUsageReply::UnavailableNow
    );
}

#[test]
fn a_reply_of_an_unknown_shape_is_said_so() {
    for body in [
        r#"{"rate_limits_available":true,"rate_limits":{"five_hour":null,"seven_day":null}}"#,
        r#"{"plan":{"usage":[]}}"#,
        r#""text""#,
    ] {
        assert_eq!(
            claude_usage::reply(&reply(body), "r-1", fetched_at()),
            ClaudeUsageReply::UnknownShape,
            "{body}"
        );
    }
}

#[test]
fn a_reply_to_another_request_is_not_this_one() {
    let line =
        reply(r#"{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":21}}}"#);
    assert_eq!(
        claude_usage::reply(&line, "r-2", fetched_at()),
        ClaudeUsageReply::Unrecognised
    );
}

#[test]
fn other_output_is_not_a_reply() {
    let line = br#"{"type":"system","subtype":"init"}"#;
    assert_eq!(
        claude_usage::reply(line, "r-1", fetched_at()),
        ClaudeUsageReply::Unrecognised
    );
}

// When to ask

fn start() -> Moment {
    Moment::from_unix_seconds(1_800_000_000)
}

#[test]
fn asks_when_claude_works_and_nothing_recent_is_known() {
    assert!(ClaudeUsageProbePolicy::new().should_probe(start(), None, true));
}

#[test]
fn never_asks_while_no_claude_session_works() {
    assert!(!ClaudeUsageProbePolicy::new().should_probe(start(), None, false));
}

#[test]
fn does_not_ask_while_what_is_known_is_recent() {
    let known = start().before(ClaudeUsageProbePolicy::INTERVAL.saturating_sub(seconds(1)));
    assert!(!ClaudeUsageProbePolicy::new().should_probe(start(), Some(known), true));
}

/// A run that failed is an attempt too: the next tick, fifteen seconds later, must not start
/// another.
#[test]
fn an_attempt_holds_the_next_one_for_the_whole_interval() {
    let mut policy = ClaudeUsageProbePolicy::new();
    policy.record_attempt(start());

    let just_before = start().after(ClaudeUsageProbePolicy::INTERVAL.saturating_sub(seconds(1)));
    assert!(!policy.should_probe(just_before, None, true));
    let after = start().after(ClaudeUsageProbePolicy::INTERVAL);
    assert!(policy.should_probe(after, None, true));
}

#[test]
fn a_stopped_policy_asks_again_only_once_resumed() {
    let mut policy = ClaudeUsageProbePolicy::new();
    policy.record_attempt(start());
    policy.stop();
    let much_later = start().after(seconds(24 * 60 * 60));
    assert!(!policy.should_probe(much_later, None, true));
    policy.resume();
    assert!(!policy.should_probe(start().after(seconds(60)), None, true));
    assert!(policy.should_probe(much_later, None, true));
}

/// Both ends of the window a snapshot is trusted in are inside it.
#[test]
fn a_snapshot_at_either_end_of_its_window_is_read() {
    for now in [
        fetched_at().after(MAXIMUM_AGE),
        fetched_at().before(CLOCK_TOLERANCE),
    ] {
        assert!(
            claude_usage::limits_in_config_file(&default_config_file(), now).is_some(),
            "{now:?}"
        );
    }
}

/// The Swift app compares the two identifiers as they are, missing ones included: a file with
/// neither the sign-in nor the snapshot's account is read.
#[test]
fn a_snapshot_without_any_account_is_read() {
    let data = br#"{"cachedUsageUtilization":{"fetchedAtMs":1795210525765,"utilization":{"seven_day":{"utilization":3}}}}"#;
    let limits = claude_usage::limits_in_config_file(data, fetched_at()).expect("limits");
    assert_eq!(limits.seven_day, Some(window(3.0, None)));
}

/// What was known more recently than an interval ago holds the next run, however long ago the
/// last attempt was; and what is dated after now is recent.
#[test]
fn what_is_known_holds_the_next_run_whatever_the_last_attempt() {
    let mut policy = ClaudeUsageProbePolicy::new();
    policy.record_attempt(start().before(seconds(24 * 60 * 60)));
    let known = start().before(ClaudeUsageProbePolicy::INTERVAL.saturating_sub(seconds(1)));
    assert!(!policy.should_probe(start(), Some(known), true));
    assert!(!policy.should_probe(start(), Some(start().after(seconds(1))), true));
    assert!(policy.should_probe(
        start(),
        Some(start().before(ClaudeUsageProbePolicy::INTERVAL)),
        true
    ));
}

/// A reset time is read without its fraction, written or not, and a time that is not one is
/// left out while the window stays.
#[test]
fn a_reset_time_is_read_to_the_second() {
    for (written, expected) in [
        ("2026-11-20T22:29:59.750056+00:00", Some(1_795_213_799)),
        ("2026-11-20T22:29:59+00:00", Some(1_795_213_799)),
        ("2026-11-20T23:29:59.1+01:00", Some(1_795_213_799)),
        ("tomorrow", None),
    ] {
        let data = config_file(
            None,
            &format!(r#"{{"utilization":18,"resets_at":"{written}"}}"#),
        );
        let limits = claude_usage::limits_in_config_file(&data, fetched_at()).expect("limits");
        assert_eq!(limits.five_hour, Some(window(18.0, expected)), "{written}");
    }
}

/// A dot with no digits after it is not a fraction, and stays in the text the date is read
/// from: such a reset time is none.
#[test]
fn a_dot_without_digits_is_no_fraction() {
    let data = config_file(
        None,
        r#"{"utilization":18,"resets_at":"2026-11-20T22:29:59.+00:00"}"#,
    );
    let limits = claude_usage::limits_in_config_file(&data, fetched_at()).expect("limits");
    assert_eq!(limits.five_hour, Some(window(18.0, None)));
}

/// A share below nothing is no share: the window is left out, and the other one stays.
#[test]
fn a_window_with_a_negative_share_is_left_out() {
    let data = config_file(None, r#"{"utilization":-1}"#);
    let limits = claude_usage::limits_in_config_file(&data, fetched_at()).expect("limits");
    assert_eq!(limits.five_hour, None);
    assert!(limits.seven_day.is_some());
}

/// A line that answers this request by its identifier is still no reply unless it is a
/// control response.
#[test]
fn a_line_of_another_type_is_not_a_reply() {
    let line = br#"{"type":"control_request","response":{"subtype":"success","request_id":"r-1","response":{"rate_limits_available":false}}}"#;
    assert_eq!(
        claude_usage::reply(line, "r-1", fetched_at()),
        ClaudeUsageReply::Unrecognised
    );
}

/// An identifier is written as a JSON string, whatever it holds.
#[test]
fn a_request_identifier_stays_one_string() {
    let data = claude_usage::request(r#"r-"1\"#);
    let message: serde_json::Value = serde_json::from_slice(&data).expect("JSON");
    assert_eq!(message["request_id"], r#"r-"1\"#);
}

/// Files Foundation read the same way before the Swift reader went (compared on macOS 27.2): the
/// figure of the five hours, or nothing for a file that says none the app can trust.
#[test]
fn a_file_of_an_odd_shape_is_read_as_foundation_read_it() {
    let window = r#"{"utilization":18}"#;
    let file = |account: &str, snapshot: &str, window: &str| {
        format!(
            r#"{{"oauthAccount":{{"accountUuid":{account}}},"cachedUsageUtilization":{{{snapshot},"utilization":{{"five_hour":{window}}}}}}}"#
        )
    };
    let fetched = r#""fetchedAtMs":1795210525765"#;
    let ours = format!(r#"{fetched},"accountUuid":"a""#);
    for (said, text, expected) in [
        ("an ordinary file", file(r#""a""#, &ours, window), Some(18.0)),
        (
            "a byte order mark",
            format!("\u{feff}{}", file(r#""a""#, &ours, window)),
            Some(18.0),
        ),
        (
            "a figure with a fraction",
            file(r#""a""#, &ours, r#"{"utilization":37.7}"#),
            Some(37.7),
        ),
        (
            "a figure as true",
            file(r#""a""#, &ours, r#"{"utilization":true}"#),
            Some(1.0),
        ),
        (
            "a figure as text",
            file(r#""a""#, &ours, r#"{"utilization":"18"}"#),
            None,
        ),
        (
            "a reset that is a number",
            file(r#""a""#, &ours, r#"{"utilization":18,"resets_at":1795213799}"#),
            Some(18.0),
        ),
        // An account that is no text is none, and none on both sides is the same one.
        (
            "both accounts as numbers",
            file("42", &format!(r#"{fetched},"accountUuid":42"#), window),
            Some(18.0),
        ),
        ("an account as a number", file("42", &ours, window), None),
        (
            "an account only signed in",
            file(r#""a""#, fetched, window),
            None,
        ),
        (
            "a fetch time as text",
            file(
                r#""a""#,
                r#""fetchedAtMs":"1795210525765","accountUuid":"a""#,
                window,
            ),
            None,
        ),
        (
            "no fetch time",
            file(r#""a""#, r#""accountUuid":"a""#, window),
            None,
        ),
        (
            "a fetch time before 1970",
            file(r#""a""#, r#""fetchedAtMs":-1,"accountUuid":"a""#, window),
            None,
        ),
        ("a window that is a list", file(r#""a""#, &ours, "[18]"), None),
        ("a window left empty", file(r#""a""#, &ours, "null"), None),
        (
            "the snapshot written twice, the stale one first",
            file(r#""a""#, &ours, window).replacen(
                '{',
                r#"{"cachedUsageUtilization":{"fetchedAtMs":1,"accountUuid":"a","utilization":{}},"#,
                1,
            ),
            None,
        ),
        (
            "a snapshot that is a list",
            r#"{"cachedUsageUtilization":[]}"#.to_owned(),
            None,
        ),
        ("a list", "[]".to_owned(), None),
        ("nothing", String::new(), None),
    ] {
        let read = claude_usage::limits_in_config_file(text.as_bytes(), fetched_at())
            .and_then(|limits| limits.five_hour)
            .map(|window| window.used_percentage);
        assert_eq!(read, expected, "{said}");
    }
}

/// The file holds every project the person opened: a line nested deeper than this crate reads,
/// anywhere but in the snapshot, costs nothing.
#[test]
fn a_deep_line_elsewhere_in_the_file_does_not_cost_the_snapshot() {
    let deep = format!("{}{}", "[".repeat(600), "]".repeat(600));
    let text = String::from_utf8(default_config_file()).expect("text");
    let text = text.replacen('{', &format!(r#"{{"projects":{deep},"#), 1);
    assert!(claude_usage::limits_in_config_file(text.as_bytes(), fetched_at()).is_some());
}
