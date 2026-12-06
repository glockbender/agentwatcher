//! The command line a hook is configured with.

use std::collections::BTreeMap;
use std::time::Duration;

use agent_watch_core::{AgentSource, HookEventName};

use crate::channel::DEFAULT_TIMEOUT;

/// The `--key value` command line the hook executable takes.
///
/// Deliberately strict: an odd number of arguments, or a value where a `--key` was expected,
/// is a mistake in a hook configuration, and a hook that half-understands its arguments is
/// worse than one that does nothing. A key written twice keeps its last value.
pub fn parse(arguments: &[String]) -> Option<BTreeMap<&str, &str>> {
    let mut values = BTreeMap::new();
    let mut rest = arguments.iter();
    while let Some(key) = rest.next() {
        let value = rest.next()?;
        if !key.starts_with("--") {
            return None;
        }
        values.insert(key.as_str(), value.as_str());
    }
    Some(values)
}

/// What one invocation was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub source: AgentSource,
    /// One of the names in `HookEventName`, as it was written.
    pub event: String,
    /// Where the app listens, when the command line says. Nothing is sent without it yet:
    /// where the app listens by default is not this crate's to decide on every system.
    pub endpoint: Option<String>,
    /// How long reading the hook's input may take, and separately how long delivery may.
    pub timeout: Duration,
}

impl Options {
    /// The options, or `None` for a command line this sender does not understand in full.
    pub fn from_arguments(arguments: &[String]) -> Option<Self> {
        let values = parse(arguments)?;
        let source = match *values.get("--source")? {
            "claude" => AgentSource::Claude,
            "codex" => AgentSource::Codex,
            _ => return None,
        };
        let event = HookEventName::from_name(values.get("--event")?)?
            .name()
            .to_owned();
        let timeout = match values.get("--timeout-ms") {
            Some(written) => {
                let milliseconds = written.parse::<i32>().ok().filter(|value| *value > 0)?;
                Duration::from_millis(u64::try_from(milliseconds).ok()?)
            }
            None => DEFAULT_TIMEOUT,
        };
        Some(Self {
            source,
            event,
            endpoint: values.get("--socket").map(|path| (*path).to_owned()),
            timeout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn reads_pairs_and_keeps_the_last_value_of_a_key_written_twice() {
        let words = arguments(&["--source", "claude", "--event", "Stop", "--source", "codex"]);
        let values = parse(&words).unwrap();

        assert_eq!(values.get("--source"), Some(&"codex"));
        assert_eq!(values.get("--event"), Some(&"Stop"));
        assert_eq!(parse(&[]).map(|values| values.len()), Some(0));
    }

    #[test]
    fn refuses_a_command_line_that_is_not_pairs() {
        assert_eq!(
            parse(&arguments(&["--source"])),
            None,
            "a key with no value"
        );
        assert_eq!(
            parse(&arguments(&["source", "claude"])),
            None,
            "a value where a key was expected"
        );
        assert_eq!(
            parse(&arguments(&["--source", "claude", "Stop"])),
            None,
            "an odd number of arguments"
        );
    }

    #[test]
    fn understands_a_hook_configuration() {
        let options = Options::from_arguments(&arguments(&[
            "--source",
            "codex",
            "--event",
            "PreToolUse",
            "--socket",
            "/tmp/agent-watch.sock",
            "--timeout-ms",
            "250",
        ]))
        .unwrap();

        assert_eq!(options.source, AgentSource::Codex);
        assert_eq!(options.event, "PreToolUse");
        assert_eq!(options.endpoint.as_deref(), Some("/tmp/agent-watch.sock"));
        assert_eq!(options.timeout, Duration::from_millis(250));
    }

    #[test]
    fn the_timeout_and_the_endpoint_are_optional() {
        let options =
            Options::from_arguments(&arguments(&["--source", "claude", "--event", "Stop"]))
                .unwrap();

        assert_eq!(options.endpoint, None);
        assert_eq!(options.timeout, DEFAULT_TIMEOUT);
    }

    /// A key this sender has no use for is not a mistake: an installed hook may be newer or
    /// older than the executable it points at.
    #[test]
    fn a_key_it_has_no_use_for_is_passed_over() {
        assert!(
            Options::from_arguments(&arguments(&[
                "--source",
                "claude",
                "--event",
                "Stop",
                "--raw-capture",
                "yes",
            ]))
            .is_some()
        );
    }

    #[test]
    fn refuses_what_it_does_not_understand_in_full() {
        for (what, words) in [
            ("no source", vec!["--event", "Stop"]),
            ("no event", vec!["--source", "claude"]),
            (
                "an agent it does not know",
                vec!["--source", "gemini", "--event", "Stop"],
            ),
            (
                "an event it does not know",
                vec!["--source", "claude", "--event", "StatusLine"],
            ),
            (
                "an event in another case",
                vec!["--source", "claude", "--event", "stop"],
            ),
            (
                "a timeout of nothing",
                vec!["--source", "claude", "--event", "Stop", "--timeout-ms", "0"],
            ),
            (
                "a timeout below nothing",
                vec![
                    "--source",
                    "claude",
                    "--event",
                    "Stop",
                    "--timeout-ms",
                    "-5",
                ],
            ),
            (
                "a timeout that is not a number",
                vec![
                    "--source",
                    "claude",
                    "--event",
                    "Stop",
                    "--timeout-ms",
                    "soon",
                ],
            ),
            (
                "a timeout past what the Swift sender reads",
                vec![
                    "--source",
                    "claude",
                    "--event",
                    "Stop",
                    "--timeout-ms",
                    "2147483648",
                ],
            ),
        ] {
            assert_eq!(
                Options::from_arguments(&arguments(&words)),
                None,
                "understood a command line with {what}"
            );
        }
    }
}
