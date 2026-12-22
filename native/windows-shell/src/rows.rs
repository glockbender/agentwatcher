//! What the widget's rows and the icon's summary say, from the engine's sessions. Every rule is
//! the core's: the order, which parts of the template a row draws and what each says, the time
//! since the last event, the timer's tone and the lamp's colour; this only puts them together
//! for the window, so it can be checked without one.

use agent_watch_core::menu::{MenuSessionLine, menu_session_lines, summary_line};
use agent_watch_core::presence::{self, RowDismissal};
use agent_watch_core::session::{
    ActivityKind, SessionAttention, SessionAttentionCounts, SessionPhase,
};
use agent_watch_core::settings_window::{
    SAMPLE_HEARD_AT, SAMPLE_SHOWN_AFTER, sample_pair, sample_phases,
};
use agent_watch_core::theme::{LampMotion, Look, ThemeRole, WidgetTiming, srgb_bytes};
use agent_watch_core::theme_look::{self, IconCell, TextColours, phase_counts};
use agent_watch_core::widget_card::{LampShape, lamp_shape};
use agent_watch_core::widget_row::{
    ResourceStyle, RowPart, WidgetResources, can_measure_resources,
};
use agent_watch_core::widget_row_parts::{
    TimerTone, WIDEST_MEMORY, accessible_row_name, drawn_parts, resource_texts, row_counters,
    timer_tone, widest_load,
};
use agent_watch_core::widget_text::{
    compact_elapsed_between, counter_text, row_part_text, widget_context_text,
};
use agent_watch_core::wire::AgentSource;
use agent_watch_core::{Moment, ResourceFigure, SessionOrdering, SessionSnapshot};

use crate::settings::Settings;

/// One row as the window draws it: its parts in the template's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    pub id: String,
    pub cells: Vec<Cell>,
    pub spoken: String,
    /// What stands at the row's far end.
    pub dismiss: Dismiss,
    /// The session waits for a person, as Swift's counters of hidden rows ask (`needsPerson`).
    pub urgent: bool,
}

/// The row's far end, as the core's `presence::dismissal` and the template say: Swift's
/// `RowDismissButton`, or the column held open for it, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dismiss {
    /// The session is at work or waiting for a person, and the template does not hold the column.
    Nothing,
    /// The same, with the column held open, so what the row ends with stands in one place.
    HeldOpen,
    /// A `×` greyed until it works: the session has stopped and is kept in case it speaks again.
    NotYet,
    /// A `×` that works.
    Now,
}

impl Dismiss {
    /// What the row's far end is at `now`. No timer waits for the moment a greyed `×` starts
    /// working: the clock rebuilds every row each second while any row shows.
    pub fn of(snapshot: &SessionSnapshot, settings: &Settings, now: Moment) -> Self {
        match presence::dismissal(snapshot, now) {
            RowDismissal::Now => Self::Now,
            RowDismissal::NotYet { .. } => Self::NotYet,
            RowDismissal::NotOffered { .. } if settings.layout.reserves_dismiss_column() => {
                Self::HeldOpen
            }
            RowDismissal::NotOffered { .. } => Self::Nothing,
        }
    }
}

/// What one part of a row is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    /// Words: the name in the text colour, the other text parts in the secondary one.
    Text,
    /// The time since the session was last heard from, three characters wide so columns line up.
    Timer,
    Lamp,
    /// Which agent: a mark in its brand colour, as Swift draws one when the agent's own
    /// application is not installed to borrow an icon from.
    Agent,
    /// A symbol of the icon font, with a number beside it or none: a counter, the context and
    /// the fault.
    Symbol,
    /// Where the row's slack collects.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub kind: CellKind,
    pub text: String,
    /// The symbol's character in the icon font, for `Symbol`.
    pub glyph: String,
    /// `0xRRGGBB`.
    pub colour: u32,
    /// The part that gives way when the row is too narrow: its text is cut, never the others'.
    pub flexible: bool,
    /// The name, drawn larger and heavier than the other words.
    pub strong: bool,
    /// How the lamp moves and what outline it has, for `Lamp`.
    pub lamp: Option<Lamp>,
    /// Whose logo it is, for `Agent`.
    pub agent: Option<AgentSource>,
    /// The widest texts this part may come to say, a line each, or nothing: it keeps their room,
    /// so a figure that grows does not move what stands beside it.
    pub widest: String,
}

