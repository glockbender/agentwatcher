//! Claude's plan limits as Claude Code itself keeps them, and when to ask it for them.
//!
//! Every time Claude Code asks the server for the plan's usage — `/usage`, or the `get_usage`
//! request the app sends — it writes the answer into its `.claude.json` under
//! `cachedUsageUtilization`, with the moment it was fetched and the account it belongs to.
//! Neither the key nor the request is documented; ADR-0026 says why the app reads them anyway.
//! Read from the Claude Code 2.1.326 binary.
//!
//! Only the two windows the widget shows are taken. The rest of the server's answer is passed
//! through by Claude Code almost as sent, and nothing here should come to depend on it.
//!
//! The caller reads the file, runs Claude Code and hands in the moment; this module only reads
//! the bytes it is given.

use std::time::Duration;

use serde_json::Value;

use crate::foreign_json::{self, Object};
use crate::time::Moment;
use crate::transcript_reader::timestamp;
use crate::usage::{AgentUsageLimits, UsageWindow};
use crate::wire::AgentSource;

/// Claude Code does not trust its own snapshot past an hour, and neither does the app.
pub const MAXIMUM_AGE: Duration = Duration::from_hours(1);

/// How far ahead of the app's clock a fetch may be dated. The file is read right after Claude
/// Code writes it, and the moment the app takes for "now" can precede the write.
pub const CLOCK_TOLERANCE: Duration = Duration::from_secs(60);

/// The limits in a `.claude.json`, or `None` when it holds none the app can trust.
///
/// `None` covers a file caught mid-write, a snapshot older than `MAXIMUM_AGE` or dated more than
/// `CLOCK_TOLERANCE` ahead of `now`, one fetched for another account than the one now signed in
/// — Claude Code drops that one itself on its next read — and a shape the app does not know.
pub fn limits_in_config_file(bytes: &[u8], now: Moment) -> Option<AgentUsageLimits> {
    read_config_file(bytes, now).limits
}

/// What one reading of a `.claude.json` brought.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigFile {
    pub limits: Option<AgentUsageLimits>,
    /// Whether the bytes are the whole object Claude Code writes. A file caught in the middle of
    /// a write is not, and is read again on the next sweep; a whole one that holds nothing usable
    /// is not read again until it changes.
    pub is_whole: bool,
}

/// The limits in a `.claude.json` by `limits_in_config_file`, and whether the file was whole.
pub fn read_config_file(bytes: &[u8], now: Moment) -> ConfigFile {
    // The file holds every project the person opened, too: only what is asked for is built.
    let root = foreign_json::fields(bytes, &["cachedUsageUtilization", "oauthAccount"]);
    ConfigFile {
        is_whole: root.is_some(),
        limits: root.and_then(|root| snapshot_limits(&root, now)),
    }
}

fn snapshot_limits(root: &Object, now: Moment) -> Option<AgentUsageLimits> {
    let snapshot = foreign_json::as_object(root.get("cachedUsageUtilization"))?;
    let fetched_at_milliseconds = foreign_json::as_number(snapshot.get("fetchedAtMs"))?;
    let utilization = foreign_json::as_object(snapshot.get("utilization"))?;

    // Compared, never kept. Neither side named is the same account, as the Swift app reads it.
    let signed_in = foreign_json::as_str(
        foreign_json::as_object(root.get("oauthAccount"))
            .and_then(|account| account.get("accountUuid")),
    );
    if foreign_json::as_str(snapshot.get("accountUuid")) != signed_in {
        return None;
    }

    let fetched_at = Moment::from_unix_milliseconds(fetched_at_milliseconds)?;
    let too_far_ahead = fetched_at > now.after(CLOCK_TOLERANCE);
    let too_old = now > fetched_at.after(MAXIMUM_AGE);
    if too_far_ahead || too_old {
        return None;
    }
    limits(utilization, fetched_at)
}

/// What one `get_usage` reply said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClaudeUsageReply {
    Limits(AgentUsageLimits),
    /// The sign-in has no plan limits: an API key, Bedrock, Vertex, or a token without the scope
    /// that reads them. Asking again will not change that.
    NoPlanLimits,
    /// Claude Code refused the request — one too old to know it. A failure to reach the server
    /// is not a refusal: Claude Code answers that with `success` and no limits
    /// (`UnavailableNow`). Read from the Claude Code 2.1.326 binary.
    Refused,
    /// The sign-in has plan limits, but Claude Code could not read them this time — offline, or
    /// held back after the server said "too many". The next run may succeed.
    UnavailableNow,
    /// The reply to this request, in a shape the app does not know — a newer Claude Code that
    /// changed it. The same Claude Code will answer the same way next time.
    UnknownShape,
    /// Not the reply to this request.
    Unrecognised,
}

impl ClaudeUsageReply {
    /// Whether asking again cannot help: the sign-in has no plan limits, or this Claude Code does
    /// not know the request or answers it in a shape the core cannot read. None is started then
    /// until the app is.
    pub const fn ends_asking(&self) -> bool {
        match self {
            Self::NoPlanLimits | Self::Refused | Self::UnknownShape => true,
            Self::Limits(_) | Self::UnavailableNow | Self::Unrecognised => false,
        }
    }
}

