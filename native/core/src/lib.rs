//! What Agent Watch knows on every system it runs on.
//!
//! This crate is the same on macOS and on Windows, and stays that way by what it leaves out:
//! it names no operating system, opens no file and no socket, reads no clock and spells no
//! path. Whatever differs between systems — where a folder is, which processes run, how bytes
//! reach the app — is handed in by the caller. ADR-0030.
//!
//! What the hook process says to the app: the request (`wire`), the JSON it carries (`json`),
//! the names of the hooks (`hook_event`) and the redaction every payload goes through before
//! it crosses (`capture`, ADR-0001). The Swift app asks this crate and keeps no copy of its rules
//! (ADR-0071); what each app still decides alone is listed in `docs/rust-core-shells.md`, and the files
//! under `Fixtures` keep them from drifting apart.
//!
//! `request` is what a sender is given to send: a request that cannot be built without the
//! redaction. The sender itself, and everything it asks the machine, is `native/sender`;
//! `session_description` is what it reads out of a session's own files.
//!
//! On the app's side of the channel: `event` reads a request as one event about one session,
//! `text` is what words from outside may reach a row as, `session` is what the app knows about
//! a session, `reducer` is what one event does to it and `silence` says whether its quiet is
//! accounted for. `engine` holds the rows: which of them an event speaks for, and every other
//! way into one — a fact from a transcript (`transcript`), a process found running (`process`),
//! what a previous launch remembered (`history`), an account's limits (`usage`). `freshness`
//! is how old a working row looks, `ordering` the order rows are shown in and `presence` what a
//! person can still do about one. `transcript_reader` turns the bytes appended to a transcript
//! into facts, and `read_schedule` says when a transcript is next worth reading. Moments are
//! handed in (`time`). `claude_usage` reads Claude's plan limits from what Claude Code wrote or
//! answered, and says when to ask it again; `codex_quota` reads Codex's from a transcript.
//! `agent_folders` is where each agent keeps its
//! files and `transcript_locator` which of the files a caller lists is a session's transcript.
//!
//! What the agents' processes cost the machine: `resources` is what a sampler hands in and
//! what comes out, `resource_attribution` splits the processes between the rows,
//! `resource_figures` is how the result is shown and `resource_history` what is kept of a
//! session after it closes.
//!
//! `memory_files` writes and reads the two files the app keeps between launches, in the form
//! the Swift app gives them. `working_copies` is what the app concludes about a repository's
//! working copies from what Git answered: which belong to whom, what speaks against touching
//! them, and which folder a chat works in. `agent_install` is what the app writes into each
//! agent's configuration and what it reads back out of it, and `git_hook_profile` where Git
//! protection's hook goes in an agent's profile. `tooling_changes` is what a press on a folder's
//! hooks comes to and `listed_folders` what adding or forgetting a folder does. `git_command` is how
//! Git is called and `git_preview` what it is asked about a branch.
//!
//! `settings_file` reads the settings file as a table of values, and `widget_settings` says
//! what the keys of the widget, the menu, the resources and the update check in it mean;
//! `settings_window` is what the settings window's Rows and Order pages say and decide,
//! `resources_page` what its Resources page says and `usage_profiles` what its Usage by profile
//! page says about each agent folder.
//! `widget_row` is the template the widget's row is drawn from, as the settings file keeps it,
//! one row's model and what a new set of rows changes in the list; `widget_row_parts` what the
//! row puts on screen;
//! `widget_text` is what a row says, and `widget_card` what its hover card says, when it opens,
//! and the decisions of the list the rows stand in. `menu` is what the status menu says and
//! `menu_icon` what its icon decides before it draws.
//!
//! `theme` is a theme as its file holds it — every colour and movement, for light and dark —
//! and `theme_look` what a look of it decides: the colour and movement of each lamp, state and
//! mark, and which text stands out from the background. `theme_store` holds the themes on offer
//! and the one in use, the names they go by and the file each goes into; `theme_editor` what
//! the settings window does with a theme — which look an edit goes into, which fields apply, the
//! notes.
//!
//! `tooling_page` is the Tooling page as data — each agent's rows of hooks and their presses —
//! and where its setup guide stands; `tooling_text` the words it says, and the one sentence the
//! empty widget may say about hooks. `agents_heard` is the file that says whether hooks in each
//! of an agent's folders have ever delivered anything.
//!
//! `event_log` is the line the event log writes about each thing that reached the app, and how
//! much of the log the window and its file keep. `waiting_chats` is the list of chats waiting
//! for a reply and `project_catalog` the chats the Projects & Recent window lists.
//! `session_reach` is what a click on a row can do and the app's other decisions about live
//! sessions outside the engine: the click and the yes that follows it, the way to a session's
//! tab, the sweep, which process watches a row, which session a live process runs.
//! `desktop_session_link` is the link a desktop client answers with one of its sessions.
//! `supervisor_log` is what the event log says about the sessions.
//!
//! When the app reads and writes: `history_store` says when the session memory is written
//! again, `record_watch` when Claude Code's record of a waiting session is read, and
//! `resource_monitor` when the agents' cost is measured and what the log says about it.
//! `codex_clients` finds the terminal programs that may be showing a thread of the background
//! server. `codex_recovery` reads a Codex transcript backwards after a restart for the questions it
//! left open, and `transcript_watch` which sessions' transcripts are worth reading and what a
//! read of one found; `transcript_watcher` keeps the watches, hands out the reads and says
//! when the next one is due.
//!
//! Where windows stand: `geometry` is the points, sizes and rectangles the rules take,
//! `widget_frame` where the widget opens, which edge a press resizes and what the settings file
//! keeps of its frame, where the hover card opens and how many rows the scroll hides, and
//! `waiting_beacon` on which screens the beacon stands, where, and what its count says.
//!
//! What is not here yet: `docs/rust-core-plan.md`.

