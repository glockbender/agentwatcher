//! What the status menu says and what its icon decides, for a shell that asks through the
//! bridge (`menu`, `menu_icon`), and the widget's counter of hidden rows, which says the same
//! words about the people waiting.
//!
//! Where a menu line depends on whether an agent can be ended, the shell is asked only about
//! the sessions the line reads it for: the first answer names them (`asks`), and the shell asks
//! again with what it found. Finding out walks the process tree, which the other lines do not
//! need.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::memory_files::SessionRecord;
use crate::menu::{
    attention_name, machine_line, menu_session_lines, summary_line, widget_line_title,
};
use crate::menu_icon::{breath_fraction, grid_columns, sphere_layout};
use crate::resource_figures::{MachineFigure, ResourceFigure};
use crate::resources::MemoryPressure;
use crate::session::{SessionAttention, SessionAttentionCounts, SessionSnapshot};
use crate::widget_card::overflow_badge;

/// The summary line for counts of needs you, working, done and idle.
pub(crate) fn summary(counts: [usize; 4]) -> Value {
    let [needs_person, working, done, quiet] = counts;
    json!(summary_line(SessionAttentionCounts {
        needs_person,
        working,
        done,
        quiet,
    }))
}

/// Each state's name where a person picks it, by the state's own name.
pub(crate) fn attention_names() -> Value {
    Value::Object(
        SessionAttention::ALL
            .into_iter()
            .map(|attention| {
                (
                    attention.name().to_owned(),
                    json!(attention_name(attention)),
                )
            })
            .collect(),
    )
}

/// The widget line's title.
pub(crate) fn widget_title(is_widget_visible: bool) -> Value {
    json!(widget_line_title(is_widget_visible))
}

/// The lines for `sessions`, or `{"asks": [ids]}` when a line needs to know whether an agent
/// can be ended and `endable` does not say. `None` when a session or a state cannot be read.
pub(crate) fn session_lines(
    sessions: &[Value],
    listing: &[String],
    endable: &BTreeMap<String, bool>,
) -> Option<Value> {
    let snapshots: Vec<SessionSnapshot> = sessions
        .iter()
        .map(|session| SessionRecord::deserialize(session).ok()?.snapshot())
        .collect::<Option<_>>()?;
    let listing: Vec<SessionAttention> = listing
        .iter()
        .map(|name| SessionAttention::named(name))
        .collect::<Option<_>>()?;
    let mut unanswered = BTreeSet::new();
    let lines = menu_session_lines(&snapshots, &listing, |snapshot| {
        endable.get(snapshot.id()).copied().unwrap_or_else(|| {
            unanswered.insert(snapshot.id().to_owned());
            false
        })
    });
    if !unanswered.is_empty() {
        return Some(json!({ "asks": unanswered }));
    }
    Some(json!({ "lines": lines.iter().map(|line| json!({
        "sessionID": line.session_id,
        "attention": line.attention.name(),
        "phase": line.phase.name(),
        "title": line.title,
        "isEnabled": line.is_enabled,
        "leadsToQuestion": line.leads_to_question,
    })).collect::<Vec<_>>() }))
}

/// The machine's memory and load, as the menu line reads them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Machine {
    physical: u64,
    used: u64,
    swap_used: u64,
    #[serde(default)]
    pressure: Option<String>,
    #[serde(default)]
    cores: Option<u32>,
    #[serde(default)]
    load: Option<f64>,
}

/// The machine line and its tooltip, `machine` naming the system. `None` for a pressure this
/// core does not know.
pub(crate) fn machine(machine: &str, figure: &Machine) -> Option<Value> {
    let pressure = match figure.pressure.as_deref() {
        None => None,
        Some("normal") => Some(MemoryPressure::Normal),
        Some("warning") => Some(MemoryPressure::Warning),
        Some("critical") => Some(MemoryPressure::Critical),
        Some(_) => return None,
    };
    // The line reads none of the shares of the machine: only its memory and load.
    let nothing = ResourceFigure {
        footprint: 0,
        cpu_load: None,
    };
    let line = machine_line(
        machine,
        &MachineFigure {
            physical: figure.physical,
            used: figure.used,
            swap_used: figure.swap_used,
            pressure,
            cores: figure.cores,
            load: figure.load,
            agents: nothing,
            applications: nothing,
            agent_watch: None,
            left_behind: nothing,
            everything_else: nothing,
        },
    );
    Some(json!({ "title": line.title, "tooltip": line.tooltip }))
}

/// Where each of `count` cells stands, as columns of indices, top first.
pub(crate) fn grid(count: usize) -> Value {
    json!(grid_columns(count))
}

