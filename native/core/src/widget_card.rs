//! The hover card of a widget row, and the words it is made of, decided before anything is drawn.
//!
//! Everything the card knows about the session itself is written here: the name or why there is
//! none, what the session is and how its lamp reads, the model, the place, the time since its
//! last event, the work, the context, memory and processor, a fault and the wait before the row
//! can be dismissed. The line about where a click on the row leads is handed in ready by the
//! caller, because it is asked of the system.
//!
//! Beside the card: when it appears, stays and closes (`HoverCardState`), and what the list the
//! cards belong to decides without points — the order of its rows, which usage lines it shows
//! and what its counters of hidden rows say.
//!
//! Every text here was written word for word from the Swift app's `WidgetText.swift`,
//! `SessionLamp.swift`, `SessionAttentionAppearance.swift` and `HUDSessionListView.swift`, and is
//! checked against what they printed (`Fixtures/WidgetText`).

use crate::ordering::{SessionBlock, SessionOrder, SessionOrdering};
use crate::presence::{self, RowDismissal};
use crate::resource_figures::{ResourceFigure, format};
use crate::session::{
    MonitoringFault, SessionAttention, SessionPhase, SessionSnapshot, UserInputRequestKind,
};
use crate::session_reach::{AgentEnding, SessionReach};
use crate::time::Moment;
use crate::usage::AgentUsageLimits;
use crate::widget_row::{CardResources, RowLayout, RowPart};
use crate::widget_text::{
    activities_text, background_work_text, client_kind_name, compact_elapsed_between,
    compact_token_count, thread_text, whole,
};
use crate::wire::AgentSource;

/// Everything the widget shows, as one value.
///
/// One value because the widget redraws when what it shows changes, and that rule can only be
/// stated over the whole of it. The lamp's colours stay out: a change of scheme rebuilds every
/// row whatever the sessions did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WidgetState {
    pub sessions: Vec<SessionSnapshot>,
    pub usage_limits: Vec<AgentUsageLimits>,
    /// What the widget says instead of "No active sessions" when nothing can report to it.
    /// Decided outside: the answer lives in other programs' configuration files. `None` is the
    /// ordinary case.
    pub complaint: Option<String>,
}

/// The most usage lines the widget shows: one per agent.
pub const MAX_USAGE_LINES: usize = 2;

/// Every agent's limits in the order the widget and the menu write them: by the agents' spelled
/// names. Two of one agent keep no promised order between them.
pub fn ordered_usage_limits(limits: &[AgentUsageLimits]) -> Vec<&AgentUsageLimits> {
    let mut ordered: Vec<&AgentUsageLimits> = limits.iter().collect();
    ordered.sort_by_key(|limits| limits.source.name());
    ordered
}

/// The usage lines the widget shows: the first `MAX_USAGE_LINES` in `ordered_usage_limits`.
pub fn shown_usage_limits(limits: &[AgentUsageLimits]) -> Vec<&AgentUsageLimits> {
    let mut shown = ordered_usage_limits(limits);
    shown.truncate(MAX_USAGE_LINES);
    shown
}

/// The order rows appear in when nobody has chosen another: the order sessions arrived in,
/// closed ones last.
///
/// Live sessions never move. Sorting by the most recent event kept lifting whichever session
/// spoke last to the top, so a row moved out from under the pointer every few seconds — that is
/// `SessionOrder::RecentActivity`, for a person who asks for it. A disconnected session stays
/// put: `no signal` is reversible, and sinking it would move the row twice for nothing.
pub fn ordered_for_display(sessions: &[SessionSnapshot]) -> Vec<&SessionSnapshot> {
    // The arrival order reads no clock and remembers nothing, so the moment is never looked at.
    SessionOrdering::new().order(
        sessions,
        SessionOrder::Arrival,
        &SessionBlock::DEFAULT_ORDER,
        Moment::from_unix_nanoseconds(i64::MIN),
    )
}

