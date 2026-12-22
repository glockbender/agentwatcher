//! What a row of the widget says in words and numbers, decided before anything is drawn.
//!
//! The row's own texts: its name, the text of each part, the counters and what each counts,
//! the context and the timer. And the two lines the hover card spends on the work a session is
//! waiting on and the work it left running; the card itself is `widget_card`. And the usage
//! line under the rows, whose times the caller writes in the system's own way.
//!
//! Every text here is the Swift app's `WidgetText.swift`, word for word: a row on one system and
//! a row on the other must not say one fact two ways.

use core::time::Duration;

use crate::session::{ActivityKind, SessionSnapshot, SessionThreadKind, UserInputRequestKind};
use crate::time::Moment;
use crate::usage::{AgentUsageLimits, UsageWindow};
use crate::widget_row::{ContextStyle, ModelStyle, NameStyle, RowLayout, RowPart};
use crate::wire::{AgentSource, BackgroundWorkKind, SessionClientKind};

/// Stands where a name would be, and is not one. In brackets because nothing an agent writes
/// arrives in brackets, so the row needs no second reading.
pub const NO_NAME_YET: &str = "[still no name]";

/// Ends the stand-in in a row to say its hover card explains it. Last, because a row too
/// narrow for its name is cut in the middle and keeps the end.
pub const NO_NAME_MARK: &str = "ⓘ";

/// Where the session runs, as the card and the `host` part say it.
pub const fn client_kind_name(kind: SessionClientKind) -> &'static str {
    match kind {
        SessionClientKind::Desktop => "Desktop",
        SessionClientKind::Cli => "CLI",
        SessionClientKind::Background => "Background",
        SessionClientKind::Headless => "Headless",
    }
}

/// The order the row's counters stand in, so they never swap places between two refreshes.
///
/// An MCP server's question first: the lamp says only that something is being asked, and this
/// is what. Then compaction and the advisor: while either runs the session is doing nothing
/// else. Written out rather than taken from `ActivityKind::ALL`, so a kind added there is drawn
/// nowhere until it is given its place here.
pub const COUNTER_ORDER: [ActivityKind; 7] = [
    ActivityKind::Elicitation,
    ActivityKind::Compaction,
    ActivityKind::Advisor,
    ActivityKind::Subagent,
    ActivityKind::Shell,
    ActivityKind::BackgroundTask,
    ActivityKind::Tool,
];

/// The activity counters a row shows, in `COUNTER_ORDER`, each kind with what it counts and
/// none with nothing to count.
///
/// The question of an MCP server is counted from the session's open dialogs, not from its
/// calls: it is something the session waits on, not work it started. Background work is
/// counted from the session's own list where it gave one (`drawn_background_work`).
pub fn activity_counts(snapshot: &SessionSnapshot) -> Vec<(ActivityKind, usize)> {
    COUNTER_ORDER
        .into_iter()
        .filter_map(|kind| {
            let count = match kind {
                ActivityKind::BackgroundTask => drawn_background_work(snapshot).len(),
                ActivityKind::Elicitation => snapshot
                    .unanswered_dialogs()
                    .iter()
                    .filter(|dialog| dialog.kind == Some(UserInputRequestKind::Elicitation))
                    .count(),
                _ => snapshot
                    .activities
                    .iter()
                    .filter(|activity| activity.kind == kind)
                    .count(),
            };
            (count > 0).then_some((kind, count))
        })
        .collect()
}

/// The number beside a counter's symbol, or none when the number can only ever be one: a
/// session compacts one context, consults one advisor and is asked one question at a time.
pub fn counter_text(kind: ActivityKind, count: usize) -> Option<String> {
    match kind {
        ActivityKind::Compaction | ActivityKind::Advisor | ActivityKind::Elicitation => None,
        ActivityKind::Subagent
        | ActivityKind::Shell
        | ActivityKind::BackgroundTask
        | ActivityKind::Tool => Some(count.to_string()),
    }
}