// The core is linked into the hook sender and into the app, and a panic here is a panic there:
// nothing in the library may be able to, nor to put words into a terminal. Nor may anything
// reach past the seam of ADR-0030; `clippy.toml` names what that forbids.
#![cfg_attr(
    not(test),
    deny(
        clippy::dbg_macro,
        clippy::disallowed_methods,
        clippy::disallowed_types,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::print_stderr,
        clippy::print_stdout,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]
#![deny(clippy::allow_attributes_without_reason)]

pub mod agent_folders;
pub mod agent_install;
mod agent_install_bridge;
pub mod agent_program;
pub mod agents_heard;
pub mod background_session;
mod background_session_bridge;
pub mod byte_count;
mod calendar;
pub mod capture;
mod card_bridge;
mod catalog_bridge;
pub mod changelog;
pub mod claude_usage;
mod claude_usage_bridge;
mod click_bridge;
pub mod codex_clients;
pub mod codex_quota;
pub mod codex_recovery;
mod codex_recovery_bridge;
pub mod codex_trust;
mod codex_trust_bridge;
pub mod desktop_session_link;
pub mod end_agent_question;
pub mod engine;
pub mod engine_bridge;
pub mod event;
pub mod event_bridge;
pub mod event_log;
mod event_log_bridge;
pub mod file_names;
mod foreign_json;
pub mod freshness;
pub mod geometry;
pub mod git_command;
mod git_command_bridge;
mod git_hook_bridge;
pub mod git_hook_macos;
pub mod git_hook_profile;
pub mod git_preview;
pub mod git_rules;
mod git_rules_bridge;
mod heard_bridge;
pub mod history;
pub mod history_store;
pub mod hook_event;
pub mod json;
pub mod listed_folders;
mod memory_bridge;
pub mod memory_files;
pub mod menu;
mod menu_bridge;
pub mod menu_icon;
mod monitor_bridge;
pub mod ordering;
mod page_words_bridge;
pub mod presence;
pub mod process;
mod process_search_bridge;
pub mod project_catalog;
pub mod read_schedule;
pub mod record_watch;
mod record_watch_bridge;
pub mod reducer;
pub mod release_version;
pub mod request;
pub mod resource_attribution;
mod resource_bridge;
pub mod resource_figures;
pub mod resource_history;
mod resource_history_bridge;
pub mod resource_monitor;
pub mod resource_sampler;
mod resource_sampler_bridge;
pub mod resources;
pub mod resources_page;
mod row_bridge;
pub mod session;
mod session_bridge;
pub mod session_description;
mod session_facts_bridge;
mod session_files_bridge;
pub mod session_reach;
mod settings_bridge;
pub mod settings_file;
pub mod settings_pages;
pub mod settings_window;
mod settings_window_bridge;
pub mod setup_guide;
mod setup_guide_bridge;
pub mod silence;
mod spelling;
mod supervisor_bridge;
pub mod supervisor_log;
mod supervisor_log_bridge;
pub mod support_folder;
pub mod text;
pub mod theme;
mod theme_bridge;
pub mod theme_editor;
mod theme_editor_bridge;
pub mod theme_look;
pub mod theme_store;
mod theme_store_bridge;
pub mod time;
mod tooling_bridge;
pub mod tooling_changes;
pub mod tooling_page;
pub mod tooling_text;
pub mod transcript;
pub mod transcript_locator;
mod transcript_locator_bridge;
pub mod transcript_reader;
pub mod transcript_updates;
pub mod transcript_watch;
mod transcript_watch_bridge;
pub mod transcript_watcher;
mod transcript_watcher_bridge;
mod update_bridge;
pub mod usage;
pub mod usage_profiles;
pub mod virtual_key_shortcut;
pub mod waiting_beacon;
mod waiting_bridge;
pub mod waiting_chats;
pub mod widget_card;
pub mod widget_fit;
pub mod widget_frame;
pub mod widget_row;
pub mod widget_row_parts;
pub mod widget_settings;
pub mod widget_text;
mod window_bridge;
pub mod wire;
pub mod working_copies;
mod working_copies_bridge;
pub mod working_copies_page;