/// How many sessions are in a state, as the menu's summary line and the widget's counters say
/// it.
pub fn attention_summary_phrase(attention: SessionAttention, count: usize) -> String {
    match attention {
        SessionAttention::NeedsPerson if count == 1 => "1 needs you".to_owned(),
        SessionAttention::NeedsPerson => format!("{count} need you"),
        SessionAttention::Working => format!("{count} working"),
        SessionAttention::Done => format!("{count} done"),
        // `quiet` in the code, "idle" to a person: the lamp's name for the phase most of these
        // sessions are in.
        SessionAttention::Quiet => format!("{count} idle"),
        SessionAttention::Closed => format!("{count} closed"),
    }
}

/// What a counter of hidden rows says, drawn over the row at the list's edge.
///
/// The count alone, without an arrow: the corner it stands in already says which way its rows
/// lie. When some of them need a person, the counter names them too, in that state's colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverflowBadge {
    /// `+5`, in the counter's own colour.
    pub count: String,
    /// ` · 2 need you`, separator included, in the colour of needs you; its presence is also
    /// what gives the counter's border that colour.
    pub needing_you: Option<String>,
}

/// The counter for `hidden` rows past one edge, `needing_you` of them waiting for a person, or
/// nothing when every row is in view.
pub fn overflow_badge(hidden: usize, needing_you: usize) -> Option<OverflowBadge> {
    (hidden > 0).then(|| OverflowBadge {
        count: format!("+{hidden}"),
        needing_you: (needing_you > 0).then(|| {
            format!(
                " · {}",
                attention_summary_phrase(SessionAttention::NeedsPerson, needing_you)
            )
        }),
    })
}

/// What to do with the hover card, given what just happened to the pointer or to the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverCardAction {
    /// Nothing — by far the commonest answer, and the one that keeps a card alive while the
    /// list is rebuilt underneath it.
    None,
    /// Start the countdown. Nothing is shown until it finishes.
    Arm { session_id: String },
    /// Put the card in front of this session's row, now.
    Present { session_id: String },
    /// The pointer is still on this session, but the row it was on has been replaced: put the
    /// row's highlight back, and restate whatever the card is showing.
    Reattach { session_id: String },
    /// Put the card away and stop waiting.
    Dismiss,
}

/// When the hover card appears, stays and closes.
///
/// Free of any view, because this is where the mistakes happen and a view is what makes them
/// hard to check. Both of the ones below were found in the running app rather than in a test:
///
/// - a rebuild hands the pointer a new view for the same session, and that view reports an
///   arrival although the pointer never moved. Re-arming on it restarted the countdown on every
///   event, so on a busy session — the one most worth inspecting — the card never appeared;
/// - a card stayed open above a session that had already left the list.
///
/// Its whole state is the session the pointer is on. How long the countdown runs is the theme's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HoverCardState {
    hovered_session_id: Option<String>,
}

impl HoverCardState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The session the pointer is on, or `None` when it is on none.
    pub fn hovered_session_id(&self) -> Option<&str> {
        self.hovered_session_id.as_deref()
    }

    pub fn pointer_entered(&mut self, session_id: &str) -> HoverCardAction {
        if self.hovered_session_id() == Some(session_id) {
            return HoverCardAction::None;
        }
        self.hovered_session_id = Some(session_id.to_owned());
        HoverCardAction::Arm {
            session_id: session_id.to_owned(),
        }
    }

    /// Reported by a row. Only the row the pointer is actually on may close the card: a row
    /// rebuilt behind the pointer reports its own exit on the way out, and acting on that would
    /// close the card under a pointer that never moved.
    pub fn pointer_left(&mut self, session_id: &str) -> HoverCardAction {
        if self.hovered_session_id() != Some(session_id) {
            return HoverCardAction::None;
        }
        self.pointer_left_widget()
    }

    /// Reported by the widget itself, the one view that cannot miss the pointer leaving: a row
    /// replaced under a resting pointer never gets to report anything.
    pub fn pointer_left_widget(&mut self) -> HoverCardAction {
        if self.hovered_session_id.take().is_none() {
            return HoverCardAction::None;
        }
        HoverCardAction::Dismiss
    }

    /// The countdown that `Arm` started has finished. The pointer may have left, or moved to
    /// another row, in the meantime.
    pub fn countdown_finished(&self, session_id: &str) -> HoverCardAction {
        if self.hovered_session_id() == Some(session_id) {
            HoverCardAction::Present {
                session_id: session_id.to_owned(),
            }
        } else {
            HoverCardAction::None
        }
    }

    /// The list has been rebuilt, which happens on every event.
    pub fn sessions_changed<'a>(
        &mut self,
        live_session_ids: impl IntoIterator<Item = &'a str>,
    ) -> HoverCardAction {
        let Some(hovered) = self.hovered_session_id.clone() else {
            return HoverCardAction::None;
        };
        if live_session_ids.into_iter().any(|id| id == hovered) {
            return HoverCardAction::Reattach {
                session_id: hovered,
            };
        }
        self.hovered_session_id = None;
        HoverCardAction::Dismiss
    }
}