/// A counter in words, for its tooltip and the card: the number is what raises the question,
/// so the number belongs in the answer.
pub fn activity_name(kind: ActivityKind, count: usize) -> String {
    let counted =
        |one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
    match kind {
        ActivityKind::Advisor => "asking the advisor".to_owned(),
        ActivityKind::Compaction => "compacting context".to_owned(),
        ActivityKind::Elicitation => "your answer to an MCP server".to_owned(),
        ActivityKind::Subagent => counted("subagent", "subagents"),
        ActivityKind::Shell => counted("shell command", "shell commands"),
        ActivityKind::BackgroundTask => counted("background task", "background tasks"),
        ActivityKind::Tool => counted("tool call", "tool calls"),
    }
}

/// What the session is waiting on, as one line: `waiting on 1 subagent · 2 shell commands`, or
/// nothing. Background work is left out: the turn is not waiting on it, and it has a line of its
/// own (`background_work_text`).
pub fn activities_text(snapshot: &SessionSnapshot) -> String {
    let listed: Vec<String> = activity_counts(snapshot)
        .into_iter()
        .filter(|(kind, _)| *kind != ActivityKind::BackgroundTask)
        .map(|(kind, count)| activity_name(kind, count))
        .collect();
    if listed.is_empty() {
        return String::new();
    }
    format!("waiting on {}", listed.join(" · "))
}

/// What the last turn left running, as one line: `still running in the background: 1 shell
/// command · 1 monitor`, or nothing.
pub fn background_work_text(snapshot: &SessionSnapshot) -> String {
    let drawn = drawn_background_work(snapshot);
    let listed: Vec<String> = BackgroundWorkKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let count = drawn.iter().filter(|drawn| **drawn == kind).count();
            (count > 0).then(|| background_work_name(kind, count))
        })
        .collect();
    if listed.is_empty() {
        return String::new();
    }
    format!("still running in the background: {}", listed.join(" · "))
}

/// The background work a row draws, which is deliberately not the whole list the session
/// reported.
///
/// The session's own list replaces the calls this app counted rather than adding to them: a
/// command sent to the background is in both. A subagent is dropped from it — it already has a
/// symbol of its own (measured on Claude Code 2.1.272: a `Stop` sent while a spawned agent
/// worked carried `type: "subagent"`). With no list at all the background calls the app counted
/// stand in for it, as `other`.
fn drawn_background_work(snapshot: &SessionSnapshot) -> Vec<BackgroundWorkKind> {
    let reported = snapshot.background_work.clone().unwrap_or_else(|| {
        snapshot
            .activities
            .iter()
            .filter(|activity| activity.kind == ActivityKind::BackgroundTask)
            .map(|_| BackgroundWorkKind::Other)
            .collect()
    });
    reported
        .into_iter()
        .filter(|kind| *kind != BackgroundWorkKind::Subagent)
        .collect()
}

fn background_work_name(kind: BackgroundWorkKind, count: usize) -> String {
    let (one, many) = match kind {
        BackgroundWorkKind::Shell => ("shell command", "shell commands"),
        BackgroundWorkKind::Subagent => ("subagent", "subagents"),
        BackgroundWorkKind::Monitor => ("monitor", "monitors"),
        BackgroundWorkKind::Workflow => ("workflow", "workflows"),
        // A kind this app has no word for: "task" says what every one of them is.
        BackgroundWorkKind::Other => ("task", "tasks"),
    };
    format!("{count} {}", if count == 1 { one } else { many })
}

/// How much of the context window the session has used, when it was reported.
///
/// A share nobody reported falls back to the count rather than to nothing: a blank column
/// would read as "context unknown" for a session whose context is known.
pub fn widget_context_text(snapshot: &SessionSnapshot, style: ContextStyle) -> Option<String> {
    let telemetry = snapshot.context_telemetry?;
    let tokens = compact_token_count(telemetry.total_input_tokens);
    let Some(percentage) = telemetry.used_percentage else {
        return Some(tokens);
    };
    let share = format!("{}%", whole(percentage));
    Some(match style {
        ContextStyle::Percent => share,
        ContextStyle::Tokens => tokens,
        ContextStyle::Both => format!("{share} · {tokens}"),
    })
}

