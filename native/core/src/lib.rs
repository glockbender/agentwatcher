//! What Agent Watch knows on every system it runs on.
//!
//! This crate is the same on macOS and on Windows, and stays that way by what it leaves out:
//! it names no operating system, opens no file and no socket, reads no clock and spells no
//! path. Whatever differs between systems — where a folder is, which processes run, how bytes
//! reach the app — is handed in by the caller. ADR-0030.
//!
//! So far it holds what the hook process says to the app: the request (`wire`), the JSON it
//! carries (`json`), the names of the hooks (`hook_event`) and the redaction every payload
//! goes through before it crosses (`capture`, ADR-0001). The Swift package still holds its own
//! copy of each, and `Fixtures/Wire` is what keeps the two from drifting apart.
//!
//! `request` is what a sender is given to send: a request that cannot be built without the
//! redaction. The sender itself, and everything it asks the machine, is `native/sender`.
//!
//! On the app's side of the channel: `event` reads a request as one event about one session,
//! `text` is what words from outside may reach a row as, `session` is what the app knows about
//! a session, `reducer` is what one event does to it and `silence` says whether its quiet is
//! accounted for. `engine` holds the rows: which of them an event speaks for, and every other
//! way into one — a fact from a transcript (`transcript`), a process found running (`process`),
//! what a previous launch remembered (`history`), an account's limits (`usage`). `freshness`
//! is how old a working row looks. Moments are handed in (`time`). What is not here yet, the
//! form a row is kept in between launches included: `docs/rust-core-plan.md`.

pub mod capture;
pub mod engine;
pub mod event;
pub mod freshness;
pub mod history;
pub mod hook_event;
pub mod json;
pub mod process;
pub mod reducer;
pub mod request;
pub mod session;
pub mod silence;
pub mod text;
pub mod time;
pub mod transcript;
pub mod usage;
pub mod wire;

pub use capture::{HookCaptureError, Redacted, label_for_raw_identifier, redact};
pub use engine::{
    Departure, DepartureReason, EventIngestionError, IngestNote, RowChange, SessionStateEngine,
    Withholding,
};
pub use event::{
    EventEnvelope, EventKind, EventNormalizationError, HookIngressError, RequestFacts, normalize,
    normalize_request,
};
pub use freshness::SessionFreshness;
pub use history::{DialogEvidence, RememberedWait, RememberedWaitEvidence};
pub use hook_event::HookEventName;
pub use json::JsonValue;
pub use process::{
    ClaudeSessionState, ClaudeSessionStatus, DiscoveredAgentProcess, DiscoveredProcessChange,
};
pub use reducer::{SessionEvent, reduce};
pub use request::{RedactedRequest, SessionFacts, background_work};
pub use session::{
    ActivityKind, AwaitedDialog, MonitoringFault, SessionActivity, SessionAttention,
    SessionAttentionCounts, SessionContextTelemetry, SessionMode, SessionPhase, SessionSnapshot,
    SessionThreadKind, UserInputRequestKind,
};
pub use time::Moment;
pub use transcript::{TranscriptFact, TranscriptSignals};
pub use usage::{AgentUsageLimits, UsageWindow};
pub use wire::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, SessionClientKind, SessionDescription,
};
