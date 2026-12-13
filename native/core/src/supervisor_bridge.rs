//! The supervisor's small rules, for a shell that asks through the bridge (`session_reach`):
//! whether the sweep has work, whether a person's Claude is working, what the question to end an
//! agent says and which process an ending may reach, which folder an event came from, and
//! whether a remembered session still has its agent.
//!
//! The two asked often carry only what their rule reads — the rows' phases, a folder label — and
//! the three asked rarely carry whole sessions; which process an ending may reach carries its
//! two process numbers. The facts about processes are sent with the
//! question: none of these rules asks twice or in an order, so nothing here replays (ADR-0050 is
//! for the rules that do).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents_heard::HeardFolder;
use crate::end_agent_question::may_terminate;
use crate::engine_bridge::moment;
use crate::memory_files::SessionRecord;
use crate::session::{SessionPhase, SessionSnapshot};
use crate::session_reach::{
    EndAgentReason, claude_is_working, end_agent_name, has_maintenance_work_in, is_host_alive,
    reporting_folder_of,
};
use crate::widget_settings::ClosedSessionRetention;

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
        #[serde(rename = "processId")]
        process_id: i32,
        #[serde(rename = "ownProcessId")]
        own_process_id: i32,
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
        Rule::ReportingFolder {
            label,
            default_folder,
        } => match reporting_folder_of(label.as_deref(), &default_folder) {
            HeardFolder::Default => json!({ "kind": "default" }),
            HeardFolder::Listed { label } => json!({ "kind": "listed", "label": label }),
        },
        Rule::IsHostAlive {
            session,
            started_at,
            desktop_app_running,
        } => {
            let session = session_of(&session)?;
            let started_at = match started_at {
                Some(seconds) => Some(moment(seconds)?),
                None => None,
            };
            json!(is_host_alive(
                &session,
                |_| started_at,
                |_| desktop_app_running
            ))
        }
    })
}

fn session_of(record: &Value) -> Option<SessionSnapshot> {
    SessionRecord::deserialize(record).ok()?.snapshot()
}

/// The sessions, or `None` when any of them cannot be read: an answer about the others alone
/// could be wrong.
fn sessions_of(records: &[Value]) -> Option<Vec<SessionSnapshot>> {
    records.iter().map(session_of).collect()
}
