//! The hook sender: reads what an agent wrote to its hook and sends the app one redacted
//! request about it.
//!
//! It does only this, in this order: understand its command line, read the hook's input,
//! ask the machine what it knows about the session, redact, deliver, end. Whatever goes
//! wrong, it ends the same way — quietly and successfully: monitoring is fail-open and must
//! never hold up an agent or put words into its terminal.
//!
//! The only hook sender: the bundle ships it as `AgentWatchSend` on macOS. What it does differently
//! from the Swift one it replaced: `docs/rust-core-sender.md`.

// A panic would end the hook with an error and a message; nothing here may be able to.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

#[cfg(target_os = "macos")]
pub mod app_folder;
pub mod channel;
pub mod input;
pub mod machine;
pub mod options;

use std::io::Read;

use agent_watch_core::capture::MAXIMUM_INPUT_BYTE_COUNT;
use agent_watch_core::{AgentSource, JsonValue, RedactedRequest, SessionFacts};

pub use channel::{
    DEFAULT_TIMEOUT, DeliveryError, REVEAL_RETRY, default_endpoint, deliver, request_open_page,
    request_reveal_existing_instance,
};
pub use options::Options;

/// What this machine knows about the session a hook is about.
///
/// The part of the sender that differs between systems and between agents: which process is
/// the agent, what kind of client it runs in, what the session is called. It is asked with
/// the payload as the agent wrote it, and what it answers is all that leaves beside the
/// redacted payload.
pub trait Machine {
    /// The facts to send with this hook, or `None` to send nothing at all: a hook that is
    /// not about a session a person has — the internal Codex session that names a new
    /// thread — is withheld here.
    fn facts(&self, source: AgentSource, payload: &JsonValue) -> Option<SessionFacts>;
}

/// A machine nothing has been asked of: every hook is sent, with only what its payload says.
pub struct NothingKnown;

impl Machine for NothingKnown {
    fn facts(&self, _source: AgentSource, _payload: &JsonValue) -> Option<SessionFacts> {
        Some(SessionFacts::default())
    }
}

/// How one invocation ended. The process ends the same way whichever it was; this is for a
/// test to tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The command line is not one this sender understands in full.
    NotUnderstood,
    /// The input did not end in time, was too long, or was not a JSON object.
    NoInput,
    /// The machine said this hook is not about a session, or the payload cannot be redacted.
    Withheld,
    /// Neither the command line nor the system's default says where the app listens.
    NoEndpoint,
    NotDelivered(DeliveryError),
    Delivered,
}

/// Handles one hook: `arguments` as the hook was configured, `input` as the agent wrote it,
/// and `fallback` where to send when the command line does not say (`default_endpoint`).
pub fn run<R>(
    arguments: &[String],
    input: R,
    machine: &dyn Machine,
    fallback: Option<&str>,
) -> Outcome
where
    R: Read + Send + 'static,
{
    let Some(options) = Options::from_arguments(arguments) else {
        return Outcome::NotUnderstood;
    };
    let Some(payload) = input::read_within(input, MAXIMUM_INPUT_BYTE_COUNT, options.timeout)
        .and_then(|input| JsonValue::object_from_bytes(&input))
    else {
        return Outcome::NoInput;
    };
    let Some(request) = machine
        .facts(options.source, &payload)
        .and_then(|facts| RedactedRequest::make(options.source, &options.event, &payload, facts))
    else {
        return Outcome::Withheld;
    };
    let Some(endpoint) = options.endpoint.as_deref().or(fallback) else {
        return Outcome::NoEndpoint;
    };
    match deliver(&request, endpoint, options.timeout) {
        Ok(()) => Outcome::Delivered,
        Err(error) => Outcome::NotDelivered(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An object holding `depth` arrays, one inside the other.
    fn nested(depth: usize) -> Vec<u8> {
        format!(r#"{{"a":{}{}}}"#, "[".repeat(depth), "]".repeat(depth)).into_bytes()
    }

    #[test]
    fn the_input_is_one_json_object_and_nothing_else() {
        assert!(JsonValue::object_from_bytes(br#"{"session_id":"s"}"#).is_some());
        assert!(JsonValue::object_from_bytes(b" {}\n").is_some());
        assert!(
            JsonValue::object_from_bytes(b"\xEF\xBB\xBF{}").is_some(),
            "a byte-order mark, as Swift reads it"
        );
        for not_one in [
            b"".as_slice(),
            b"[]",
            b"7",
            br#"{"a":1} {"b":2}"#,
            b"\xEF\xBB\xBF\xEF\xBB\xBF{}",
        ] {
            assert!(
                JsonValue::object_from_bytes(not_one).is_none(),
                "{not_one:?}"
            );
        }
    }

    /// The parser stops at a depth, and a hook nested past it is a hook not sent. Where it
    /// stops is the parser's choice, written down here so that a change to it is seen.
    #[test]
    fn nesting_is_read_to_a_depth_and_no_further() {
        let deepest = (1..400)
            .take_while(|depth| JsonValue::object_from_bytes(&nested(*depth)).is_some())
            .last();

        // The object is a level itself: 127 in all.
        assert_eq!(deepest, Some(126));
    }
}