/// The lamp's outline, the half of its look a person cannot change. It is what keeps the dot
/// from depending on its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LampShape {
    /// A session that still speaks.
    Disc,
    /// A session that has stopped speaking: no signal, or closed.
    Ring,
    /// A turn stopped by a usage limit.
    Pause,
}

/// The lamp's outline for a session in `phase`.
pub const fn lamp_shape(phase: SessionPhase) -> LampShape {
    match phase {
        SessionPhase::Disconnected | SessionPhase::SessionClosed => LampShape::Ring,
        SessionPhase::RateLimited => LampShape::Pause,
        SessionPhase::Idle
        | SessionPhase::Planning
        | SessionPhase::Executing
        | SessionPhase::WaitingForChildren
        | SessionPhase::WaitingForUser
        | SessionPhase::Completed
        | SessionPhase::Failed
        | SessionPhase::TerminalClosed => LampShape::Disc,
    }
}

/// The lamp in words, since a dot cannot be read aloud. A scheme changes the colour and the
/// motion, never these words.
pub fn lamp_word(snapshot: &SessionSnapshot) -> &'static str {
    match snapshot.phase {
        SessionPhase::Idle => "idle",
        SessionPhase::Planning => "planning",
        SessionPhase::Executing => "working",
        SessionPhase::WaitingForChildren => "waiting for subtasks",
        // A wait restored from a file that did not record the kind reads as the commonest one.
        SessionPhase::WaitingForUser => match snapshot.user_input_request_kind() {
            Some(UserInputRequestKind::Approval) | None => "approval needed",
            Some(UserInputRequestKind::Selection) => "choice needed",
            Some(UserInputRequestKind::Elicitation) => "input needed",
        },
        SessionPhase::Completed => "completed",
        SessionPhase::RateLimited => "limit reached",
        SessionPhase::Failed => "failed",
        SessionPhase::TerminalClosed => "terminal closed",
        SessionPhase::Disconnected => "no signal",
        SessionPhase::SessionClosed => "session closed",
    }
}

/// The card's first line when the session has no name to put there.
///
/// Claude's rule is Claude Code's own and moves when it does: a name is asked of a model only
/// after a prompt of at least ten characters (measured on Claude Code 2.1.284). Codex has no
/// rule anybody has found, so its line claims none.
pub fn no_name_text(snapshot: &SessionSnapshot) -> &'static str {
    if snapshot.discovered_process.is_some() {
        return "No name yet — found by its process; the name comes with the session's first event";
    }
    match snapshot.source() {
        AgentSource::Claude => {
            "No name yet — Claude Code names a session after a prompt of 10 or more characters; \
             /rename names it now"
        }
        AgentSource::Codex => "No name yet — Codex has not named this thread",
    }
}

/// What a monitoring fault means, in a sentence: what is not known, not which mechanism failed.
pub const fn monitoring_fault_text(fault: MonitoringFault) -> &'static str {
    match fault {
        MonitoringFault::TranscriptNotFound => {
            "No transcript found for this session — endings hooks miss will not show"
        }
        MonitoringFault::TranscriptUnreadable => "This session's transcript could not be read",
        MonitoringFault::TranscriptResynchronized => {
            "Skipped ahead in the transcript — some endings were missed"
        }
        MonitoringFault::UnexplainedSilence => {
            "Says it is working, nothing is running, and nothing has been heard"
        }
    }
}