/// Each count's share of the sphere and its angle, clockwise from twelve.
pub(crate) fn sphere(counts: &[usize], needs_person_first: bool) -> Value {
    Value::Array(
        sphere_layout(counts, needs_person_first)
            .into_iter()
            .map(|share| json!({ "share": share.share, "angle": share.angle }))
            .collect(),
    )
}

/// How opaque each mark of `depths` is at one point of the breath.
pub(crate) fn breaths(depths: &[f64], phase: f64) -> Value {
    json!(
        depths
            .iter()
            .map(|depth| breath_fraction(*depth, phase))
            .collect::<Vec<_>>()
    )
}

/// The widget's counter of hidden rows, or `null` when every row is in view.
pub(crate) fn overflow(hidden: usize, needing_you: usize) -> Value {
    overflow_badge(hidden, needing_you).map_or(
        Value::Null,
        |badge| json!({ "count": badge.count, "needingYou": badge.needing_you }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::query;

    fn ask(question: &Value) -> Option<Value> {
        let answer = query(question.to_string().as_bytes())?;
        serde_json::from_slice::<Value>(&answer)
            .ok()
            .map(|answer| answer["result"].clone())
    }

    fn session(label: &str, phase: &str, client: &str) -> Value {
        json!({ "id": format!("claude:{label}"), "source": "claude", "arrivalIndex": 0,
            "mode": "unknown", "phase": phase, "lastObservedAt": 800_000_000,
            "title": label, "clientKind": client, "activities": [] })
    }

    #[test]
    fn a_line_that_reads_whether_an_agent_can_be_ended_asks_first() {
        let sessions = json!([
            session("run", "executing", "headless"),
            session("plain", "idle", "cli")
        ]);
        let question = |endable: Value| {
            json!({ "op": "menuSessionLines", "sessions": sessions,
                "listing": ["needsPerson", "working", "done", "quiet"], "endable": endable })
        };
        assert_eq!(
            ask(&question(json!({}))),
            Some(json!({ "asks": ["claude:run"] }))
        );
        let answer = ask(&question(json!({ "claude:run": true }))).unwrap_or_default();
        assert_eq!(answer["lines"][0]["title"], "run — headless run; end it…");
        assert_eq!(answer["lines"][0]["leadsToQuestion"], true);
        assert_eq!(answer["lines"][1]["title"], "plain");
        assert_eq!(
            ask(
                &json!({ "op": "menuSessionLines", "sessions": [{ "id": "x" }],
                "listing": [], "endable": {} })
            ),
            None
        );
    }

    #[test]
    fn the_menu_and_the_icon_answer_through_the_bridge() {
        assert_eq!(
            ask(&json!({ "op": "menuSummary", "counts": [1, 2, 0, 0] })),
            Some(json!("1 needs you · 2 working"))
        );
        assert_eq!(
            ask(&json!({ "op": "attentionNames" })).unwrap_or_default()["quiet"],
            "Idle"
        );
        assert_eq!(
            ask(&json!({ "op": "widgetLineTitle", "isWidgetVisible": true })),
            Some(json!("Hide Widget"))
        );
        assert_eq!(
            ask(&json!({ "op": "machineLine", "machine": "Mac", "figure": {
                "physical": 17_179_869_184_u64, "used": 10_737_418_240_u64, "swapUsed": 0,
                "cores": 8, "load": 2.0 } })),
            Some(
                json!({ "title": "Mac · 10.0 GB RAM · 25% CPU", "tooltip": "10.0 GB of 16.0 GB" })
            )
        );
        assert_eq!(
            ask(&json!({ "op": "iconGrid", "count": 3 })),
            Some(json!([[1, 2], [0]]))
        );
        assert_eq!(
            ask(&json!({ "op": "sphereLayout", "counts": [1, 1], "needsPersonFirst": false })),
            Some(json!([{ "share": 0.5, "angle": 0.0 }, { "share": 0.5, "angle": 180.0 }]))
        );
        assert_eq!(
            ask(&json!({ "op": "breaths", "depths": [0.0, 0.5], "phase": 0.5 })),
            Some(json!([1.0, 0.5]))
        );
        assert_eq!(
            ask(&json!({ "op": "overflowBadge", "hidden": 3, "needingYou": 1 })),
            Some(json!({ "count": "+3", "needingYou": " · 1 needs you" }))
        );
        assert_eq!(
            ask(&json!({ "op": "overflowBadge", "hidden": 0, "needingYou": 0 })),
            Some(Value::Null)
        );
    }
}
