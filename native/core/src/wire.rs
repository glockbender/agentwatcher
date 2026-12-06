//! What the hook process sends the app: one request, written as one line of JSON.
//!
//! The field names are the Swift property names, letter for letter (`agentProcessID`, not
//! `agentProcessId`): the Swift app decodes this with a synthesized `Decodable`, and a field
//! under another spelling is not an error there — it is an absent optional, and the fact it
//! carried is silently gone.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::json::JsonValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentSource {
    Claude,
    Codex,
}

/// Where the agent session is running. The absence of a value is deliberate: the sender only
/// reports this when it can identify the host reliably.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionClientKind {
    Desktop,
    Cli,
    /// A session the agent runs for itself, in a pty of its own rather than in a terminal.
    Background,
    /// A run with no conversation anywhere: `claude -p`, an Agent SDK run, `codex exec`.
    Headless,
}

/// A kind of work a session left running when its turn ended.
///
/// The type an agent writes is open-ended, so the four this app can name are named and
/// anything else is `other`: a word from an agent must not reach a row unread, and dropping
/// the task instead would lose the one fact worth having, that something is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundWorkKind {
    Shell,
    Subagent,
    Monitor,
    Workflow,
    Other,
}

/// What the sender learned about a session from files only the hook process can read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDescription {
    /// The agent's own name for the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The project directory's own name — never the path that leads to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
}

impl SessionDescription {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.project_name.is_none() && self.git_branch.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookIngressRequest {
    #[serde(deserialize_with = "whole_number::required")]
    pub schema_version: i64,
    pub source: AgentSource,
    pub declared_event: String,
    pub payload: JsonValue,
    #[serde(
        default,
        rename = "agentProcessID",
        deserialize_with = "whole_number::optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_process_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_kind: Option<SessionClientKind>,
    /// What the sender read out of the session's own files: free text, written by a model or
    /// taken from a working directory, and sanitised by whoever receives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<SessionDescription>,
    /// Whether this tool call was asked to run in the background. Lifted out by the hook
    /// process rather than allowlisted inside `tool_input`: that object holds the command
    /// itself and is redacted whole. A flag is not content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_runs_in_background: Option<bool>,
    /// What the session still has running, one kind per task and nothing else from the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_work: Option<Vec<BackgroundWorkKind>>,
    /// The folder the agent that ran this hook was started with — a label, never a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_folder_label: Option<String>,
}

impl HookIngressRequest {
    pub const CURRENT_SCHEMA_VERSION: i64 = 1;

    /// A request with nothing but what every request has.
    pub fn new(source: AgentSource, declared_event: &str, payload: JsonValue) -> Self {
        Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            source,
            declared_event: declared_event.to_owned(),
            payload,
            agent_process_id: None,
            client_kind: None,
            description: None,
            tool_runs_in_background: None,
            background_work: None,
            agent_folder_label: None,
        }
    }

    /// The request as it is written to the app: its JSON, then a line feed.
    ///
    /// # Errors
    ///
    /// When the payload holds a number that is not finite, which no parsed payload can.
    pub fn to_message(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut message = serde_json::to_vec(self)?;
        message.push(b'\n');
        Ok(message)
    }

    /// The request in what was read from the sender, with or without its line feed, read as
    /// the Swift decoder reads it: a key written twice keeps its first value, at any depth, and
    /// only that value has to make sense. Read a request here rather than through its
    /// `Deserialize`, which refuses a key written twice.
    ///
    /// # Errors
    ///
    /// When the bytes are not a request: not JSON, a required field missing, or a word in an
    /// enumerated field that this version does not know.
    pub fn from_message(message: &[u8]) -> Result<Self, serde_json::Error> {
        let FirstValueWins(value) = serde_json::from_slice(message)?;
        serde_json::from_value(value)
    }
}

/// A message's JSON as the Swift decoder holds it before it reads a request out of it.
/// Measured on macOS 27.2: a key written twice keeps its first value, at any depth. Integers
/// stay as they were written, unlike in `JsonValue`, because an integer field reads them exactly.
pub(crate) struct FirstValueWins(pub(crate) serde_json::Value);

impl<'de> Deserialize<'de> for FirstValueWins {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(FirstValueWinsVisitor)
            .map(Self)
    }
}

struct FirstValueWinsVisitor;

