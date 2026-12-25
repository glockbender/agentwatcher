//! The widget's row as a value: the template a row is drawn from, how the settings file keeps
//! it, and what has to happen to the list of rows when the models behind them change.
//!
//! Nothing here draws. Which parts a row holds, in what order, which one narrows and which
//! counters it shows is decided once, here, and read by whatever draws the row on each system.
//! The settings file itself — where it lies, reading it and writing it — is the caller's: this
//! module turns its flat map of values into a template and a template back into values
//! (ADR-0011, ADR-0030).

use std::collections::{BTreeMap, BTreeSet};

use crate::json::JsonValue;
use crate::presence::{self, RowDismissal};
use crate::resource_attribution::root_process_ids;
use crate::resource_figures::ResourceFigure;
use crate::resources::{ResourceReport, SessionResources};
use crate::session::{ActivityKind, SessionPhase, SessionSnapshot};
use crate::settings_file;
use crate::spelling::spelled;
use crate::time::Moment;
use crate::widget_text::row_part_text;
use crate::wire::{AgentSource, SessionClientKind};

spelled! {
    /// One thing a row can draw, spelled as the settings file names it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum RowPart {
        Timer = "timer",
        Lamp = "lamp",
        Agent = "agent",
        Fault = "fault",
        Name = "name",
        Project = "project",
        Branch = "branch",
        Model = "model",
        Host = "host",
        Thread = "thread",
        Counters = "counters",
        Context = "context",
        /// Memory and processor of the session with everything it runs. Not in the template a
        /// fresh install gets: room in a row is dear (ADR-0011).
        Resources = "resources",
        /// Where the row's slack collects: everything before it is packed to the left and
        /// everything after it sits at the right edge, so a number stands at the same place in
        /// every row however long the name before it is.
        Gap = "gap",
    }
}

impl RowPart {
    /// Whether this part has anything to give up when the widget is too narrow for the row:
    /// text the agent wrote, and only that. A lamp is a fixed dot, an icon a fixed box, the
    /// timer holds three characters so the columns line up, and `host` is never longer than
    /// `Background`.
    pub const fn can_give_way(self) -> bool {
        matches!(
            self,
            Self::Name | Self::Project | Self::Branch | Self::Model | Self::Thread
        )
    }
}

spelled! {
    /// What the name part puts in a row.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum NameStyle {
        /// The agent's own name for the session, and the project where it has not named it yet.
        Fallback = "fallback",
        /// The agent's name and nothing else; a session it has not named draws nothing here.
        Title = "title",
    }
}

spelled! {
    /// Whether the model part says how hard the model was asked to think. Only Codex writes
    /// that, so a Claude row draws the same either way.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum ModelStyle {
        Plain = "plain",
        Effort = "effort",
    }
}

spelled! {
    /// Which of the two context numbers the row carries.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum ContextStyle {
        Percent = "percent",
        Tokens = "tokens",
        Both = "both",
    }
}

spelled! {
    /// Which of the session's two figures the row carries.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum ResourceStyle {
        Memory = "memory",
        Processor = "processor",
        Both = "both",
    }
}

/// The template one row is drawn from.
///
/// Sound by construction: whatever it is built from is repaired rather than refused, so
/// nothing that draws a row has to ask whether the template makes sense. The inputs it repairs
/// are real — a settings file edited by hand, and one written by a version that knew parts
/// this one does not. The fields are private so that no template skips the repairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowLayout {
    parts: Vec<RowPart>,
    flexible: Option<RowPart>,
    counter_kinds: BTreeSet<ActivityKind>,
    name_style: NameStyle,
    model_style: ModelStyle,
    context_style: ContextStyle,
    resource_style: ResourceStyle,
    reserves_dismiss_column: bool,
}

/// What `RowLayout::changing` changes. A field left `None` keeps the template's value — for
/// `flexible` too: `None` is "keep the part that gives way", not "no part gives way".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowLayoutChange {
    pub parts: Option<Vec<RowPart>>,
    pub flexible: Option<RowPart>,
    pub counter_kinds: Option<BTreeSet<ActivityKind>>,
    pub name_style: Option<NameStyle>,
    pub model_style: Option<ModelStyle>,
    pub context_style: Option<ContextStyle>,
    pub resource_style: Option<ResourceStyle>,
    pub reserves_dismiss_column: Option<bool>,
}