/// A lamp as Swift's `SessionLampView` draws it: the theme's motion and cycle, the phase's
/// outline, and how far a dimming lamp fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lamp {
    pub motion: LampMotion,
    /// The colour a gradient goes to and back from, `0xRRGGBB`.
    pub fade_to: u32,
    /// One full trip, in seconds.
    pub cycle: f64,
    pub shape: LampShape,
    /// The opacity a dimming lamp fades down to: deeper for a ring, which has less to fade.
    pub dimmest: f64,
}

impl Eq for Lamp {}

impl Cell {
    fn new(kind: CellKind, text: impl Into<String>, colour: u32) -> Self {
        Self {
            kind,
            text: text.into(),
            glyph: String::new(),
            colour,
            flexible: false,
            strong: false,
            lamp: None,
            agent: None,
            widest: String::new(),
        }
    }
    /// Where the words are cut when they do not fit: before their last few characters, so that
    /// both ends stay, as on macOS; at the start of a word where one is near, since the cut
    /// leaves a gap. `None` where a cut is not worth it or not safe: short words, a script whose
    /// letters join or stand in for one another, or no plain letter to start at.
    fn cut(&self) -> Option<usize> {
        const SHORTEST_CUT: usize = 16;
        /// How many characters may stay after the cut: from a word's start, and else.
        const WORDS: std::ops::RangeInclusive<usize> = 4..=14;
        const ENDING: usize = 8;
        let text = &self.text;
        let joins = |character: char| matches!(character, '\u{590}'..='\u{1FFF}' | '\u{200D}' | '\u{A800}'..='\u{ABFF}' | '\u{FB1D}'..='\u{FEFC}');
        let count = text.chars().count();
        if !self.flexible || count < SHORTEST_CUT || text.chars().any(joins) {
            return None;
        }
        // Each letter or digit, which starts a character of its own: where it is, how many
        // characters stay from it on, and whether it starts a word.
        let mut previous = ' ';
        let mut starts = Vec::new();
        for (index, (at, character)) in text.char_indices().enumerate() {
            if character.is_alphanumeric() {
                starts.push((at, count - index, previous.is_whitespace()));
            }
            previous = character;
        }
        starts
            .iter()
            .find(|(_, stay, is_word)| *is_word && WORDS.contains(stay))
            .or_else(|| starts.iter().find(|(_, stay, _)| *stay <= ENDING))
            .map(|(at, _, _)| *at)
    }

    /// The words before the cut, and those after it; both empty where there is none.
    pub fn head(&self) -> &str {
        self.cut().map_or("", |at| &self.text[..at])
    }

    pub fn ending(&self) -> &str {
        self.cut().map_or("", |at| &self.text[at..])
    }

    fn symbol(glyph: char, text: Option<String>, colour: u32) -> Self {
        Self {
            glyph: glyph.to_string(),
            ..Self::new(CellKind::Symbol, text.unwrap_or_default(), colour)
        }
    }
}

/// The symbols of Segoe Fluent Icons, which keeps the code points of Segoe MDL2 Assets: the
/// nearest to the SF Symbols Swift draws (`ActivityIcon`). The font has no brain for the context
/// window, so a gauge stands for how full it is.
pub mod glyph {
    use agent_watch_core::session::ActivityKind;

    /// `exclamationmark.triangle.fill`.
    pub const FAULT: char = '\u{E814}';
    /// `brain`, whose place a gauge takes.
    pub const CONTEXT: char = '\u{EC4A}';
    /// `memorychip`: a memory module.
    pub const MEMORY: char = '\u{E964}';
    /// `cpu`: a chip with its pins.
    pub const PROCESSOR: char = '\u{E950}';

    pub const fn activity(kind: ActivityKind) -> char {
        match kind {
            // `person.2.fill`
            ActivityKind::Subagent => '\u{E716}',
            // `chevron.right.square`
            ActivityKind::Shell => '\u{E756}',
            // `clock.arrow.circlepath`
            ActivityKind::BackgroundTask => '\u{E81C}',
            // `arrow.down.right.and.arrow.up.left`
            ActivityKind::Compaction => '\u{E73F}',
            // `lightbulb`
            ActivityKind::Advisor => '\u{EA80}',
            // `questionmark.bubble`
            ActivityKind::Elicitation => '\u{E9CE}',
            // `wrench.and.screwdriver.fill`
            ActivityKind::Tool => '\u{E90F}',
        }
    }
}

/// The brand colours Swift's `AgentIcon` falls back on.
const fn agent_colour(source: AgentSource) -> u32 {
    match source {
        AgentSource::Claude => 0x00D9_7047,
        AgentSource::Codex => 0x0033_3333,
    }
}

