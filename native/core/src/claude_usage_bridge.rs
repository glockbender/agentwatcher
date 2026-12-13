//! When the app may start Claude Code to ask for the plan's usage (`claude_usage`), for a shell
//! that asks through the bridge. The shell keeps the policy's two facts — when it last tried
//! and whether it stopped — and sends them with each question, so nothing is kept here.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::claude_usage::ClaudeUsageProbePolicy;
use crate::engine_bridge::moment;

#[derive(Clone, Copy, Deserialize)]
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
            let known = match known_limits_observed_at {
                Some(seconds) => Some(moment(seconds)?),
                None => None,
            };
            Some(json!(policy.should_probe(
                moment(now)?,
                known,
                claude_is_working
            )))
        }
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
