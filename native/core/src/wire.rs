//! What the hook process sends the app: one request, written as one line of JSON.
//!
//! The field names are the Swift property names, letter for letter (`agentProcessID`, not
//! `agentProcessId`): the Swift app decodes this with a synthesized `Decodable`, and a field
//! under another spelling is not an error there — it is an absent optional, and the fact it
//! carried is silently gone.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::json::{FirstValueWins, JsonValue, whole_number};
use crate::spelling::spelled;

spelled! {
    /// Which agent a session is of. Spelled as the wire spells it, which is also how a
    /// session's identifier begins and how the sender's command line names it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum AgentSource {
        Claude = "claude",
        Codex = "codex",
    }
}

impl AgentSource {
    /// The agent's name, as the card, the Tooling page and the agent's picture say it.
    pub const fn shown_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// The agent's name in one word, as a log line, a list of chats and the limits say it.
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }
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

spelled! {
    /// A kind of work a session left running when its turn ended.
    ///
    /// The type an agent writes is open-ended, so the four this app can name are named and
    /// anything else is `other`: a word from an agent must not reach a row unread, and dropping
    /// the task instead would lose the one fact worth having, that something is still running.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum BackgroundWorkKind {
        Shell = "shell",
        Subagent = "subagent",
        Monitor = "monitor",
        Workflow = "workflow",
        Other = "other",
    }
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

// `remote = "Self"` makes the derived reader and writer plain functions of the type, which the
// two `impl`s below it call: the reader has a rule to apply before the derived one runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", remote = "Self")]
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
    /// The process that holds the session among others, when it has none of its own.
    #[serde(
        default,
        rename = "sharedHostProcessID",
        deserialize_with = "whole_number::optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub shared_host_process_id: Option<i32>,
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

impl Serialize for HookIngressRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

/// Read as the Swift decoder reads a request: a key written twice keeps its first value, at
/// any depth, and only that value has to make sense.
impl<'de> Deserialize<'de> for HookIngressRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let FirstValueWins(value) = FirstValueWins::deserialize(deserializer)?;
        Self::deserialize(value).map_err(de::Error::custom)
    }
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
            shared_host_process_id: None,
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

    /// The request in what was read from the sender, with or without its line feed.
    ///
    /// # Errors
    ///
    /// When the bytes are not a request: not JSON, a required field missing, or a word in an
    /// enumerated field that this version does not know.
    pub fn from_message(message: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(message)
    }
}

/// A small, owner-only control message sent through Agent Watch's own channel. It contains no
/// agent content and is never forwarded from hooks.
pub mod control {
    use super::{AgentSource, BTreeMap, HookIngressRequest, JsonValue};
    use crate::project_catalog::WatchDestination;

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

    /// Windows only: macOS hands an `agentwatch://` link to the running app itself, and Windows
    /// starts a second copy with it.
    pub const OPEN_PAGE_EVENT: &str = "agentwatch.open-page";

    /// A second copy started by a link asks the running one for the page the link names.
    pub fn open_page_request(page: WatchDestination) -> HookIngressRequest {
        HookIngressRequest::new(AgentSource::Codex, OPEN_PAGE_EVENT, page_payload(page))
    }

    /// The page a request asks for, when it is exactly what `open_page_request` makes.
    pub fn page_to_open(request: &HookIngressRequest) -> Option<WatchDestination> {
        let is_ours = request.schema_version == HookIngressRequest::CURRENT_SCHEMA_VERSION
            && request.source == AgentSource::Codex
            && request.declared_event == OPEN_PAGE_EVENT
            && request.agent_process_id.is_none();
        WatchDestination::ALL
            .into_iter()
            .find(|&page| is_ours && request.payload == page_payload(page))
    }

    fn page_payload(page: WatchDestination) -> JsonValue {
        JsonValue::Object(BTreeMap::from([(
            "page".to_owned(),
            JsonValue::string(page.name()),
        )]))
    }
}