/// What the widget's list stands on besides the sessions: the rows on screen while the pointer
/// is over them, and what is known of memory and CPU.
#[derive(Clone, Copy)]
pub struct Listing<'a> {
    /// The list on screen while the pointer is over it: its rows keep their places, as Swift's
    /// widget keeps them, and a new one goes last.
    pub held: Option<&'a [String]>,
    pub resources: &'a WidgetResources,
}

/// The rows of `sessions`, in the order the settings name. The order is remembered across calls
/// by `ordering`, as the core asks; the colours are `look`'s, the text's those the core picks
/// for the widget's background (`colours`).
pub fn rows<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    ordering: &mut SessionOrdering,
    listing: Listing<'_>,
    settings: &Settings,
    look: &Look,
    colours: &TextColours,
    now: Moment,
) -> Vec<RowView> {
    let Listing { held, resources } = listing;
    let ordered = ordering.order(sessions, settings.order, &settings.blocks, now);
    let ordered = match held {
        Some(shown) => SessionOrdering::holding_places(shown, &ordered),
        None => ordered,
    };
    ordered
        .into_iter()
        .map(|snapshot| RowView {
            id: snapshot.id().to_owned(),
            cells: cells(
                snapshot,
                figure_of(resources, snapshot),
                settings,
                look,
                colours,
                now,
            ),
            spoken: accessible_row_name(snapshot, &settings.layout),
            dismiss: Dismiss::of(snapshot, settings, now),
            urgent: snapshot.attention() == SessionAttention::NeedsPerson,
        })
        .collect()
}

/// The settings window's two sample rows: the core's sample session at work and finished, drawn
/// as the widget draws a row, at the moment Swift draws them. Only the finished one has a `×`;
/// the one at work holds its column when the template keeps it.
pub fn sample_rows(settings: &Settings, look: &Look, colours: &TextColours) -> Vec<RowView> {
    samples(sample_pair(), settings, look, colours)
}

/// The Appearance page's three sample rows: a lamp of each kind a person meets most — waiting,
/// working, done — in the theme on screen (`sample_phases`).
pub fn phase_rows(settings: &Settings, look: &Look, colours: &TextColours) -> Vec<RowView> {
    samples(sample_phases(), settings, look, colours)
}

fn samples(
    sessions: impl IntoIterator<Item = (SessionSnapshot, bool)>,
    settings: &Settings,
    look: &Look,
    colours: &TextColours,
) -> Vec<RowView> {
    let now = SAMPLE_HEARD_AT.after(SAMPLE_SHOWN_AFTER);
    // While watching is on, a sample shows Swift's made-up figure (`SampleRowsPreview`).
    let figure = settings.watches_resources().then_some(Some(SAMPLE_FIGURE));
    sessions
        .into_iter()
        .map(|(sample, offers_dismiss)| RowView {
            id: sample.id().to_owned(),
            cells: cells(&sample, figure, settings, look, colours, now),
            spoken: accessible_row_name(&sample, &settings.layout),
            dismiss: if offers_dismiss {
                Dismiss::Now
            } else if settings.layout.reserves_dismiss_column() {
                Dismiss::HeldOpen
            } else {
                Dismiss::Nothing
            },
            urgent: false,
        })
        .collect()
}

/// The figure a sample row shows: Swift's `SampleRowsPreview.sampleFigure`.
const SAMPLE_FIGURE: ResourceFigure = ResourceFigure {
    footprint: 612 << 20,
    cpu_load: Some(0.4),
};

/// What a row's resources part shows: `None` draws no part — watching is off, or the session
/// has no process to measure — and `Some(None)` draws the part with no figure yet.
pub type RowFigure = Option<Option<ResourceFigure>>;

/// The session's figure, as the core's `WidgetResources` answers it.
pub fn figure_of(resources: &WidgetResources, snapshot: &SessionSnapshot) -> RowFigure {
    (resources.is_watching && can_measure_resources(snapshot)).then(|| resources.figure(snapshot))
}

