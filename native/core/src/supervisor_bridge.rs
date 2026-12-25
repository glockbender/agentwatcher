//! The supervisor's small rules, for a shell that asks through the bridge (`session_reach`):
//! whether the sweep has work, whether a person's Claude is working, what the question to end an
//! agent says and which process an ending may reach, which folder an event came from, which
//! `codex` may be showing a thread of the background server, and whether a remembered session
//! still has its agent.
//!
//! The two asked often carry only what their rule reads — the rows' phases, a folder label — and
//! the four asked rarely carry whole sessions; which process an ending may reach carries its
//! two process numbers. The facts about processes are sent with the
//! question: none of these rules asks twice or in an order, so nothing here replays (ADR-0050 is
//! for the rules that do).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents_heard::HeardFolder;
use crate::click_bridge::Tab;
use crate::codex_clients::{CodexProgram, clients_of};
use crate::desktop_session_link::{claude_route, codex_route};
use crate::end_agent_question::may_terminate;
use crate::engine_bridge::{moment, optional};
use crate::freshness::DEFAULT_DISCONNECT_AFTER;
use crate::memory_files::SessionRecord;
use crate::process::ClaudeSessionRecord;
use crate::record_watch;
use crate::release_version;
use crate::resource_monitor;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::session_reach::{
    EndAgentReason, FocusPlan, MAINTENANCE_INTERVAL, TabRoute, asks_to_end_agent,
    claude_is_working, end_agent_name, focus_plan, has_maintenance_work_in, heard_folder_of,
    is_host_alive, is_still_the_agent, watched_process,
};
use crate::widget_settings::ClosedSessionRetention;
use crate::wire::SessionClientKind;

/// One question, named by its rule.
#[derive(Deserialize)]
#[serde(tag = "rule")]
pub(crate) enum Rule {
    /// The phases of every row, and how long a closed one is kept: `null` until dismissed.
    #[serde(rename = "hasMaintenanceWork")]
    HasMaintenanceWork {
        phases: Vec<String>,
        #[serde(rename = "keepClosedFor")]
        keep_closed_for: Option<f64>,
    },
    #[serde(rename = "claudeIsWorking")]
    ClaudeIsWorking { sessions: Vec<Value> },
    #[serde(rename = "endAgentQuestion")]
    EndAgentQuestion { session: Value },
    /// Whether an ending may reach this process (`end_agent_question::may_terminate`).
    #[serde(rename = "mayTerminate")]
    MayTerminate {
        #[serde(rename = "processID")]
        process_id: i32,
        #[serde(rename = "ownProcessID")]
        own_process_id: i32,
    },
    /// The `codex` programs with a terminal that may be showing the session's thread
    /// (`codex_clients::clients_of`): their process numbers.
    #[serde(rename = "codexClients")]
    CodexClients {
        session: Value,
        folder: Option<String>,
        programs: Vec<Program>,
    },
    /// The label the request carries, and the default folder's canonical path.
    #[serde(rename = "reportingFolder")]
    ReportingFolder {
        label: Option<String>,
        #[serde(rename = "defaultFolder")]
        default_folder: String,
    },
    /// When the process holding the session's agent number started, and whether its agent's
    /// desktop app runs — `null` when that agent has none to vouch.
    #[serde(rename = "isHostAlive")]
    IsHostAlive {
        session: Value,
        #[serde(rename = "startedAt")]
        started_at: Option<f64>,
        #[serde(rename = "desktopAppRunning")]
        desktop_app_running: Option<bool>,
    },
    /// How often the sweep runs, how long a session nothing vouches for may be silent, how often
    /// a waiting session's record and the machine's resources are read, and how long after its
    /// start the app looks for an update.
    #[serde(rename = "timings")]
    Timings,
    /// The process whose exit ends the session, or `null` when it is watched another way.
    #[serde(rename = "watchedProcess")]
    WatchedProcess { session: Value },
    /// Whether a process started at `startedAt` can be the agent last heard at `lastObservedAt`.
    #[serde(rename = "isStillTheAgent")]
    IsStillTheAgent {
        #[serde(rename = "startedAt")]
        started_at: Option<f64>,
        #[serde(rename = "lastObservedAt")]
        last_observed_at: f64,
    },
    /// What a click does with the session's application (`session_reach::focus_plan`):
    /// `{"plan": "openLink"}`, `{"plan": "raise", "everyWindow": …}` or
    /// `{"plan": "nothing", "tab": …}`.
    #[serde(rename = "focusPlan")]
    FocusPlan {
        #[serde(rename = "hostKind")]
        host_kind: Option<SessionClientKind>,
        route: Route,
        #[serde(rename = "requireDesktopLink")]
        require_desktop_link: bool,
        #[serde(rename = "desktopApplication")]
        desktop_application: bool,
    },
    /// The way to a session in its desktop client (`desktop_session_link`): `{"link": …}` or
    /// `{"noTab": …}`.
    #[serde(rename = "desktopRoute")]
    DesktopRoute { session: Value, client: Client },
}

/// `TabRoute`, without the address an addressed tab has: no plan reads it.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Route {
    Ghostty,
    DesktopClient,
    NoTab { tab: Tab },
}

/// The desktop client asked for a session, with what names the session there.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Client {
    /// Claude Code's record of the row's process, as text, `null` when there is none, and when
    /// the process holding that number started.
    #[serde(rename_all = "camelCase")]
    Claude {
        record: Option<String>,
        started_at: Option<f64>,
    },
    /// The name of the transcript found for the row, without its extension.
    #[serde(rename_all = "camelCase")]
    Codex { transcript_stem: Option<String> },
}