/// What a row calls the session it shows, or nothing.
///
/// The agent's own name for it wherever the agent has given one. Otherwise, under
/// `NameStyle::Fallback`, the directory it works in, marked as the stand-in it is — a bare
/// project name would read as a name the agent chose. `marked` ends the stand-in in
/// `NO_NAME_MARK`; it is off for what assistive technology reads. An empty name is no name, and
/// a name of spaces is one: the Swift app asks only whether the text is empty.
pub fn row_name(snapshot: &SessionSnapshot, layout: &RowLayout, marked: bool) -> Option<String> {
    if !layout.shows(RowPart::Name) {
        return None;
    }
    if let Some(title) = non_empty(snapshot.title.as_deref()) {
        return Some(title.to_owned());
    }
    if layout.name_style() != NameStyle::Fallback {
        return None;
    }
    non_empty(snapshot.project_name.as_deref()).map(|project| {
        let mark = if marked {
            format!(" {NO_NAME_MARK}")
        } else {
            String::new()
        };
        format!("{NO_NAME_YET} in {project}{mark}")
    })
}

/// What one text part of a row says, or nothing when the session has nothing to say there or
/// the part is not text at all. The words are the hover card's.
pub fn row_part_text(
    part: RowPart,
    snapshot: &SessionSnapshot,
    layout: &RowLayout,
) -> Option<String> {
    match part {
        RowPart::Name => row_name(snapshot, layout, true),
        RowPart::Project => non_empty(snapshot.project_name.as_deref()).map(str::to_owned),
        RowPart::Branch => non_empty(snapshot.git_branch.as_deref()).map(str::to_owned),
        RowPart::Model => {
            let model = non_empty(snapshot.model_name.as_deref())?;
            // Codex is the only agent that writes an effort, so a Claude row draws the same
            // thing either way rather than an empty separator.
            match non_empty(snapshot.reasoning_effort.as_deref()) {
                Some(effort) if layout.model_style() == ModelStyle::Effort => {
                    Some(format!("{model} · {effort}"))
                }
                _ => Some(model.to_owned()),
            }
        }
        RowPart::Host => snapshot
            .host_kind()
            .map(|kind| client_kind_name(kind).to_owned()),
        RowPart::Thread => thread_text(snapshot),
        RowPart::Timer
        | RowPart::Lamp
        | RowPart::Agent
        | RowPart::Fault
        | RowPart::Counters
        | RowPart::Context
        | RowPart::Resources
        | RowPart::Gap => None,
    }
}

/// Whose thread a row is, when it is not a person's own. Claude never says.
pub fn thread_text(snapshot: &SessionSnapshot) -> Option<String> {
    match snapshot.thread_kind {
        None | Some(SessionThreadKind::User) => None,
        Some(SessionThreadKind::Subagent) => Some(
            snapshot
                .thread_nickname
                .as_ref()
                .map_or_else(|| "subagent".to_owned(), |name| format!("subagent {name}")),
        ),
        Some(SessionThreadKind::Review) => Some("review thread".to_owned()),
    }
}

/// Time since the session's last event in three characters: a number and its unit. The unit
/// changes rather than the width — seconds, minutes, hours, then days up to 99.
///
/// A clock that ran backwards reads as `0s` rather than as a negative age. The seconds are
/// rounded half away from zero, as Swift's `rounded()` does. Where Swift's `Int(_:)` would stop
/// the app — no number, or one past the range of an integer — this reads `0s` and `99d`.
pub fn compact_elapsed(interval_seconds: f64) -> String {
    let seconds = whole(interval_seconds).max(0);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    format!("{}d", (hours / 24).min(99))
}

/// `compact_elapsed` of the time from `earlier` to `later`, which may be negative.
pub fn compact_elapsed_between(later: Moment, earlier: Moment) -> String {
    let nanoseconds = i128::from(later.unix_nanoseconds()) - i128::from(earlier.unix_nanoseconds());
    #[expect(
        clippy::cast_precision_loss,
        reason = "the difference of two moments is held to well under a microsecond, and the \
                  timer shows whole seconds"
    )]
    let seconds = nanoseconds as f64 / 1e9;
    compact_elapsed(seconds)
}

/// Which of the two ways the usage line writes a moment: the time of day where a reset is less
/// than a day after the figure was taken, and the weekday where it is further. How either reads
/// — 24 hours or 12, the names of days — is the system's, so the caller writes it (on macOS the
/// templates `jmm` and `EEE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockText {
    TimeOfDay,
    Weekday,
}