/// The same fault in three words, for a log where one line is one event.
pub const fn monitoring_fault_summary(fault: MonitoringFault) -> &'static str {
    match fault {
        MonitoringFault::TranscriptNotFound => "transcript not found",
        MonitoringFault::TranscriptUnreadable => "transcript unreadable",
        MonitoringFault::TranscriptResynchronized => "transcript re-synced",
        MonitoringFault::UnexplainedSilence => "unexplained silence",
    }
}

/// Why the row's `×` is greyed, and when it stops being — said only in that one case. A button
/// that works needs no sentence, and a row that offers none is a session still at work.
pub fn dismiss_hint(dismissal: RowDismissal, now: Moment) -> Option<String> {
    let RowDismissal::NotYet { at } = dismissal else {
        return None;
    };
    Some(format!(
        "× in {} — the row is kept until then in case the session speaks again",
        compact_elapsed_between(at, now)
    ))
}

/// The transcript-reading interval a person picks, said the way it works: a ceiling on how
/// often reads happen, not a cadence. Whole seconds are cut, not rounded, as Swift's `Int(_:)`
/// cuts them.
pub fn transcript_interval_title(interval_seconds: Option<f64>) -> String {
    let Some(interval) = interval_seconds else {
        return "Off".to_owned();
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Swift's Int(_:) cuts the fraction too; past the range it stops at the end \
                  where Swift would stop the app"
    )]
    let seconds = interval as i64;
    format!("At most every {seconds} seconds")
}

/// Whether reading is happening at all, in one of four sentences: off, idle, reading, or reading
/// with something to report.
pub fn transcript_reading_summary(
    interval_seconds: Option<f64>,
    is_reading: bool,
    faulted_session_count: usize,
) -> String {
    if interval_seconds.is_none() {
        // What it costs, not just that it is off: no hook reports a call finishing, so with the
        // reading off the row keeps a finished call until the turn ends.
        return "Not reading — a finished call stays until the turn ends".to_owned();
    }
    if !is_reading {
        return "Nothing to read — no session is working".to_owned();
    }
    match faulted_session_count {
        0 => "Reading".to_owned(),
        1 => "Reading · 1 session with a problem".to_owned(),
        count => format!("Reading · {count} sessions with a problem"),
    }
}

/// Everything known about a session, as the lines of its hover card joined by line breaks. A
/// line the session cannot answer is left out rather than printed empty.
///
/// `layout` is the person's template, not the app's: a card built from the app's own would
/// name a session whose rows have stopped naming it. `focus` is the line about where a click
/// leads, or `None` when the click does the ordinary thing: that is asked of the system, so the
/// caller hands it in ready. `resources` is `None` when the card says nothing of memory and
/// processor (`WidgetResources::card`).
pub fn hover_card_text(
    snapshot: &SessionSnapshot,
    now: Moment,
    layout: &RowLayout,
    focus: Option<&str>,
    resources: Option<&CardResources>,
) -> String {
    hover_card_text_counting(
        snapshot,
        now,
        layout,
        focus,
        resources,
        CardMemory::FootprintInRam,
    )
}

