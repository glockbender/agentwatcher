//! What the app asks Claude Code about the plan's usage, what the reply said, and when it may
//! start it (`claude_usage`), for a shell that asks through the bridge. The shell keeps the policy's two facts — when it last tried
//! and whether it stopped — and sends them with each question, so nothing is kept here.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::claude_usage::{
    ClaudeUsageProbePolicy, ClaudeUsageReply, PROBE_ARGUMENTS, PROBE_TIMEOUT, reply, request,
};
use crate::engine_bridge::{Limits, moment, optional};

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    #[serde(rename_all = "camelCase")]
    ShouldProbe {
        now: f64,
        known_limits_observed_at: Option<f64>,
        claude_is_working: bool,
        last_attempt_at: Option<f64>,
        stopped: bool,
    },
    /// What Claude Code is started with, and how many seconds a run may take.
    Probe,
    /// The line that asks for the plan's usage, its line feed included.
    Request { id: String },
}

/// What one line of Claude Code's output said to the request named `id`.
pub(crate) fn read_reply(line: &[u8], id: &str, now: f64) -> Option<Value> {
    let reply = reply(line, id, moment(now)?);
    let kind = match &reply {
        ClaudeUsageReply::Limits(limits) => {
            return Some(
                json!({ "kind": "limits", "limits": Limits::of(limits)?, "endsAsking": reply.ends_asking() }),
            );
        }
        ClaudeUsageReply::NoPlanLimits => "noPlanLimits",
        ClaudeUsageReply::Refused => "refused",
        ClaudeUsageReply::UnavailableNow => "unavailableNow",
        ClaudeUsageReply::UnknownShape => "unknownShape",
        ClaudeUsageReply::Unrecognised => "unrecognised",
    };
    Some(json!({ "kind": kind, "endsAsking": reply.ends_asking() }))
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    match rule {
        Rule::ShouldProbe {
            now,
            known_limits_observed_at,
            claude_is_working,
            last_attempt_at,
            stopped,
        } => {
            let mut policy = ClaudeUsageProbePolicy::new();
            if let Some(seconds) = last_attempt_at {
                policy.record_attempt(moment(seconds)?);
            }
            if stopped {
                policy.stop();
            }
            let known = optional(known_limits_observed_at, moment).ok()?;
            Some(json!(policy.should_probe(
                moment(now)?,
                known,
                claude_is_working
            )))
        }
        Rule::Probe => Some(json!({
            "arguments": PROBE_ARGUMENTS,
            "timeout": PROBE_TIMEOUT.as_secs_f64(),
        })),
        Rule::Request { id } => Some(json!(String::from_utf8(request(&id)).ok()?)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Option<Value> {
        let question = json!({ "op": "claudeUsageRule", "rule": rule });
        let answer = crate::engine_bridge::query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    #[test]
    fn the_request_is_one_line_and_its_reply_is_read_by_its_name() {
        let line = ask(&json!({ "rule": "request", "id": "r-1" })).unwrap();
        assert!(line.as_str().unwrap().ends_with("}}\n"));
        let read = |body: &str| {
            let question = json!({ "op": "readClaudeUsageReply", "id": "r-1", "now": 10.0 });
            let line = format!(
                r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"r-1","response":{body}}}}}"#
            );
            let answer =
                crate::engine_bridge::query_about(question.to_string().as_bytes(), line.as_bytes())
                    .unwrap();
            serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
        };
        assert_eq!(
            read(r#"{"rate_limits_available":false}"#),
            json!({ "kind": "noPlanLimits", "endsAsking": true })
        );
        let limits = read(
            r#"{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":21}}}"#,
        );
        assert_eq!(limits["kind"], "limits");
        assert_eq!(limits["endsAsking"], false);
        assert_eq!(limits["limits"]["observedAt"], 10.0);
    }

    #[test]
    fn a_run_waits_half_an_hour_after_the_last_attempt_and_the_last_reading() {
        let probe = |known: Value, last: Value, working: bool, stopped: bool| {
            ask(&json!({ "rule": "shouldProbe", "now": 10_000.0,
                "knownLimitsObservedAt": known, "claudeIsWorking": working,
                "lastAttemptAt": last, "stopped": stopped }))
        };
        assert_eq!(
            probe(json!(null), json!(null), true, false),
            Some(json!(true))
        );
        assert_eq!(
            probe(json!(null), json!(null), false, false),
            Some(json!(false))
        );
        assert_eq!(
            probe(json!(null), json!(null), true, true),
            Some(json!(false))
        );
        assert_eq!(
            probe(json!(8_200.0), json!(null), true, false),
            Some(json!(true))
        );
        assert_eq!(
            probe(json!(8_201.0), json!(null), true, false),
            Some(json!(false))
        );
        assert_eq!(
            probe(json!(null), json!(8_201.0), true, false),
            Some(json!(false))
        );
        assert_eq!(probe(json!("soon"), json!(null), true, false), None);
    }
}