impl RowLayout {
    /// A template of these parts, everything else at the value a fresh choice gets: the part
    /// that gives way is the first that can, every kind of work is counted, the styles are
    /// the first of each and the dismiss column is not held open.
    pub fn new(parts: &[RowPart]) -> Self {
        Self::repaired(
            parts,
            None,
            BTreeSet::new(),
            NameStyle::Fallback,
            ModelStyle::Plain,
            ContextStyle::Percent,
            ResourceStyle::Memory,
            false,
        )
    }

    /// The row as the app drew it before the row became configurable, and what a fresh install
    /// gets. Anyone updating finds their widget unchanged until they change it.
    pub fn standard() -> Self {
        Self::new(&[
            RowPart::Timer,
            RowPart::Lamp,
            RowPart::Agent,
            RowPart::Fault,
            RowPart::Name,
            RowPart::Gap,
            RowPart::Counters,
            RowPart::Context,
        ])
    }

    /// The same template with what `change` names changed and everything else carried over.
    /// The result is repaired like any other, so a change cannot skip the repairs.
    #[must_use]
    pub fn changing(&self, change: RowLayoutChange) -> Self {
        Self::repaired(
            change.parts.as_deref().unwrap_or(&self.parts),
            change.flexible.or(self.flexible),
            change
                .counter_kinds
                .unwrap_or_else(|| self.counter_kinds.clone()),
            change.name_style.unwrap_or(self.name_style),
            change.model_style.unwrap_or(self.model_style),
            change.context_style.unwrap_or(self.context_style),
            change.resource_style.unwrap_or(self.resource_style),
            change
                .reserves_dismiss_column
                .unwrap_or(self.reserves_dismiss_column),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per field, as the Swift initialiser takes them"
    )]
    fn repaired(
        parts: &[RowPart],
        flexible: Option<RowPart>,
        counter_kinds: BTreeSet<ActivityKind>,
        name_style: NameStyle,
        model_style: ModelStyle,
        context_style: ContextStyle,
        resource_style: ResourceStyle,
        reserves_dismiss_column: bool,
    ) -> Self {
        // First occurrence wins: it is where the person put the part, and a later copy only
        // pushes everything after it along. This is also what leaves one gap out of several.
        let mut drawn: Vec<RowPart> = Vec::new();
        for &part in parts {
            if !drawn.contains(&part) {
                drawn.push(part);
            }
        }
        if !drawn.contains(&RowPart::Gap) {
            drawn.push(RowPart::Gap);
        }
        // A choice that names no part of this template, or one with nothing to give up, is
        // answered rather than refused: the first part that can give way takes the job.
        let flexible = match flexible {
            Some(part) if drawn.contains(&part) && part.can_give_way() => Some(part),
            _ => drawn.iter().copied().find(|part| part.can_give_way()),
        };
        // Nothing chosen is not "count nothing": a block drawing nothing looks exactly like a
        // session with no work. Fail open — somebody who wants none takes the part out.
        let counter_kinds = if counter_kinds.is_empty() {
            ActivityKind::ALL.into_iter().collect()
        } else {
            counter_kinds
        };
        Self {
            parts: drawn,
            flexible,
            counter_kinds,
            name_style,
            model_style,
            context_style,
            resource_style,
            reserves_dismiss_column,
        }
    }

    /// The parts in the order they are drawn, each once, with exactly one gap.
    pub fn parts(&self) -> &[RowPart] {
        &self.parts
    }

    /// The one part that narrows when the widget does, or none when no part could.
    pub const fn flexible(&self) -> Option<RowPart> {
        self.flexible
    }

    /// Which kinds of work the counter block counts; never empty.
    pub const fn counter_kinds(&self) -> &BTreeSet<ActivityKind> {
        &self.counter_kinds
    }

    pub const fn name_style(&self) -> NameStyle {
        self.name_style
    }

    pub const fn model_style(&self) -> ModelStyle {
        self.model_style
    }