/// The line under the divider: an account's windows, when they start again, and when the
/// figures were taken — `Claude  ·  5h 21% till 22:30  ·  7d 3% till Fri  ·  as of 14:05`.
///
/// Times are written out, never counted down: a countdown would change the line, and rebuild
/// the list, on every sweep. A reset that is not after the figure says nothing about the window
/// now and is left out. With `compact_at` the line is the menu's short form for that moment: a
/// window whose reset has passed reads `expired`, and one with no reset after the figure reads
/// `stale` once a whole window's length has gone by since it was taken.
pub fn usage_text(
    limits: &AgentUsageLimits,
    compact_at: Option<Moment>,
    clock: &dyn Fn(Moment, ClockText) -> String,
) -> String {
    // The account, not the product: these are the limits of a Claude subscription, not of
    // Claude Code, so this deliberately differs from the agent's name on the card.
    let source = match limits.source {
        AgentSource::Claude => "Claude",
        AgentSource::Codex => "Codex",
    };
    let window = |name: &str, window: Option<UsageWindow>, length: Duration| {
        let window = window?;
        let used = format!("{name} {}%", whole(window.used_percentage));
        let reset = window.resets_at.filter(|reset| *reset > limits.observed_at);
        if let Some(moment) = compact_at {
            return Some(match reset {
                Some(reset) if reset <= moment => format!("{name} expired"),
                None if limits.observed_at.after(length) <= moment => format!("{name} stale"),
                Some(_) | None => used,
            });
        }
        let Some(reset) = reset else {
            return Some(used);
        };
        let style = if reset < limits.observed_at.after(DAY) {
            ClockText::TimeOfDay
        } else {
            ClockText::Weekday
        };
        Some(format!("{used} till {}", clock(reset, style)))
    };
    let windows: Vec<String> = [
        window("5h", limits.five_hour, FIVE_HOURS),
        window("7d", limits.seven_day, SEVEN_DAYS),
    ]
    .into_iter()
    .flatten()
    .collect();
    if compact_at.is_some() {
        if windows.is_empty() {
            return source.to_owned();
        }
        return format!("{source} {}", windows.join(" · "));
    }
    let taken = format!("as of {}", clock(limits.observed_at, ClockText::TimeOfDay));
    std::iter::once(source.to_owned())
        .chain(windows)
        .chain(std::iter::once(taken))
        .collect::<Vec<_>>()
        .join("  ·  ")
}

/// When the short form of `usage_text` next says something else, or `None` when it never will: a
/// window's reset after the figure, and for a window without one the end of its length. An app at
/// rest wakes for it once instead of looking again and again.
pub fn short_usage_changes_at(limits: &[AgentUsageLimits], now: Moment) -> Option<Moment> {
    limits
        .iter()
        .flat_map(|limits| {
            [
                (limits.five_hour, FIVE_HOURS),
                (limits.seven_day, SEVEN_DAYS),
            ]
            .map(|(window, length)| {
                Some(
                    window?
                        .resets_at
                        .filter(|reset| *reset > limits.observed_at)
                        .unwrap_or_else(|| limits.observed_at.after(length)),
                )
            })
        })
        .flatten()
        .filter(|moment| *moment > now)
        .min()
}

const FIVE_HOURS: Duration = Duration::from_hours(5);
const DAY: Duration = Duration::from_hours(24);
const SEVEN_DAYS: Duration = Duration::from_hours(7 * 24);

pub(crate) fn compact_token_count(value: i64) -> String {
    if value >= 1_000 {
        format!("{}k", value / 1_000)
    } else {
        value.to_string()
    }
}

/// A number rounded half away from zero to a whole one, as Swift's `Int(x.rounded())` gives it
/// for every number it accepts. No number is 0; one past the range stops at its end.
pub(crate) fn whole(value: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a number past the range of the count stops at its end, and no number is 0"
    )]
    let rounded = value.round() as i64;
    rounded
}

/// The text, unless it is empty. Blank is not empty: a name of spaces is still a name.
fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}