/// The reply to the `get_usage` request named `request_id`, from one line of Claude Code's
/// standard output.
///
/// `now` is when the reply arrived. Claude Code may have answered from a snapshot up to a
/// minute old, which the reply does not say; a minute is below anything the widget shows.
pub fn reply(line: &[u8], request_id: &str, now: Moment) -> ClaudeUsageReply {
    let Some(message) = foreign_json::object(line) else {
        return ClaudeUsageReply::Unrecognised;
    };
    let Some(response) = foreign_json::as_object(message.get("response")) else {
        return ClaudeUsageReply::Unrecognised;
    };
    if foreign_json::as_str(message.get("type")) != Some("control_response")
        || foreign_json::as_str(response.get("request_id")) != Some(request_id)
    {
        return ClaudeUsageReply::Unrecognised;
    }
    if foreign_json::as_str(response.get("subtype")) != Some("success") {
        return ClaudeUsageReply::Refused;
    }
    let Some(body) = foreign_json::as_object(response.get("response")) else {
        return ClaudeUsageReply::UnknownShape;
    };
    match (
        foreign_json::as_bool(body.get("rate_limits_available")),
        body.get("rate_limits"),
    ) {
        (Some(false), _) => ClaudeUsageReply::NoPlanLimits,
        (Some(true), None | Some(Value::Null)) => ClaudeUsageReply::UnavailableNow,
        (Some(true), Some(Value::Object(windows))) => {
            limits(windows, now).map_or(ClaudeUsageReply::UnknownShape, ClaudeUsageReply::Limits)
        }
        _ => ClaudeUsageReply::UnknownShape,
    }
}

/// What Claude Code is started with to be asked. It sends no prompt and spends no tokens, though
/// it counts as a session in the organisation's metrics (ADR-0026). No tools, no MCP servers, no
/// settings of the person's and no hooks: the run pulls nothing of theirs in, and none of the
/// app's own hooks report it as a session.
pub const PROBE_ARGUMENTS: [&str; 16] = [
    "--print",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--tools",
    "",
    "--strict-mcp-config",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
    "--setting-sources",
    "",
    "--settings",
    r#"{"disableAllHooks":true}"#,
];

/// How long a run may take: ten times what one takes, and well short of the next attempt.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// The request, as the one line written to Claude Code's standard input.
///
/// `skip_behaviors` keeps Claude Code from scanning every transcript of the last seven days.
pub fn request(id: &str) -> Vec<u8> {
    // Written as JSON: an identifier with a quote in it stays one string.
    let id = Value::String(id.to_owned());
    format!(
        r#"{{"type":"control_request","request_id":{id},"request":{{"subtype":"get_usage","skip_behaviors":true}}}}"#
    )
    .into_bytes()
    .into_iter()
    .chain(*b"\n")
    .collect()
}

fn limits(windows: &Object, observed_at: Moment) -> Option<AgentUsageLimits> {
    let five_hour = window(windows.get("five_hour"));
    let seven_day = window(windows.get("seven_day"));
    if five_hour.is_none() && seven_day.is_none() {
        return None;
    }
    Some(AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour,
        seven_day,
        observed_at,
    })
}

fn window(value: Option<&Value>) -> Option<UsageWindow> {
    let window = foreign_json::as_object(value)?;
    let utilization = foreign_json::as_number(window.get("utilization"))?;
    if !utilization.is_finite() || utilization < 0.0 {
        return None;
    }
    Some(UsageWindow {
        // A window can be spent past its limit; the widget says 100%, as the server's own
        // meters do.
        used_percentage: utilization.min(100.0),
        resets_at: foreign_json::as_str(window.get("resets_at")).and_then(reset_moment),
    })
}

/// Claude Code writes `2026-11-20T22:29:59.750056+00:00`: six digits of fraction, or none.
/// The Swift app takes every `.` followed by digits out of the text and reads what is left with
/// the formatter that also dates a transcript record without a fraction; `timestamp` is that
/// formatter as measured. Digits here are ASCII's, where the Swift app's pattern takes any
/// decimal digit.
fn reset_moment(text: &str) -> Option<Moment> {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('.') {
        plain.push_str(before);
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            plain.push('.');
        }
        rest = after.get(digits..)?;
    }
    plain.push_str(rest);
    timestamp(&plain)
}

/// When the app may start Claude Code to ask for the plan's usage itself.
///
/// Each run is a Claude Code session of its own in the organisation's metrics, so the snapshot
/// is the source and a run only tops it up (ADR-0026): while a Claude session is working, when
/// nothing fresher than `INTERVAL` is known, and no more often than that. Attempts count, not
/// successes, so a run that fails is not repeated on the next tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClaudeUsageProbePolicy {
    last_attempt_at: Option<Moment>,
    stopped: bool,
}

impl ClaudeUsageProbePolicy {
    pub const INTERVAL: Duration = Duration::from_mins(30);

    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_attempt_at(&self) -> Option<Moment> {
        self.last_attempt_at
    }

    pub fn should_probe(
        &self,
        now: Moment,
        known_limits_observed_at: Option<Moment>,
        claude_is_working: bool,
    ) -> bool {
        !self.stopped
            && claude_is_working
            && [known_limits_observed_at, self.last_attempt_at]
                .into_iter()
                .flatten()
                .all(|earlier| Self::interval_has_passed(now, earlier))
    }

    pub fn record_attempt(&mut self, moment: Moment) {
        self.last_attempt_at = Some(moment);
    }

    /// A run showed that asking the same program again cannot help.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Another program would be asked now. The last attempt still counts.
    pub fn resume(&mut self) {
        self.stopped = false;
    }

    /// A moment after `now` is closer than any interval, as the Swift app counts it.
    fn interval_has_passed(now: Moment, earlier: Moment) -> bool {
        now.elapsed_since(earlier)
            .is_some_and(|elapsed| elapsed >= Self::INTERVAL)
    }
}