    pub const fn context_style(&self) -> ContextStyle {
        self.context_style
    }

    pub const fn resource_style(&self) -> ResourceStyle {
        self.resource_style
    }

    /// Whether a row whose session is still at work holds the dismiss button's column open, so
    /// that its counters line up with those of a finished row.
    pub const fn reserves_dismiss_column(&self) -> bool {
        self.reserves_dismiss_column
    }

    pub fn shows(&self, part: RowPart) -> bool {
        self.parts.contains(&part)
    }
}

// MARK: - The settings file

/// The keys of the settings file the template is kept under, one per field.
pub mod row_layout_key {
    pub const PARTS: &str = "rowLayout.parts";
    pub const FLEXIBLE: &str = "rowLayout.flexible";
    pub const NAME_STYLE: &str = "rowLayout.nameStyle";
    pub const MODEL_STYLE: &str = "rowLayout.modelStyle";
    pub const CONTEXT_STYLE: &str = "rowLayout.contextStyle";
    pub const RESOURCE_STYLE: &str = "rowLayout.resourceStyle";
    pub const COUNTER_KINDS: &str = "rowLayout.counterKinds";
    pub const RESERVES_DISMISS_COLUMN: &str = "rowLayout.reservesDismissColumn";

    /// Every key, the order of the template's fields.
    pub const ALL: [&str; 8] = [
        PARTS,
        FLEXIBLE,
        NAME_STYLE,
        MODEL_STYLE,
        CONTEXT_STYLE,
        RESOURCE_STYLE,
        COUNTER_KINDS,
        RESERVES_DISMISS_COLUMN,
    ];
}

/// The template the settings file holds, read as the Swift app's `RowLayoutStore` reads it.
///
/// Nothing refuses a file. Without a readable order — no key, not a string, or no part this
/// version knows — the template is the standard one whole, whatever the other keys say. A part
/// or a kind this version does not know is dropped, so that a file written by a later version
/// still gives a widget. Only the comma-separated pieces of the order and of the counter kinds
/// are trimmed; every other value is matched as written. A value of another type is no value.
pub fn row_layout_from_settings(settings: &BTreeMap<String, JsonValue>) -> RowLayout {
    let string = |key: &str| settings_file::string(settings, key);
    let Some(spelled) = string(row_layout_key::PARTS) else {
        return RowLayout::standard();
    };
    let parts: Vec<RowPart> = pieces(spelled).filter_map(RowPart::named).collect();
    if parts.is_empty() {
        return RowLayout::standard();
    }
    // A string with no kind this version knows is the empty set, which the template repairs to
    // all of them — as no string at all is.
    let counter_kinds = string(row_layout_key::COUNTER_KINDS)
        .map(|spelled| pieces(spelled).filter_map(ActivityKind::named).collect())
        .unwrap_or_default();
    RowLayout::repaired(
        &parts,
        string(row_layout_key::FLEXIBLE).and_then(RowPart::named),
        counter_kinds,
        string(row_layout_key::NAME_STYLE)
            .and_then(NameStyle::named)
            .unwrap_or(NameStyle::Fallback),
        string(row_layout_key::MODEL_STYLE)
            .and_then(ModelStyle::named)
            .unwrap_or(ModelStyle::Plain),
        string(row_layout_key::CONTEXT_STYLE)
            .and_then(ContextStyle::named)
            .unwrap_or(ContextStyle::Percent),
        string(row_layout_key::RESOURCE_STYLE)
            .and_then(ResourceStyle::named)
            .unwrap_or(ResourceStyle::Memory),
        settings_file::flag(settings, row_layout_key::RESERVES_DISMISS_COLUMN) == Some(true),
    )
}