/// `hover_card_text` on a system whose memory figure is counted as `memory` says.
pub fn hover_card_text_counting(
    snapshot: &SessionSnapshot,
    now: Moment,
    layout: &RowLayout,
    focus: Option<&str>,
    resources: Option<&CardResources>,
    memory: CardMemory,
) -> String {
    let identity = [
        Some(snapshot.source().shown_name().to_owned()),
        // Where the session is read rather than where it runs: a background session on screen
        // in a terminal says `CLI`, because that terminal is what a click reaches.
        snapshot
            .host_kind()
            .map(|kind| client_kind_name(kind).to_owned()),
        thread_text(snapshot),
        Some(lamp_word(snapshot).to_owned()),
    ];
    // Present parts are joined even when empty, as Swift's `compactMap` keeps an empty string:
    // only an absent model or place drops out.
    let model = joined_present(&[
        snapshot.model_name.as_deref(),
        snapshot.reasoning_effort.as_deref(),
    ]);
    let place = joined_present(&[
        snapshot.project_name.as_deref(),
        snapshot.git_branch.as_deref(),
    ]);
    let work = activities_text(snapshot);
    let left_running = background_work_text(snapshot);
    let context = snapshot.context_telemetry.map(|telemetry| {
        let tokens = format!(
            "{} tokens in context",
            compact_token_count(telemetry.total_input_tokens)
        );
        telemetry.used_percentage.map_or_else(
            || tokens.clone(),
            |percentage| format!("{}% of context · {tokens}", whole(percentage)),
        )
    });
    let name = layout.shows(RowPart::Name).then(|| {
        snapshot
            .title
            .as_deref()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| no_name_text(snapshot))
            .to_owned()
    });

    let mut lines: Vec<String> = Vec::new();
    lines.extend(name);
    lines.push(
        identity
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
    );
    lines.extend(non_empty_line(model));
    lines.extend(non_empty_line(place));
    lines.push(format!(
        "Last event {} ago",
        compact_elapsed_between(now, snapshot.last_observed_at)
    ));
    lines.extend(non_empty_line(work));
    lines.extend(non_empty_line(left_running));
    lines.extend(context);
    // Below the context, which is also about what the session holds, and above the fault,
    // which qualifies every line before it.
    lines.extend(
        resources
            .map(|resources| resource_card_lines_counting(resources, memory))
            .unwrap_or_default(),
    );
    lines.extend(
        snapshot
            .monitoring_fault
            .map(|fault| monitoring_fault_text(fault).to_owned()),
    );
    lines.extend(focus.map(str::to_owned));
    lines.extend(dismiss_hint(presence::dismissal(snapshot, now), now));
    lines.join("\n")
}

/// The card's line about a click, said only when the click will not do the ordinary thing:
/// there is nothing to raise, there is no window at all and the click opens a terminal tab, or
/// the click asks whether to end an agent. `None` for `reach` means nobody asked where the
/// session is, and says nothing, as an application that can be brought forward does.
///
/// `by_hand` spells the command that ends the agent the same way from a terminal: the card
/// cannot be selected, so the command has to be readable. It is the system's to spell.
pub fn focus_hint(
    reach: Option<&SessionReach>,
    runs_without_a_window: bool,
    by_hand: impl FnOnce(&AgentEnding) -> String,
) -> Option<String> {
    match reach? {
        SessionReach::ClosedTerminal(ending) => Some(closed_terminal_hint(ending.as_ref(), by_hand)),
        SessionReach::HeadlessRun(ending) => Some(headless_run_hint(ending.as_ref(), by_hand)),
        SessionReach::AnApplication => None,
        SessionReach::Nowhere => Some(
            if runs_without_a_window {
                "Click opens it in a new Ghostty tab with `claude attach` — a background session has no window of its own"
            } else {
                "No window to bring forward"
            }
            .to_owned(),
        ),
    }
}

/// What a click on a row whose terminal was closed offers, said before it is made.
fn closed_terminal_hint(
    ending: Option<&AgentEnding>,
    by_hand: impl FnOnce(&AgentEnding) -> String,
) -> String {
    match ending {
        None => {
            "Nothing here can end it: none of the agent's descriptors names its terminal".to_owned()
        }
        Some(ending @ AgentEnding::DiscardOutput { .. }) => format!(
            "A click asks to end it: the agent is waiting for its closed terminal to take its last output, and discarding that output lets it exit.\nBy hand:\n{}",
            by_hand(ending)
        ),
        Some(ending @ AgentEnding::HangUp { .. }) => format!(
            "A click asks to end it and its shell: Ghostty closed the tab but kept the terminal, and both run on there.\nBy hand:\n{}",
            by_hand(ending)
        ),
        Some(ending @ AgentEnding::Terminate { .. }) => headless_run_hint(Some(ending), by_hand),
    }
}