/// `CodexTerminalProgram`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Program {
    #[serde(rename = "processID")]
    process_id: i32,
    arguments: Vec<String>,
    working_directory: Option<String>,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::HasMaintenanceWork {
            phases,
            keep_closed_for,
        } => {
            let phases = phases
                .iter()
                .map(|phase| SessionPhase::named(phase))
                .collect::<Option<Vec<_>>>()?;
            let retention = keep_closed_for.map_or(ClosedSessionRetention::Manual, |seconds| {
                ClosedSessionRetention::After(seconds)
            });
            json!(has_maintenance_work_in(phases, retention))
        }
        Rule::ClaudeIsWorking { sessions } => json!(claude_is_working(&sessions_of(&sessions)?)),
        Rule::EndAgentQuestion { session } => {
            let session = session_of(&session)?;
            if !asks_to_end_agent(&session) {
                return Some(Value::Null);
            }
            let reason = match EndAgentReason::of(&session) {
                EndAgentReason::ClosedTerminal => "closedTerminal",
                EndAgentReason::HeadlessRun => "headlessRun",
            };
            json!({ "reason": reason, "name": end_agent_name(&session) })
        }
        Rule::MayTerminate {
            process_id,
            own_process_id,
        } => json!(may_terminate(process_id, own_process_id)),
        Rule::CodexClients {
            session,
            folder,
            programs,
        } => {
            let programs: Vec<CodexProgram> = programs
                .into_iter()
                .map(|program| CodexProgram {
                    process_id: program.process_id,
                    arguments: program.arguments,
                    working_directory: program.working_directory,
                })
                .collect();
            json!(clients_of(
                &session_of(&session)?,
                folder.as_deref(),
                &programs
            ))
        }
        Rule::ReportingFolder {
            label,
            default_folder,
        } => match heard_folder_of(label.as_deref(), &default_folder) {
            HeardFolder::Default => json!({ "kind": "default" }),
            HeardFolder::Listed { label } => json!({ "kind": "listed", "label": label }),
        },
        Rule::IsHostAlive {
            session,
            started_at,
            desktop_app_running,
        } => {
            let session = session_of(&session)?;
            let started_at = optional(started_at, moment).ok()?;
            json!(is_host_alive(
                &session,
                |_| started_at,
                |_| desktop_app_running
            ))
        }
        Rule::Timings => json!({
            "maintenanceInterval": MAINTENANCE_INTERVAL.as_secs_f64(),
            "disconnectAfter": DEFAULT_DISCONNECT_AFTER.as_secs_f64(),
            "recordReadInterval": record_watch::READ_INTERVAL.as_secs_f64(),
            "resourceInterval": resource_monitor::DEFAULT_INTERVAL.as_secs_f64(),
            "firstUpdateCheck": release_version::FIRST_CHECK.as_secs_f64(),
        }),
        Rule::WatchedProcess { session } => json!(watched_process(&session_of(&session)?)),
        Rule::IsStillTheAgent {
            started_at,
            last_observed_at,
        } => {
            let started_at = optional(started_at, moment).ok()?;
            json!(is_still_the_agent(0, moment(last_observed_at)?, |_| {
                started_at
            }))
        }
        Rule::FocusPlan {
            host_kind,
            route,
            require_desktop_link,
            desktop_application,
        } => plan(focus_plan(
            host_kind,
            &route.route()?,
            require_desktop_link,
            desktop_application,
        )),
        Rule::DesktopRoute { session, client } => desktop_route(&session_of(&session)?, client)?,
    })
}

impl Route {
    fn route(self) -> Option<TabRoute> {
        Some(match self {
            Self::Ghostty => TabRoute::Ghostty {
                terminal_id: String::new(),
            },
            Self::DesktopClient => TabRoute::DesktopClient(String::new()),
            Self::NoTab { tab } => TabRoute::NoTab(tab.attempt()?),
        })
    }
}

fn plan(plan: FocusPlan) -> Value {
    match plan {
        FocusPlan::Nothing(tab) => json!({ "plan": "nothing", "tab": Tab::of(tab) }),
        FocusPlan::OpenLink => json!({ "plan": "openLink" }),
        FocusPlan::Raise { every_window } => {
            json!({ "plan": "raise", "everyWindow": every_window })
        }
    }
}

fn desktop_route(session: &SessionSnapshot, client: Client) -> Option<Value> {
    let route = match client {
        Client::Claude { record, started_at } => {
            let started_at = optional(started_at, moment).ok()?;
            let record = record
                .zip(session.agent_process_id)
                .and_then(|(record, process_id)| {
                    ClaudeSessionRecord::live(record.as_bytes(), process_id, started_at)
                });
            claude_route(session, record.as_ref())
        }
        Client::Codex { transcript_stem } => codex_route(session, transcript_stem.as_deref()),
    };
    Some(match route {
        TabRoute::DesktopClient(link) => json!({ "link": link }),
        TabRoute::NoTab(tab) => json!({ "noTab": Tab::of(tab) }),
        TabRoute::Ghostty { .. } | TabRoute::Window { .. } => return None,
    })
}

fn session_of(record: &Value) -> Option<SessionSnapshot> {
    SessionRecord::snapshot_of(record)
}

/// The sessions, or `None` when any of them cannot be read: an answer about the others alone
/// could be wrong.
fn sessions_of(records: &[Value]) -> Option<Vec<SessionSnapshot>> {
    records.iter().map(session_of).collect()
}