/// The parts the core says the row draws, each with what it says. `figure` is what its memory
/// and processor part reads (`figure_of`).
pub fn cells(
    snapshot: &SessionSnapshot,
    figure: RowFigure,
    settings: &Settings,
    look: &Look,
    colours: &TextColours,
    now: Moment,
) -> Vec<Cell> {
    let layout = &settings.layout;
    let text = rgb(&colours.text);
    let secondary = rgb(&colours.secondary);
    let mut cells = Vec::new();
    for part in drawn_parts(snapshot, layout, figure.is_some()) {
        match part {
            RowPart::Timer => {
                let tone = match timer_tone(snapshot, now) {
                    TimerTone::Current => secondary,
                    TimerTone::Quiet => rgb(&look.color(ThemeRole::TimerQuiet)),
                    TimerTone::Stale => rgb(&look.color(ThemeRole::TimerStale)),
                    TimerTone::NoSignal => rgb(&look.lamp_style(SessionPhase::Disconnected).color),
                };
                let elapsed = compact_elapsed_between(now, snapshot.last_observed_at);
                cells.push(Cell::new(CellKind::Timer, elapsed, tone));
            }
            RowPart::Lamp => cells.push(lamp(snapshot.phase, settings, look)),
            RowPart::Agent => cells.push(Cell {
                agent: Some(snapshot.source()),
                ..Cell::new(CellKind::Agent, "", agent_colour(snapshot.source()))
            }),
            RowPart::Fault => {
                cells.push(Cell::symbol(glyph::FAULT, None, rgb(&colours.warning)));
            }
            RowPart::Gap => cells.push(Cell::new(CellKind::Gap, "", text)),
            RowPart::Counters => {
                for (kind, count) in row_counters(snapshot, layout) {
                    cells.push(counter(kind, count, text));
                }
            }
            RowPart::Context => {
                if let Some(context) = widget_context_text(snapshot, layout.context_style()) {
                    cells.push(Cell::symbol(glyph::CONTEXT, Some(context), text));
                }
            }
            RowPart::Resources => {
                // Memory before processor, each beside its symbol, as Swift's `makeResources`.
                let style = layout.resource_style();
                let texts = resource_texts(style, figure.flatten());
                let glyphs = [
                    (style != ResourceStyle::Processor)
                        .then(|| (glyph::MEMORY, WIDEST_MEMORY.join("\n"))),
                    (style != ResourceStyle::Memory)
                        .then(|| (glyph::PROCESSOR, widest_load(processor_count()))),
                ];
                for ((glyph, widest), figure) in glyphs.into_iter().flatten().zip(texts) {
                    cells.push(Cell {
                        widest,
                        ..Cell::symbol(glyph, Some(figure), text)
                    });
                }
            }
            RowPart::Name
            | RowPart::Project
            | RowPart::Branch
            | RowPart::Model
            | RowPart::Host
            | RowPart::Thread => {
                let flexible = layout.flexible() == Some(part);
                // The part that gives way is listed with nothing to say too; it draws nothing.
                let Some(words) = row_part_text(part, snapshot, layout) else {
                    continue;
                };
                let strong = part == RowPart::Name;
                cells.push(Cell {
                    flexible,
                    strong,
                    ..Cell::new(CellKind::Text, words, if strong { text } else { secondary })
                });
            }
        }
    }
    cells
}

/// How many processors the PC has, which a load is counted in.
fn processor_count() -> u32 {
    static COUNT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *COUNT.get_or_init(|| {
        std::thread::available_parallelism()
            .ok()
            .and_then(|count| u32::try_from(count.get()).ok())
            .unwrap_or(1)
    })
}

/// The lamp of `phase`. A gradient between a colour and itself is no motion: it would only ask
/// for frames that change nothing.
fn lamp(phase: SessionPhase, settings: &Settings, look: &Look) -> Cell {
    lamp_swatch(phase, &settings.theme.timing.widget, look)
}

/// The lamp of `phase` in `look`, as a row draws it: also the Edit Theme page's lamp beside each
/// phase's settings.
pub fn lamp_swatch(phase: SessionPhase, timing: &WidgetTiming, look: &Look) -> Cell {
    let style = look.lamp_style(phase);
    let colour = rgb(&style.color);
    let fade_to = rgb(&style.fade_to);
    let motion = match style.motion {
        LampMotion::Gradient if fade_to == colour => LampMotion::Steady,
        motion => motion,
    };
    let shape = lamp_shape(phase);
    Cell {
        lamp: Some(Lamp {
            motion,
            fade_to,
            cycle: style.cycle,
            shape,
            dimmest: if shape == LampShape::Ring {
                timing.lamp_dim_ring
            } else {
                timing.lamp_dim_disc
            },
        }),
        ..Cell::new(CellKind::Lamp, "", colour)
    }
}

/// Where a lamp with a trip of `cycle` seconds is at `tick` milliseconds of the shared clock: 0 at
/// its own colour, 1 at the far end, eased in and out as Core Animation eases Swift's lamp.
///
/// Worked out from the whole milliseconds, not in Slint's `f32`: the clock runs for as long as
/// the app does, and an `f32` loses whole milliseconds after four and a half hours — after a week
/// a half-second trip would move in steps of 64.
pub fn lamp_trip(tick: i64, cycle: f32) -> f32 {
    let period = (f64::from(cycle) * 1000.0).round();
    if period < 1.0 {
        return 0.0;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a remainder below ten seconds in milliseconds, exact in an f64"
    )]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a period the theme holds to between half a second and ten"
    )]
    let at = tick.rem_euclid(period as i64) as f64 / period;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an opacity's or a mix's share, between zero and one"
    )]
    let trip = ((1.0 - (std::f64::consts::TAU * at).cos()) / 2.0) as f32;
    trip
}