/// The whole template as the settings file holds it: every key, written in one go. The
/// template of a fresh install is `row_layout_settings(&RowLayout::standard())`.
///
/// No part that gives way is written as an empty string rather than left out, because the
/// file holds the template whole; read back it means no choice, which is the same answer.
/// The counter kinds are written in the order the row draws them.
pub fn row_layout_settings(layout: &RowLayout) -> BTreeMap<String, JsonValue> {
    let joined = |names: Vec<&str>| JsonValue::String(names.join(","));
    BTreeMap::from([
        (
            row_layout_key::PARTS.to_owned(),
            joined(layout.parts.iter().map(|part| part.name()).collect()),
        ),
        (
            row_layout_key::FLEXIBLE.to_owned(),
            JsonValue::String(layout.flexible.map_or("", RowPart::name).to_owned()),
        ),
        (
            row_layout_key::NAME_STYLE.to_owned(),
            JsonValue::String(layout.name_style.name().to_owned()),
        ),
        (
            row_layout_key::MODEL_STYLE.to_owned(),
            JsonValue::String(layout.model_style.name().to_owned()),
        ),
        (
            row_layout_key::CONTEXT_STYLE.to_owned(),
            JsonValue::String(layout.context_style.name().to_owned()),
        ),
        (
            row_layout_key::RESOURCE_STYLE.to_owned(),
            JsonValue::String(layout.resource_style.name().to_owned()),
        ),
        (
            row_layout_key::COUNTER_KINDS.to_owned(),
            joined(
                layout
                    .counter_kinds
                    .iter()
                    .map(|kind| kind.name())
                    .collect(),
            ),
        ),
        (
            row_layout_key::RESERVES_DISMISS_COLUMN.to_owned(),
            JsonValue::Bool(layout.reserves_dismiss_column),
        ),
    ])
}

/// The pieces of a comma-separated line, each trimmed of the whitespace a hand puts after a
/// comma. Swift leaves the empty pieces out; here they stay, and name nothing.
///
/// Swift splits the line on the comma as a grapheme, so a comma followed by a combining mark
/// separates nothing there; here it does.
fn pieces(line: &str) -> impl Iterator<Item = &str> {
    line.split(',').map(|piece| piece.trim_matches(is_space))
}

/// Foundation's `CharacterSet.whitespaces`: the tab, the space separators (Unicode category
/// Zs) and the zero-width space, and no line break. Measured on macOS 27.2 over every Unicode
/// scalar (`Fixtures/RowLayout/whitespaces.json`); the zero-width space is not in Zs and the
/// documentation does not name it.
const fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200B}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

// MARK: - One row's model

/// What one row draws, decided before any view exists: the Swift app's `HUDRowModel`.
///
/// Two models that compare equal mean the row on screen is already right and must not be
/// touched. Everything that depends on the clock is reduced to the thresholds that are visible
/// — whether the row can be dismissed, and from when — and the elapsed time itself is absent:
/// a model carrying it would compare unequal every second. The fields are private, so that no
/// model holds a text or a dismissal worked out from another session or template.
#[derive(Debug, Clone, PartialEq)]
pub struct RowModel {
    snapshot: SessionSnapshot,
    layout: RowLayout,
    flexible_text: Option<String>,
    dismissal: RowDismissal,
    shows_resources: bool,
}

impl RowModel {
    pub fn new(
        snapshot: SessionSnapshot,
        now: Moment,
        layout: RowLayout,
        watches_resources: bool,
    ) -> Self {
        let flexible_text = layout
            .flexible()
            .and_then(|part| row_part_text(part, &snapshot, &layout));
        let dismissal = presence::dismissal(&snapshot, now);
        let shows_resources = watches_resources
            && layout.shows(RowPart::Resources)
            && can_measure_resources(&snapshot);
        Self {
            snapshot,
            layout,
            flexible_text,
            dismissal,
            shows_resources,
        }
    }

    /// The session the row shows.
    pub fn id(&self) -> &str {
        self.snapshot.id()
    }

    pub const fn snapshot(&self) -> &SessionSnapshot {
        &self.snapshot
    }

    /// The template the row is drawn from. Carried so that changing the template is a change
    /// to every row, even where two templates draw the same name.
    pub const fn layout(&self) -> &RowLayout {
        &self.layout
    }

    /// What the part that gives way says, measured and inserted after the rest of the row.
    pub fn flexible_text(&self) -> Option<&str> {
        self.flexible_text.as_deref()
    }

