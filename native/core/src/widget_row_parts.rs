//! What a row of the widget puts on screen, decided before any view is made: which parts of the
//! template it draws, where the part that gives way goes back, which counters stand in the
//! counter block, what the dismiss button's column holds, what the memory and processor figures
//! read, the tone of the timer and the name the row is read aloud by.
//!
//! These are the decisions the Swift app's `HUDSessionRowView` takes while it builds its views.
//! Here they are answers, so a shell on any system draws the same row. What is measured in
//! points — how much of the name fits, where the hover area ends — stays with the shell that
//! measures it.

use crate::freshness::{self, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER, SessionFreshness};
use crate::presence::RowDismissal;
use crate::resource_figures::{ResourceFigure, format};
use crate::session::{ActivityKind, SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::widget_row::{ResourceStyle, RowLayout, RowPart};
use crate::widget_text::{activity_counts, row_name, row_part_text, widget_context_text};

/// The template's parts that the row draws, in the template's order, the part that gives way
/// included.
///
/// A part the session has nothing to put in draws nothing rather than an empty box: most rows
/// have no fault to show, and a reserved gap for one would spend width on the absence of news.
/// The part that gives way is listed whatever it holds, because its place is kept while the
/// row is measured without it; whether it has text to draw is `flexible_text` of the row's
/// model. `shows_resources` is `RowModel::shows_resources`.
pub fn drawn_parts(
    snapshot: &SessionSnapshot,
    layout: &RowLayout,
    shows_resources: bool,
) -> Vec<RowPart> {
    layout
        .parts()
        .iter()
        .copied()
        .filter(|part| {
            Some(*part) == layout.flexible()
                || has_content(*part, snapshot, layout, shows_resources)
        })
        .collect()
}

fn has_content(
    part: RowPart,
    snapshot: &SessionSnapshot,
    layout: &RowLayout,
    shows_resources: bool,
) -> bool {
    match part {
        RowPart::Timer | RowPart::Lamp | RowPart::Agent | RowPart::Gap => true,
        RowPart::Fault => snapshot.monitoring_fault.is_some(),
        RowPart::Name
        | RowPart::Project
        | RowPart::Branch
        | RowPart::Model
        | RowPart::Host
        | RowPart::Thread => row_part_text(part, snapshot, layout).is_some(),
        RowPart::Counters => !row_counters(snapshot, layout).is_empty(),
        RowPart::Context => widget_context_text(snapshot, layout.context_style()).is_some(),
        RowPart::Resources => shows_resources,
    }
}

/// Where the part that gives way goes among the parts drawn: the number of drawn parts before
/// it. Counted in parts, so the counter block, one part of several symbols, counts once.
pub fn flexible_index(drawn: &[RowPart], flexible: Option<RowPart>) -> Option<usize> {
    let flexible = flexible?;
    drawn.iter().position(|part| *part == flexible)
}

/// The counters a row's counter block draws: the session's counts, in their own order, of the
/// kinds the template asks for.
pub fn row_counters(snapshot: &SessionSnapshot, layout: &RowLayout) -> Vec<(ActivityKind, usize)> {
    activity_counts(snapshot)
        .into_iter()
        .filter(|(kind, _)| layout.counter_kinds().contains(kind))
        .collect()
}

/// What assistive technology hears the row called: the session's name, whatever width the row
/// could draw of it and whichever part gives way, with no mark after a stand-in — read aloud it
/// would be spelled out. A template without the name leaves the bare fact of a session.
pub fn accessible_row_name(snapshot: &SessionSnapshot, layout: &RowLayout) -> String {
    row_name(snapshot, layout, false).unwrap_or_else(|| "Session".to_owned())
}

/// What stands at the row's end, where the dismiss button goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismissColumn {
    /// Nothing: the session is at work or waiting for a person, and the template gives the
    /// column up.
    None,
    /// An empty box the button's size, so that what a row ends with stands in the same place
    /// down the list whether or not the session has stopped.
    HeldOpen,
    /// The button, greyed until the row may go. A stopped row keeps its button either way,
    /// because "why can I not close this?" is asked exactly there, and the card answers it.
    Button { enabled: bool },
}

/// What the dismiss column holds for a row offered `dismissal` under `layout`.
pub fn dismiss_column(dismissal: RowDismissal, layout: &RowLayout) -> DismissColumn {
    dismiss_column_kept(dismissal, layout.reserves_dismiss_column())
}

/// `dismiss_column` under a template that does or does not keep the column's place.
pub(crate) fn dismiss_column_kept(dismissal: RowDismissal, reserves_column: bool) -> DismissColumn {
    match dismissal {
        RowDismissal::NotOffered { .. } if reserves_column => DismissColumn::HeldOpen,
        RowDismissal::NotOffered { .. } => DismissColumn::None,
        RowDismissal::Now => DismissColumn::Button { enabled: true },
        RowDismissal::NotYet { .. } => DismissColumn::Button { enabled: false },
    }
}

/// Stands for a figure no reading has given yet.
pub const NO_FIGURE: &str = "–";

/// The widest memory a row writes: below 1024 MB it counts megabytes, above it gigabytes. The
/// label keeps room for the wider of the two, so a figure that grows does not move the row.
pub const WIDEST_MEMORY: [&str; 2] = ["1023 MB", "99.9 GB"];

/// The widest load a row keeps room for: every core busy, but no more than `999%`. Room for
/// every core of a large machine took a digit more in every row; a load past it widens its
/// label into the gap rather than being cut.
pub fn widest_load(cores: u32) -> String {
    format::percent(f64::from(cores).min(9.99))
}

/// What the resources part reads, memory before processor, each as `style` asks for it: the
/// figure where a reading gave one, `NO_FIGURE` where none has.
pub fn resource_texts(style: ResourceStyle, figure: Option<ResourceFigure>) -> Vec<String> {
    let memory = (style != ResourceStyle::Processor).then(|| {
        figure.map_or_else(
            || NO_FIGURE.to_owned(),
            |figure| format::memory(figure.footprint),
        )
    });
    let processor = (style != ResourceStyle::Memory).then(|| {
        figure
            .and_then(|figure| figure.cpu_load)
            .map_or_else(|| NO_FIGURE.to_owned(), format::percent)
    });
    memory.into_iter().chain(processor).collect()
}

/// What the timer's colour says. The colours themselves are the theme's and the lamp scheme's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerTone {
    /// Heard from recently enough, or silent for a reason the lamp already gives.
    Current,
    Quiet,
    Stale,
    /// `no signal`: drawn in the lamp's own colour for that phase. Freshness stops tracking the
    /// phase the moment it is reached, and a timer that took its colour from freshness alone
    /// printed the age of a session nobody can vouch for in the grey of one that just answered.
    NoSignal,
}

/// The timer's tone for a session at `now`.
pub fn timer_tone(snapshot: &SessionSnapshot, now: Moment) -> TimerTone {
    if snapshot.phase == SessionPhase::Disconnected {
        return TimerTone::NoSignal;
    }
    match freshness::evaluate(snapshot, now, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER) {
        SessionFreshness::Current => TimerTone::Current,
        SessionFreshness::Quiet => TimerTone::Quiet,
        SessionFreshness::NoRecentActivity => TimerTone::Stale,
    }
}