impl<'de> Visitor<'de> for FirstValueWinsVisitor {
    type Value = serde_json::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, flag: bool) -> Result<Self::Value, E> {
        Ok(flag.into())
    }

    fn visit_i64<E>(self, number: i64) -> Result<Self::Value, E> {
        Ok(number.into())
    }

    fn visit_u64<E>(self, number: u64) -> Result<Self::Value, E> {
        Ok(number.into())
    }

    fn visit_f64<E: de::Error>(self, number: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(number)
            .map(serde_json::Value::Number)
            .ok_or_else(|| E::custom("a number that is not finite"))
    }

    fn visit_str<E>(self, text: &str) -> Result<Self::Value, E> {
        Ok(text.into())
    }

    fn visit_string<E>(self, text: String) -> Result<Self::Value, E> {
        Ok(text.into())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(serde_json::Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(FirstValueWins(item)) = sequence.next_element()? {
            items.push(item);
        }
        Ok(serde_json::Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = serde_json::Map::new();
        while let Some((key, FirstValueWins(value))) = map.next_entry::<String, FirstValueWins>()? {
            fields.entry(key).or_insert(value);
        }
        Ok(serde_json::Value::Object(fields))
    }
}

/// An integer field as the Swift decoder reads one. Measured on macOS 27.2: it takes an integer
/// the field can hold and, below 2^53, a whole number written with a fraction or an exponent,
/// so `42.0` and `4.2e1` are 42; not `42.5`, not `"42"`. Past 2^53, see `EXACT_BELOW`.
pub(crate) mod whole_number {
    use std::fmt;
    use std::marker::PhantomData;

    use serde::de::{Error, Unexpected, Visitor};
    use serde::{Deserialize, Deserializer};

    /// 2^53. Below it the double the parser made of a whole number is that number. Past it a
    /// double may stand for a neighbour: Swift read `9007199254740993.0` as itself, which no
    /// double holds, so a number written with a fraction or an exponent is refused there
    /// rather than read as another one.
    const EXACT_BELOW: f64 = 9_007_199_254_740_992.0;

    pub fn required<'de, D, T>(deserializer: D) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: TryFrom<i64> + TryFrom<u64>,
    {
        deserializer.deserialize_any(WholeNumber(PhantomData))
    }

    pub fn optional<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: TryFrom<i64> + TryFrom<u64>,
    {
        Ok(Option::<Whole<T>>::deserialize(deserializer)?.map(|Whole(number)| number))
    }

    struct Whole<T>(T);

    impl<'de, T: TryFrom<i64> + TryFrom<u64>> Deserialize<'de> for Whole<T> {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            required(deserializer).map(Whole)
        }
    }

    struct WholeNumber<T>(PhantomData<T>);

    impl<T: TryFrom<i64> + TryFrom<u64>> Visitor<'_> for WholeNumber<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a whole number the field can hold")
        }

        fn visit_i64<E: Error>(self, number: i64) -> Result<T, E> {
            <T as TryFrom<i64>>::try_from(number)
                .map_err(|_| E::invalid_value(Unexpected::Signed(number), &self))
        }

        fn visit_u64<E: Error>(self, number: u64) -> Result<T, E> {
            <T as TryFrom<u64>>::try_from(number)
                .map_err(|_| E::invalid_value(Unexpected::Unsigned(number), &self))
        }

        // Below 2^53 a whole double fits an `i64` exactly.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number below where a double stops being exact"
        )]
        fn visit_f64<E: Error>(self, number: f64) -> Result<T, E> {
            if number.fract() == 0.0 && number.abs() < EXACT_BELOW {
                self.visit_i64(number as i64)
            } else {
                Err(E::invalid_value(Unexpected::Float(number), &self))
            }
        }
    }
}

/// A small, owner-only control message sent through Agent Watch's own channel. It contains no
/// agent content and is never forwarded from hooks.
pub mod control {
    use super::{AgentSource, BTreeMap, HookIngressRequest, JsonValue};

    pub const REVEAL_EXISTING_INSTANCE_EVENT: &str = "agentwatch.reveal-existing-instance";

    pub fn reveal_existing_instance_request() -> HookIngressRequest {
        HookIngressRequest::new(
            AgentSource::Codex,
            REVEAL_EXISTING_INSTANCE_EVENT,
            JsonValue::Object(BTreeMap::new()),
        )
    }

    pub fn is_reveal_existing_instance(request: &HookIngressRequest) -> bool {
        request.schema_version == HookIngressRequest::CURRENT_SCHEMA_VERSION
            && request.source == AgentSource::Codex
            && request.declared_event == REVEAL_EXISTING_INSTANCE_EVENT
            && request.payload == JsonValue::Object(BTreeMap::new())
            && request.agent_process_id.is_none()
    }
}