    /// Whether the row offers a `×`, and if it does but cannot work yet, from when it will.
    pub const fn dismissal(&self) -> RowDismissal {
        self.dismissal
    }

    /// Whether the row draws its memory and processor part. Only whether, never the figures:
    /// those change every few seconds and are restated in place.
    pub const fn shows_resources(&self) -> bool {
        self.shows_resources
    }
}

/// Whether a reading of memory and processor can hold this session at all: it is open, and
/// either a process of its own is known or it is a thread whose commands a reading finds under
/// a shared host.
pub fn can_measure_resources(snapshot: &SessionSnapshot) -> bool {
    snapshot.phase != SessionPhase::SessionClosed
        && (!root_process_ids(snapshot).is_empty() || owns_only_commands(snapshot))
}

/// A Codex thread in `ChatGPT.app`: no process of its own — the agent is the app's shared
/// server — so a reading holds only the commands the thread started.
pub fn is_app_thread(snapshot: &SessionSnapshot) -> bool {
    snapshot.source() == AgentSource::Codex
        && snapshot.client_kind == Some(SessionClientKind::Desktop)
        && root_process_ids(snapshot).is_empty()
}

/// A thread whose agent is a shared host: an app's, or the server terminals share. A reading
/// holds only the commands the thread started.
pub fn owns_only_commands(snapshot: &SessionSnapshot) -> bool {
    is_app_thread(snapshot) || snapshot.runs_in_a_shared_server()
}

/// What the widget has to say about memory and processor: nothing while watching is off, and no
/// figures until a reading names the session.
///
/// Read at every rebuild and never kept in a row's model: a figure changes every few seconds,
/// and a model that changed with it would rebuild every row that often.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WidgetResources {
    pub is_watching: bool,
    /// Whether the hover card speaks of memory and processor at all.
    pub shows_in_card: bool,
    /// The latest reading, if one has been taken since watching began.
    pub report: Option<ResourceReport>,
    /// Whether the system names no session for a command, as Windows does not (ADR-0040): the
    /// commands of a thread in a shared host then go to nobody, and its figure would be a false
    /// zero.
    pub leaves_app_threads_out: bool,
}

impl WidgetResources {
    /// Whether a reading can hold this session: `can_measure_resources`, and not a thread in a
    /// shared host where the system leaves those out.
    pub fn can_measure(&self, snapshot: &SessionSnapshot) -> bool {
        can_measure_resources(snapshot) && !self.leaves_out(snapshot)
    }

    fn leaves_out(&self, snapshot: &SessionSnapshot) -> bool {
        self.leaves_app_threads_out && owns_only_commands(snapshot)
    }

    /// The session's total, while watching is on and a reading has it. A thread in a shared host
    /// that a reading does not hold has no command running, which is nothing rather than
    /// unknown.
    pub fn figure(&self, snapshot: &SessionSnapshot) -> Option<ResourceFigure> {
        if !self.is_watching || self.leaves_out(snapshot) {
            return None;
        }
        let report = self.report.as_ref()?;
        let held = report.sessions.get(snapshot.id());
        row_figure(snapshot, held.map(SessionResources::figure))
    }

    /// What the session's hover card says, or `None` for nothing: watching or the card's switch
    /// is off, or the session has no process to measure.
    ///
    /// A thread in an app whose commands the system ties to nobody gets the whole app's figure
    /// alone, and one in the server terminals share gets nothing.
    pub fn card(&self, snapshot: &SessionSnapshot) -> Option<CardResources> {
        let application = self
            .report
            .as_ref()
            .and_then(ResourceReport::codex_application);
        let card = card_resources(
            snapshot,
            self.is_watching,
            self.shows_in_card,
            self.report
                .as_ref()
                .map(|report| report.sessions.get(snapshot.id())),
            application,
        )?;
        if self.leaves_out(snapshot) && card != CardResources::NotRead {
            return application
                .filter(|_| is_app_thread(snapshot))
                .map(CardResources::Application);
        }
        Some(card)
    }
}