/// What a click on a headless run offers, said before it is made.
fn headless_run_hint(
    ending: Option<&AgentEnding>,
    by_hand: impl FnOnce(&AgentEnding) -> String,
) -> String {
    match ending {
        Some(ending @ AgentEnding::Terminate { .. }) => format!(
            "A click asks to end it: a headless run has no window to bring forward.\nBy hand:\n{}",
            by_hand(ending)
        ),
        _ => "Nothing here can end it: the run's process is not known, or has gone".to_owned(),
    }
}

/// What the card says about memory and processor: the session's total, then the parts that hold
/// the most of it — `plata-mcp 238 MB · agent 237 MB · commands 6 MB`. The memory in RAM is the
/// resident figure, beside the footprint the row shows (ADR-0024).
///
/// A Codex thread in `ChatGPT.app` owns only its commands — the agent is the app's shared
/// process — and its lines say so rather than read like a light session, with the whole app's
/// figure last. Each qualifier stands on a line of its own, so no line is wider than the card at
/// its widest figures.
pub fn resource_card_lines(resources: &CardResources) -> Vec<String> {
    resource_card_lines_counting(resources, CardMemory::FootprintInRam)
}

/// What a system's memory figure is, for the card's line of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMemory {
    /// macOS: the footprint, with the memory in RAM beside it — `Memory 238 MB (190 MB in RAM)`
    /// (ADR-0024).
    FootprintInRam,
    /// Windows: the private working set, which is itself memory in RAM and a part of the working
    /// set, so no figure in RAM stands beside it — `Memory 238 MB` (ADR-0054).
    PrivateWorkingSet,
}

/// `resource_card_lines` on a system whose memory figure is counted as `memory` says.
pub fn resource_card_lines_counting(resources: &CardResources, memory: CardMemory) -> Vec<String> {
    let (session, source, application) = match resources {
        CardResources::NotRead => return vec!["Memory and CPU: not read yet".to_owned()],
        CardResources::Application(figure) => return vec![application_line(*figure)],
        CardResources::Measured {
            session,
            source,
            application,
        } => (session, source, application),
    };
    if !session.has_agent_process() {
        return [
            format!("Commands only: {}", figures(session.figure())),
            "The agent itself runs inside the app".to_owned(),
        ]
        .into_iter()
        .chain(application.map(application_line))
        .collect();
    }
    let processor = session.cpu_load.map(processor_text);
    let memory = match memory {
        CardMemory::FootprintInRam => format!(
            "Memory {} ({} in RAM)",
            format::memory(session.total.footprint),
            format::memory(session.total.resident)
        ),
        CardMemory::PrivateWorkingSet => {
            format!("Memory {}", format::memory(session.total.footprint))
        }
    };
    let total = joined(std::iter::once(memory).chain(processor));
    let heaviest = session.heaviest_parts(3);
    // One part is the total again.
    let parts = (heaviest.len() > 1).then(|| {
        joined(heaviest.into_iter().map(|(part, usage)| {
            format!("{} {}", format::name(part), format::memory(usage.footprint))
        }))
    });
    // Claude's subagents run inside the agent's own process, so its figure holds theirs.
    let subagents = (*source == AgentSource::Claude)
        .then(|| "Subagents run inside the agent and count with it".to_owned());
    std::iter::once(total)
        .chain(parts)
        .chain(subagents)
        .collect()
}

/// The whole app a Codex thread runs in: every chat of it reads the same figure.
fn application_line(figure: ResourceFigure) -> String {
    format!("The app with all its chats: {}", figures(figure))
}

/// `memory 43 MB · CPU 3%`, the load left out until there is one.
fn figures(figure: ResourceFigure) -> String {
    let memory = format!("memory {}", format::memory(figure.footprint));
    joined(std::iter::once(memory).chain(figure.cpu_load.map(processor_text)))
}

fn processor_text(load: f64) -> String {
    format!("CPU {}", format::percent(load))
}

fn joined(parts: impl Iterator<Item = String>) -> String {
    parts.collect::<Vec<_>>().join(" · ")
}

fn joined_present(parts: &[Option<&str>]) -> String {
    parts
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn non_empty_line(line: String) -> Option<String> {
    (!line.is_empty()).then_some(line)
}