fn counter(kind: ActivityKind, count: usize, colour: u32) -> Cell {
    Cell::symbol(glyph::activity(kind), counter_text(kind, count), colour)
}

/// The icon's summary: the same sentence as the menu's first line on macOS.
pub fn summary<'a>(sessions: impl IntoIterator<Item = &'a SessionSnapshot>) -> String {
    let sessions: Vec<SessionSnapshot> = sessions.into_iter().cloned().collect();
    summary_line(SessionAttentionCounts::of(&sessions))
}

/// The icon's cells: the states the settings show, in the colours of `look`.
pub fn icon_cells(sessions: &[SessionSnapshot], settings: &Settings, look: &Look) -> Vec<IconCell> {
    theme_look::icon_cells(
        SessionAttentionCounts::of(sessions),
        &settings.icon_attentions,
        look,
        &phase_counts(sessions),
        &settings.theme.timing.menu_bar,
    )
}

/// The menu's lines for `sessions`, handed in the widget's order so a line sits where its row
/// does, for the states the settings list; none while the menu lists no sessions, as Swift's
/// `StatusMenu` stops. `can_end` says whether something here can end a session's agent: a
/// headless run's line leads to the question, or says nothing can end it.
pub fn menu_lines(
    sessions: &[SessionSnapshot],
    settings: &Settings,
    can_end: impl FnMut(&SessionSnapshot) -> bool,
) -> Vec<MenuSessionLine> {
    if !settings.lists_sessions() {
        return Vec::new();
    }
    menu_session_lines(sessions, &settings.menu_attentions, can_end)
}