/// `WidgetResources::figure` for a shell that holds the reading itself: `held` is what the
/// latest one has of the session.
pub fn row_figure(
    snapshot: &SessionSnapshot,
    held: Option<ResourceFigure>,
) -> Option<ResourceFigure> {
    held.or_else(|| {
        owns_only_commands(snapshot).then_some(ResourceFigure {
            footprint: 0,
            cpu_load: None,
        })
    })
}

/// `WidgetResources::card` for a shell that holds the reading itself: `reading` is `None` when
/// no reading has been taken since watching began, and `Some(None)` when the latest one does not
/// hold the session. `application` is `ResourceReport::codex_application`: only the card of a
/// thread in that app speaks of it.
pub fn card_resources(
    snapshot: &SessionSnapshot,
    is_watching: bool,
    shows_in_card: bool,
    reading: Option<Option<&SessionResources>>,
    application: Option<ResourceFigure>,
) -> Option<CardResources> {
    if !(is_watching && shows_in_card && can_measure_resources(snapshot)) {
        return None;
    }
    let Some(held) = reading else {
        return Some(CardResources::NotRead);
    };
    let session = match held {
        Some(session) => session.clone(),
        None if owns_only_commands(snapshot) => SessionResources {
            in_shared_server: snapshot.runs_in_a_shared_server(),
            ..SessionResources::new(snapshot.id())
        },
        None => return Some(CardResources::NotRead),
    };
    Some(CardResources::Measured {
        session,
        source: snapshot.source(),
        application: application.filter(|_| is_app_thread(snapshot)),
    })
}

/// What the hover card says about memory and processor, decided before the text is written.
#[derive(Debug, Clone, PartialEq)]
pub enum CardResources {
    /// Watching is on and the session can be measured, but no reading has named it yet.
    NotRead,
    Measured {
        session: SessionResources,
        source: AgentSource,
        /// The whole app a thread runs in, with all its chats; `None` for any other session.
        application: Option<ResourceFigure>,
    },
    /// A thread in an app, on a system that ties no command to it: only the whole app is known.
    Application(ResourceFigure),
}

// MARK: - The list of rows

/// What has to happen to the list of rows so that it shows a new set of models.
///
/// For an ordinary event — one session said something — the answer is one name in `rebuilt`
/// and nothing else: every other row, the one under the pointer included, stays as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowListUpdate {
    /// Sessions that left the list. Their rows go.
    pub removed: Vec<String>,
    /// Sessions still here whose row now draws something different.
    pub rebuilt: Vec<String>,
    /// Sessions that were not here before.
    pub inserted: Vec<String>,
    /// Every session, in the order the rows must end up in.
    pub order: Vec<String>,
    /// Whether the list on screen is already right.
    pub changes_nothing: bool,
}

/// Compares two sets of row models by session, `id` naming each model's session.
///
/// By session and not by position: a closed session sinks below the live ones, and a
/// comparison by position would call that a change to every row it moved past. Where the old
/// set names a session twice, the first model is the one compared.
pub fn row_list_update<M: PartialEq>(
    old: &[M],
    new: &[M],
    id: impl Fn(&M) -> &str,
) -> RowListUpdate {
    let mut old_by_id: BTreeMap<&str, &M> = BTreeMap::new();
    for model in old {
        old_by_id.entry(id(model)).or_insert(model);
    }
    let new_ids: BTreeSet<&str> = new.iter().map(&id).collect();
    let old_order: Vec<String> = old.iter().map(|model| id(model).to_owned()).collect();

    let removed: Vec<String> = old_order
        .iter()
        .filter(|name| !new_ids.contains(name.as_str()))
        .cloned()
        .collect();
    let order: Vec<String> = new.iter().map(|model| id(model).to_owned()).collect();
    let mut rebuilt = Vec::new();
    let mut inserted = Vec::new();
    for model in new {
        match old_by_id.get(id(model)) {
            None => inserted.push(id(model).to_owned()),
            Some(previous) if *previous != model => rebuilt.push(id(model).to_owned()),
            Some(_) => {}
        }
    }
    let changes_nothing =
        removed.is_empty() && rebuilt.is_empty() && inserted.is_empty() && order == old_order;
    RowListUpdate {
        removed,
        rebuilt,
        inserted,
        order,
        changes_nothing,
    }
}
