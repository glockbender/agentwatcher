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

pub mod capture;
pub mod hook_event;
pub mod json;
pub mod request;
pub mod wire;

pub use capture::{HookCaptureError, Redacted, label_for_raw_identifier, redact};
pub use hook_event::HookEventName;
pub use json::JsonValue;
pub use request::{RedactedRequest, SessionFacts, background_work};
pub use wire::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, SessionClientKind, SessionDescription,
};