pub use capture::{HookCaptureError, Redacted, label_for_raw_identifier, redact};
pub use claude_usage::{ClaudeUsageProbePolicy, ClaudeUsageReply};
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
pub use ordering::{SessionBlock, SessionOrder, SessionOrdering};
pub use presence::RowDismissal;
pub use process::{
    ClaudeSessionState, ClaudeSessionStatus, DiscoveredAgentProcess, DiscoveredProcessChange,
    RememberedAgentProcess,
};
pub use read_schedule::TranscriptReadSchedule;
pub use reducer::{SessionEvent, reduce};
pub use request::{RedactedRequest, SessionFacts, background_work};
pub use resource_figures::{MachineFigure, ResourceFigure};
pub use resource_history::{ResourceHistory, SessionResourceRecord};
pub use resources::{
    ApplicationResources, DesktopApplication, HostPart, HostResources, MachineMemory,
    MemoryPressure, ProcessTable, ProcessorTicks, ResourcePart, ResourceReport, ResourceTotals,
    ResourceUsage, SampledProcess, SessionMarker, SessionResources, SharedAgentHost,
};
pub use session::{
    ActivityKind, AwaitedDialog, MonitoringFault, SessionActivity, SessionAttention,
    SessionAttentionCounts, SessionContextTelemetry, SessionMode, SessionPhase, SessionSnapshot,
    SessionThreadKind, UserInputRequestKind,
};
pub use time::Moment;
pub use transcript::{TranscriptFact, TranscriptSignals};
pub use transcript_reader::{TranscriptIncrement, TranscriptReadError};
pub use usage::{AgentUsageLimits, UsageWindow};
pub use wire::{
    AgentSource, BackgroundWorkKind, HookIngressRequest, SessionClientKind, SessionDescription,
};
