//! What the status menu says, decided before any menu is built: the summary at its top, the
//! name of each state, the sessions it lists and what each line says, the title of the widget's
//! line, the account's limits and the machine's figures.
//!
//! The menu itself — its items, their order, what a click on one does and the question about a
//! broken session — is the shell's. Every text here is the Swift app's `MenuBarSummaryText`,
//! `MenuSessionLines`, `SessionAttentionAppearance` and `StatusMenu`, word for word.

use crate::resource_figures::{MachineFigure, format};
use crate::session::{SessionAttention, SessionAttentionCounts, SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::usage::AgentUsageLimits;
use crate::widget_card::{attention_summary_phrase, ordered_usage_limits};
use crate::widget_text::{ClockText, NO_NAME_YET, usage_text};

/// What the menu, the icon's tooltip and a screen reader say when nothing is counted — the words
/// the widget uses when it has nothing to show.
pub const NO_ACTIVE_SESSIONS: &str = "No active sessions";

/// The state's name where a person chooses it, and what a screen reader says for its mark.
pub const fn attention_name(attention: SessionAttention) -> &'static str {
    match attention {
        SessionAttention::NeedsPerson => "Needs You",
        SessionAttention::Working => "Working",
        SessionAttention::Done => "Done",
        SessionAttention::Quiet => "Idle",
        SessionAttention::Closed => "Closed",
    }
}

/// The same state the icon shows, in words: the menu's first line, the icon's tooltip and what
/// a screen reader is given — one sentence, so the three cannot drift apart.
///
/// A state holding nothing is left out, unlike in the icon: there a zero keeps the cell's place,
/// and in a sentence "0 done" is a word about something that did not happen.
pub fn summary_line(counts: SessionAttentionCounts) -> String {
    let parts: Vec<String> = SessionAttention::COUNTED
        .into_iter()
        .filter_map(|attention| {
            let count = counts.count_of(attention);
            (count > 0).then(|| attention_summary_phrase(attention, count))
        })
        .collect();
    if parts.is_empty() {
        return NO_ACTIVE_SESSIONS.to_owned();
    }
    parts.join(" · ")
}

/// One session as the status menu lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuSessionLine {
    /// What the click looks up at the moment it is made: a click is answered from the session as
    /// it is then, the rule the widget's rows follow.
    pub session_id: String,
    pub attention: SessionAttention,
    /// Kept for the mark, which a theme may draw as the session's own lamp.
    pub phase: SessionPhase,
    pub title: String,
    /// `false` only when a click could do nothing at all — and the title then says why.
    pub is_enabled: bool,
    /// A broken session whose click asks whether to end its agent, which the menu asks in place
    /// of its lines.
    pub leads_to_question: bool,
}

/// The sessions the menu lists, and what each line says, in the order they are handed over.
///
/// The caller hands them in the widget's order: a person who knows where a row sits in the
/// widget finds its line in the same place. A closed session is never listed, whatever `listing`
/// names (ADR-0002).
///
/// `can_end` answers whether something here can end the session's agent — the run of a headless
/// session, the agent left behind by a closed terminal. It is asked only about those two: their
/// lines read differently for the answer, and asking about the others walks the process tree
/// once per line, every time the menu opens, for nothing.
pub fn menu_session_lines(
    sessions: &[SessionSnapshot],
    listing: &[SessionAttention],
    mut can_end: impl FnMut(&SessionSnapshot) -> bool,
) -> Vec<MenuSessionLine> {
    sessions
        .iter()
        .filter_map(|snapshot| {
            let attention = snapshot.attention();
            if !SessionAttention::COUNTED.contains(&attention) || !listing.contains(&attention) {
                return None;
            }
            let name = menu_session_name(snapshot);
            let line = |title: String, is_enabled: bool, leads_to_question: bool| MenuSessionLine {
                session_id: snapshot.id().to_owned(),
                attention,
                phase: snapshot.phase,
                title,
                is_enabled,
                leads_to_question,
            };
            if snapshot.is_headless_run() {
                return Some(if can_end(snapshot) {
                    line(format!("{name} — headless run; end it…"), true, true)
                } else {
                    line(
                        format!("{name} — headless run, nothing here can end it"),
                        false,
                        false,
                    )
                });
            }
            if snapshot.phase != SessionPhase::TerminalClosed {
                return Some(line(name, true, false));
            }
            // The one click in the app that can end something, and it asks first. The ellipsis
            // is the menu's own way of saying a question follows.
            Some(if can_end(snapshot) {
                line(
                    format!("{name} — terminal closed; end its agent…"),
                    true,
                    true,
                )
            } else {
                line(
                    format!("{name} — terminal closed, nothing here can end it"),
                    false,
                    false,
                )
            })
        })
        .collect()
}

/// The name a row shows with the app's own row layout, and never nothing: a line in a menu with
/// no words in it cannot be told from a gap.
fn menu_session_name(snapshot: &SessionSnapshot) -> String {
    if let Some(title) = non_empty(snapshot.title.as_deref()) {
        return title.to_owned();
    }
    if let Some(project) = non_empty(snapshot.project_name.as_deref()) {
        return format!("{NO_NAME_YET} in {project}");
    }
    NO_NAME_YET.to_owned()
}

fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// The widget's line: one line in one place whether the widget is shown or not, and only its
/// title follows.
pub const fn widget_line_title(is_widget_visible: bool) -> &'static str {
    if is_widget_visible {
        "Hide Widget"
    } else {
        "Show Widget"
    }
}

/// A line of figures under the summary or above the actions: not a target, so it has a tooltip
/// rather than an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuDetailLine {
    pub title: String,
    pub tooltip: String,
}

/// The account's limits as one line: every agent's, in the order of their names, each in the
/// short form as of `now`, and each in full in the tooltip. Nothing when no agent has any.
///
/// `clock` writes a moment, as `usage_text` asks of it.
pub fn usage_line(
    limits: &[AgentUsageLimits],
    now: Moment,
    clock: &dyn Fn(Moment, ClockText) -> String,
) -> Option<MenuDetailLine> {
    let ordered = ordered_usage_limits(limits);
    if ordered.is_empty() {
        return None;
    }
    let title = ordered
        .iter()
        .map(|limits| usage_text(limits, Some(now), clock))
        .collect::<Vec<_>>()
        .join("  |  ");
    let tooltip = ordered
        .iter()
        .map(|limits| usage_text(limits, None, clock))
        .collect::<Vec<_>>()
        .join("\n");
    Some(MenuDetailLine { title, tooltip })
}

/// The machine's memory and load as one line, `machine` naming it as its system does — "Mac" in
/// the Swift app. The load is shared out over the cores, and left out while their number is not
/// known. The tooltip is the memory in use with its swap and pressure.
pub fn machine_line(machine: &str, figure: &MachineFigure) -> MenuDetailLine {
    let mut parts = vec![
        machine.to_owned(),
        format!("{} RAM", format::memory(figure.used)),
    ];
    if let (Some(load), Some(cores)) = (figure.load, figure.cores)
        && cores > 0
    {
        parts.push(format!("{} CPU", format::percent(load / f64::from(cores))));
    }
    MenuDetailLine {
        title: parts.join(" · "),
        tooltip: format::memory_in_use(figure),
    }
}