/// A colour as `0xRRGGBB`; what is not one is the grey of a lamp with nothing to say.
pub fn rgb(colour: &str) -> u32 {
    srgb_bytes(colour).map_or(0x0098_989D, |[red, green, blue, _]| {
        u32::from_be_bytes([0, red, green, blue])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::session::{MonitoringFault, SessionActivity, SessionContextTelemetry};
    use agent_watch_core::widget_row::{ContextStyle, RowLayout};
    use agent_watch_core::widget_text::row_name;

    fn session(
        id: &str,
        arrival: i64,
        phase: SessionPhase,
        title: Option<&str>,
    ) -> SessionSnapshot {
        let mut snapshot = SessionSnapshot::new(
            id,
            AgentSource::Claude,
            arrival,
            Moment::from_unix_seconds(1_700_000_000),
        );
        snapshot.phase = phase;
        snapshot.title = title.map(str::to_owned);
        snapshot.project_name = Some("agentwatcher".to_owned());
        snapshot
    }

    fn standard() -> (Settings, Look, TextColours) {
        let settings = Settings::standard();
        let look = settings.look(true).clone();
        let colours = look.text_colours(
            &look.text_background(true, false),
            &settings.theme.timing.widget,
        );
        (settings, look, colours)
    }

    #[test]
    fn long_words_are_cut_before_their_last_characters() {
        let words = |text: &str| Cell {
            flexible: true,
            ..Cell::new(CellKind::Text, text, 0)
        };
        let cut = |text: &str| {
            let cell = words(text);
            (cell.head().to_owned(), cell.ending().to_owned())
        };
        let parts = |head: &str, ending: &str| (head.to_owned(), ending.to_owned());
        assert_eq!(
            cut("Fix the flaky login test in staging"),
            parts("Fix the flaky login test ", "in staging")
        );
        assert_eq!(
            cut("Починить вход и выход из почты"),
            parts("Починить вход и ", "выход из почты")
        );
        assert_eq!(
            cut("feature/reconcile-invoices"),
            parts("feature/reconcile-", "invoices"),
            "no word starts near"
        );
        assert_eq!(cut("Short name"), parts("", ""), "no worth in cutting it");
        assert_eq!(
            cut("إصلاح اختبار تسجيل الدخول غير المستقر"),
            parts("", ""),
            "its letters join"
        );
        assert_eq!(cut("Rockets 🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀"), parts("", ""));
        let mut held = words("Fix the flaky login test in staging");
        held.flexible = false;
        assert_eq!(held.ending(), "", "only the part that gives way");
    }

    /// While the pointer is over the list, the rows on screen keep their places whatever the
    /// order says, and a session that arrives meanwhile goes last.
    #[test]
    fn a_list_under_the_pointer_holds_its_places() {
        let mut settings = standard().0;
        settings.order = agent_watch_core::SessionOrder::RecentActivity;
        let (_, look, colours) = standard();
        let now = Moment::from_unix_seconds(1_700_000_000 + 90);
        let sessions = [
            session("a", 1, SessionPhase::Executing, None),
            session("b", 2, SessionPhase::Executing, None),
            session("c", 3, SessionPhase::Executing, None),
        ];
        let ids = |held: Option<&[String]>| -> Vec<String> {
            rows(
                &sessions,
                &mut SessionOrdering::new(),
                Listing {
                    held,
                    resources: &WidgetResources::default(),
                },
                &settings,
                &look,
                &colours,
                now,
            )
            .into_iter()
            .map(|row| row.id)
            .collect()
        };
        let free = ids(None);
        let shown: Vec<String> = free.iter().rev().filter(|id| *id != "c").cloned().collect();
        let held = ids(Some(&shown));
        assert_eq!(held[..2], shown[..], "the rows on screen keep their places");
        assert_eq!(
            held.last().map(String::as_str),
            Some("c"),
            "a new one goes last"
        );
    }

    #[test]
    fn rows_come_in_arrival_order_with_the_cores_words() {
        let sessions = [
            session(
                "b",
                2,
                SessionPhase::WaitingForUser,
                Some("Fix the login test"),
            ),
            session("a", 1, SessionPhase::Executing, None),
        ];
        let now = Moment::from_unix_seconds(1_700_000_000 + 90);
        let (settings, look, colours) = standard();
        let rows = rows(
            &sessions,
            &mut SessionOrdering::new(),
            Listing {
                held: None,
                resources: &WidgetResources::default(),
            },
            &settings,
            &look,
            &colours,
            now,
        );
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        let kinds: Vec<CellKind> = rows[1].cells.iter().map(|cell| cell.kind).collect();
        // The standard template: timer, lamp, agent, the name, then the gap; no fault, no
        // counters and no context to show.
        assert_eq!(
            kinds,
            [
                CellKind::Timer,
                CellKind::Lamp,
                CellKind::Agent,
                CellKind::Text,
                CellKind::Gap
            ]
        );
        assert_eq!(rows[1].cells[3].text, "Fix the login test");
        assert!(rows[1].cells[3].strong && rows[1].cells[3].flexible);
        assert_eq!(
            rows[0].cells[3].text,
            row_name(&sessions[1], &RowLayout::standard(), true).unwrap_or_default()
        );
        assert_eq!(
            rows[0].cells[0].text,
            compact_elapsed_between(now, sessions[1].last_observed_at)
        );
        assert_eq!(rows[0].cells[1].colour, 0x0000_FF5C);
        assert_eq!(rows[1].cells[1].colour, 0x00FF_9F0A);
        assert_eq!(rows[1].cells[2].colour, 0x00D9_7047);
        assert_eq!(
            rows[1].spoken,
            accessible_row_name(&sessions[0], &RowLayout::standard())
        );
    }

    #[test]
    fn a_rows_far_end_is_the_cores_dismissal() {
        let (standard, _, _) = standard();
        // The flag is read with a template, never alone: the standard one whole, with the column.
        let mut values = agent_watch_core::widget_row::row_layout_settings(&RowLayout::standard());
        values.insert(
            "rowLayout.reservesDismissColumn".to_owned(),
            agent_watch_core::JsonValue::Bool(true),
        );
        let holding = Settings::from_values_for_test(values);
        let heard = Moment::from_unix_seconds(1_700_000_000);
        let soon = Moment::from_unix_seconds(1_700_000_000 + 60);
        let later = Moment::from_unix_seconds(1_700_000_000 + 31 * 60);
        let closed = session("a", 1, SessionPhase::SessionClosed, None);
        let done = session("b", 2, SessionPhase::Completed, None);
        let working = session("c", 3, SessionPhase::Executing, None);
        assert_eq!(heard, done.last_observed_at);
        assert_eq!(Dismiss::of(&closed, &standard, soon), Dismiss::Now);
        assert_eq!(Dismiss::of(&done, &standard, soon), Dismiss::NotYet);
        assert_eq!(Dismiss::of(&done, &standard, later), Dismiss::Now);
        assert_eq!(Dismiss::of(&working, &standard, soon), Dismiss::Nothing);
        assert_eq!(Dismiss::of(&working, &holding, soon), Dismiss::HeldOpen);
        // Silence long enough says nobody is coming, whatever the session was doing.
        assert_eq!(Dismiss::of(&working, &standard, later), Dismiss::Now);
    }

    #[test]
    fn a_lamp_moves_as_the_theme_says_in_the_phases_outline() {
        let (settings, look, _) = standard();
        let lamp_of = |phase| lamp(phase, &settings, &look).lamp.expect("a lamp");
        let working = lamp_of(SessionPhase::Executing);
        assert_eq!(
            (working.motion, working.shape, working.cycle),
            (LampMotion::Dim, LampShape::Disc, 2.5)
        );
        assert!((working.dimmest - settings.theme.timing.widget.lamp_dim_disc).abs() < 1e-9);
        let waiting = lamp_of(SessionPhase::WaitingForUser);
        assert_eq!(
            (waiting.motion, waiting.fade_to),
            (LampMotion::Gradient, 0x00FF_FB00)
        );
        let no_signal = lamp_of(SessionPhase::Disconnected);
        assert_eq!(no_signal.shape, LampShape::Ring);
        assert!((no_signal.dimmest - settings.theme.timing.widget.lamp_dim_ring).abs() < 1e-9);
        assert_eq!(lamp_of(SessionPhase::RateLimited).shape, LampShape::Pause);
        assert_eq!(lamp_of(SessionPhase::Idle).motion, LampMotion::Steady);
    }

    #[test]
    fn a_lamps_trip_keeps_whole_milliseconds_after_weeks() {
        assert!(lamp_trip(0, 0.5).abs() < 1e-6);
        assert!((lamp_trip(250, 0.5) - 1.0).abs() < 1e-6);
        // Thirty days in, one frame still moves the lamp, and by the same amount as at the start.
        let month = 30 * 24 * 3600 * 1000;
        let start = lamp_trip(16, 0.5) - lamp_trip(0, 0.5);
        let later = lamp_trip(month + 16, 0.5) - lamp_trip(month, 0.5);
        assert!(start > 0.0);
        assert!((later - start).abs() < 1e-6);
        assert!((lamp_trip(month + 125, 0.5) - 0.5).abs() < 1e-6);
        assert!(lamp_trip(month, 0.0).abs() < 1e-6);
    }

    #[test]
    fn a_fault_counters_and_the_context_take_their_symbols() {
        let mut snapshot = session("a", 1, SessionPhase::Executing, Some("Build"));
        snapshot.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);
        for (id, kind) in [
            ("s1", ActivityKind::Shell),
            ("s2", ActivityKind::Shell),
            ("c", ActivityKind::Compaction),
        ] {
            snapshot.activities.push(SessionActivity::new(
                id,
                kind,
                Moment::from_unix_seconds(1_700_000_000),
            ));
        }
        snapshot.context_telemetry = Some(SessionContextTelemetry {
            total_input_tokens: 50_000,
            used_percentage: Some(25.0),
        });
        let (settings, look, colours) = standard();
        let now = Moment::from_unix_seconds(1_700_000_001);
        let cells = cells(&snapshot, None, &settings, &look, &colours, now);
        let symbols: Vec<(String, String)> = cells
            .iter()
            .filter(|cell| cell.kind == CellKind::Symbol)
            .map(|cell| (cell.glyph.clone(), cell.text.clone()))
            .collect();
        let expected = |glyph: char, text: &str| (glyph.to_string(), text.to_owned());
        assert_eq!(
            symbols,
            [
                expected(glyph::FAULT, ""),
                // In the core's order (`COUNTER_ORDER`), and one context is compacted at a
                // time: no number.
                expected(glyph::activity(ActivityKind::Compaction), ""),
                expected(glyph::activity(ActivityKind::Shell), "2"),
                expected(
                    glyph::CONTEXT,
                    &widget_context_text(&snapshot, ContextStyle::Percent).unwrap_or_default()
                ),
            ]
        );
        assert_eq!(cells[3].colour, rgb(&colours.warning));
    }

    #[test]
    fn the_resources_part_draws_memory_then_cpu_beside_their_symbols() {
        let mut values = std::collections::BTreeMap::new();
        values.insert(
            "rowLayout.parts".to_owned(),
            agent_watch_core::JsonValue::String("name, resources".to_owned()),
        );
        // Both figures: a row's default is memory alone, as on macOS.
        values.insert(
            "rowLayout.resourceStyle".to_owned(),
            agent_watch_core::JsonValue::String("both".to_owned()),
        );
        let settings = Settings::from_values_for_test(values);
        let look = settings.look(true).clone();
        let colours = look.text_colours(
            &look.text_background(true, false),
            &settings.theme.timing.widget,
        );
        let snapshot = session("a", 1, SessionPhase::Executing, Some("Tidy"));
        let now = Moment::from_unix_seconds(1_700_000_001);
        let symbols = |figure: RowFigure| -> Vec<(String, String)> {
            cells(&snapshot, figure, &settings, &look, &colours, now)
                .into_iter()
                .filter(|cell| cell.kind == CellKind::Symbol)
                .map(|cell| (cell.glyph, cell.text))
                .collect()
        };
        let pair = |glyph: char, text: &str| (glyph.to_string(), text.to_owned());
        assert_eq!(
            symbols(Some(Some(SAMPLE_FIGURE))),
            [pair(glyph::MEMORY, "612 MB"), pair(glyph::PROCESSOR, "40%")]
        );
        assert_eq!(
            symbols(Some(None)),
            [pair(glyph::MEMORY, "–"), pair(glyph::PROCESSOR, "–")],
            "no reading has named the session yet"
        );
        assert!(symbols(None).is_empty(), "watching is off");
    }

    #[test]
    fn the_template_from_the_settings_orders_the_parts() {
        let mut values = std::collections::BTreeMap::new();
        values.insert(
            "rowLayout.parts".to_owned(),
            agent_watch_core::JsonValue::String("name, gap, project, lamp".to_owned()),
        );
        let settings = Settings::from_values_for_test(values);
        let look = settings.look(true).clone();
        let colours = look.text_colours(
            &look.text_background(true, false),
            &settings.theme.timing.widget,
        );
        let snapshot = session("a", 1, SessionPhase::Idle, Some("Tidy"));
        let now = Moment::from_unix_seconds(1_700_000_001);
        let cells = cells(&snapshot, None, &settings, &look, &colours, now);
        let kinds: Vec<CellKind> = cells.iter().map(|cell| cell.kind).collect();
        assert_eq!(
            kinds,
            [
                CellKind::Text,
                CellKind::Gap,
                CellKind::Text,
                CellKind::Lamp
            ]
        );
        assert_eq!(cells[2].text, "agentwatcher");
        assert_eq!(cells[2].colour, rgb(&colours.secondary));
        assert!(!cells[2].strong);
    }

    /// The Menu Bar page's switches reach the icon and its menu: the list switch empties the menu,
    /// a state left out of it drops its lines, and the icon draws only the states it shows.
    #[test]
    fn the_menu_and_the_icon_follow_their_switches() {
        use agent_watch_core::session::SessionAttention;
        use agent_watch_core::widget_settings::{
            key, set_flag, set_menu_bar_icon_shows, set_menu_lists,
        };
        let sessions = [
            session("a", 1, SessionPhase::WaitingForUser, Some("Ask")),
            session("b", 2, SessionPhase::Executing, Some("Build")),
        ];
        let with = |writes: Vec<agent_watch_core::widget_settings::SettingWrite>| {
            let mut values = std::collections::BTreeMap::new();
            for write in writes {
                values.insert(write.key.to_owned(), write.value);
            }
            Settings::from_values_for_test(values)
        };
        let lines = |settings: &Settings| menu_lines(&sessions, settings, |_| true).len();
        let fresh = Settings::standard();
        let listed = with(vec![set_menu_lists(
            fresh.values(),
            SessionAttention::Working,
            true,
        )]);
        assert_eq!(lines(&listed), 2);
        assert_eq!(
            lines(&fresh),
            1,
            "a working session is not listed by default"
        );
        let off = with(vec![
            set_menu_lists(fresh.values(), SessionAttention::Working, true),
            set_flag(key::LISTS_SESSIONS_IN_MENU, false),
        ]);
        assert!(!off.lists_sessions());
        assert_eq!(lines(&off), 0);

        let look = fresh.look(true).clone();
        let drawn = |settings: &Settings| -> Vec<SessionAttention> {
            icon_cells(&sessions, settings, &look)
                .iter()
                .map(|cell| cell.attention)
                .collect()
        };
        assert_eq!(drawn(&fresh), SessionAttention::COUNTED.to_vec());
        let without_working = with(vec![
            set_menu_bar_icon_shows(fresh.values(), SessionAttention::Working, false)
                .expect("three states stay"),
        ]);
        assert!(!drawn(&without_working).contains(&SessionAttention::Working));
        assert_eq!(drawn(&without_working).len(), 3);
    }

    #[test]
    fn the_summary_is_the_menus_first_line() {
        let sessions = [session("a", 1, SessionPhase::Executing, None)];
        assert_eq!(
            summary(&sessions),
            summary_line(SessionAttentionCounts::of(&sessions))
        );
        assert_eq!(summary([]), summary_line(SessionAttentionCounts::EMPTY));
    }
}
