//! The row's template (`widget_row`), its words (`widget_text`) and what it decides
//! (`presence`, `widget_row`, `widget_row_parts`) for the Swift app, over JSON (ADR-0032).
//!
//! A template crosses as its spelling, the words the settings file uses, so the app keeps its
//! own typed value and the core keeps the rules: how a template is repaired, how it is read
//! from the settings file and written back, and which parts give way when the widget narrows.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::freshness::{DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER, tracks_freshness};
use crate::json::JsonValue;
use crate::memory_files::{SessionRecord, file_seconds};
use crate::presence::{RowDismissal, dismissal};
use crate::resource_figures::ResourceFigure;
use crate::session::{ActivityKind, SessionPhase, SessionSnapshot};
use crate::time::Moment;
use crate::widget_card::no_name_text;
use crate::widget_fit::{PieceFit, RowPiece, RowRoom, fit_row};
use crate::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    can_measure_resources, row_layout_from_settings, row_layout_settings, row_list_update,
};
use crate::widget_row_parts::{
    DismissColumn, WIDEST_MEMORY, accessible_row_name, dismiss_column, dismiss_column_kept,
    drawn_parts, flexible_index, widest_load,
};
use crate::widget_text::{
    activities_text, activity_counts, background_work_text, compact_elapsed, counter_text,
    row_name, row_part_text, thread_text, widget_context_text,
};

/// A template spelled field by field, its kinds of work in the order the row counts them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Template {
    parts: Vec<String>,
    flexible: Option<String>,
    counter_kinds: Vec<String>,
    name_style: String,
    model_style: String,
    context_style: String,
    resource_style: String,
    reserves_dismiss_column: bool,
}

impl Template {
    pub(crate) fn of(layout: &RowLayout) -> Self {
        Self {
            parts: layout
                .parts()
                .iter()
                .map(|part| part.name().to_owned())
                .collect(),
            flexible: layout.flexible().map(|part| part.name().to_owned()),
            counter_kinds: layout
                .counter_kinds()
                .iter()
                .map(|kind| kind.name().to_owned())
                .collect(),
            name_style: layout.name_style().name().to_owned(),
            model_style: layout.model_style().name().to_owned(),
            context_style: layout.context_style().name().to_owned(),
            resource_style: layout.resource_style().name().to_owned(),
            reserves_dismiss_column: layout.reserves_dismiss_column(),
        }
    }

    /// The template these fields make, repaired as any template is. `None` when a field names
    /// something this core does not know: the app spells only what it has, so that is a
    /// mismatch between the two, not a file to forgive.
    pub(crate) fn layout(&self) -> Option<RowLayout> {
        let parts = self
            .parts
            .iter()
            .map(|name| RowPart::named(name))
            .collect::<Option<Vec<_>>>()?;
        let counter_kinds = self
            .counter_kinds
            .iter()
            .map(|name| ActivityKind::named(name))
            .collect::<Option<BTreeSet<_>>>()?;
        let flexible = match &self.flexible {
            Some(name) => Some(RowPart::named(name)?),
            None => None,
        };
        Some(RowLayout::new(&parts).changing(RowLayoutChange {
            flexible,
            counter_kinds: Some(counter_kinds),
            name_style: Some(NameStyle::named(&self.name_style)?),
            model_style: Some(ModelStyle::named(&self.model_style)?),
            context_style: Some(ContextStyle::named(&self.context_style)?),
            resource_style: Some(ResourceStyle::named(&self.resource_style)?),
            reserves_dismiss_column: Some(self.reserves_dismiss_column),
            ..RowLayoutChange::default()
        }))
    }
}

/// `rowLayout`: the template as the repairs leave it.
pub(crate) fn repaired(template: &Template) -> Option<Value> {
    serde_json::to_value(Template::of(&template.layout()?)).ok()
}

/// `rowLayoutRead`: the template the settings file's values hold. Never refused: what cannot be
/// read is the standard template, or the part of it the file does not spell.
pub(crate) fn read(settings: &BTreeMap<String, JsonValue>) -> Option<Value> {
    serde_json::to_value(Template::of(&row_layout_from_settings(settings))).ok()
}

/// `rowLayoutValues`: every key of the template as the settings file keeps it.
pub(crate) fn values(template: &Template) -> Option<Value> {
    let values = row_layout_settings(&template.layout()?);
    let fields = values
        .into_iter()
        .map(|(key, value)| Some((key, json_of(&value)?)))
        .collect::<Option<serde_json::Map<_, _>>>()?;
    Some(Value::Object(fields))
}

/// `rowPartsGivingWay`: the parts that narrow when the widget does, in the order they are
/// spelled.
pub(crate) fn giving_way() -> Value {
    json!(
        RowPart::ALL
            .into_iter()
            .filter(|part| part.can_give_way())
            .map(RowPart::name)
            .collect::<Vec<_>>()
    )
}

/// The template's values are strings and flags only.
fn json_of(value: &JsonValue) -> Option<Value> {
    match value {
        JsonValue::String(text) => Some(json!(text)),
        JsonValue::Bool(flag) => Some(json!(flag)),
        _ => None,
    }
}

// MARK: - The row's words

/// What one session's row says in words under one template: the text of each part that is a
/// word, the name a screen reader says, the counters the template asks for and the context.
///
/// Every word part but the name is answered whether or not the template draws it. The name is
/// `row_name`'s answer, which is none where the template has no name part.
fn row_texts(snapshot: &SessionSnapshot, layout: &RowLayout) -> serde_json::Map<String, Value> {
    let parts: serde_json::Map<String, Value> = RowPart::ALL
        .into_iter()
        .filter_map(|part| {
            row_part_text(part, snapshot, layout).map(|text| (part.name().to_owned(), json!(text)))
        })
        .collect();
    let counters: Vec<Value> = activity_counts(snapshot)
        .into_iter()
        .filter(|(kind, _)| layout.counter_kinds().contains(kind))
        .map(|(kind, count)| counted(kind, count))
        .collect();
    serde_json::Map::from_iter([
        ("parts".to_owned(), Value::Object(parts)),
        (
            "unmarkedName".to_owned(),
            json!(row_name(snapshot, layout, false)),
        ),
        ("counters".to_owned(), json!(counters)),
        (
            "context".to_owned(),
            json!(widget_context_text(snapshot, layout.context_style())),
        ),
    ])
}

fn counted(kind: ActivityKind, count: usize) -> Value {
    json!({ "kind": kind.name(), "count": count, "text": counter_text(kind, count) })
}

/// `rows`: what each session's row says and decides at `now`, in the order given. One question
/// for a whole list: the widget asks it once a render, not once a row. Beside the words, the
/// row's `×` (`dismissal`), whether it draws its memory and processor part (`showsResources`,
/// `RowModel`'s rule) and its `fingerprint`.
///
/// The fingerprint stands for everything the row is drawn from: the session as the app sent
/// it, the template, the `×` and the memory column. Two rows with the same fingerprint draw the
/// same, so `rowListUpdate` leaves the row on screen. It is taken over the session as sent,
/// every field of it, rather than over what this core reads of it: a field the app draws and
/// this core does not know must still rebuild the row when it changes.
///
/// A session this core cannot read — a moment outside the span it holds, a field it does not
/// know — answers in its own place with `unread` and its fingerprint alone, and the other rows
/// keep their answers. A template it cannot read refuses the whole question: no row could be
/// answered.
pub(crate) fn rows(
    sessions: Vec<Value>,
    template: &Template,
    now: Moment,
    watches_resources: bool,
) -> Option<Value> {
    let layout = template.layout()?;
    let draws_resources = watches_resources && layout.shows(RowPart::Resources);
    Some(Value::Array(
        sessions
            .into_iter()
            .map(|session| {
                let answered = SessionRecord::deserialize(&session)
                    .ok()
                    .and_then(SessionRecord::snapshot)
                    .and_then(|snapshot| {
                        let mut row = row_texts(&snapshot, &layout);
                        let offered = dismissal(&snapshot, now);
                        let dismissal = dismissal_json(offered)?;
                        let shows = draws_resources && can_measure_resources(&snapshot);
                        row.extend(row_decisions(&snapshot, &layout, offered, shows));
                        row.insert(
                            "fingerprint".to_owned(),
                            json!(fingerprint(&json!([session, template, dismissal, shows]))),
                        );
                        row.insert("dismissal".to_owned(), dismissal);
                        row.insert("showsResources".to_owned(), json!(shows));
                        Some(Value::Object(row))
                    });
                answered.unwrap_or_else(|| {
                    json!({ "unread": true, "fingerprint": fingerprint(&json!([session, template])) })
                })
            })
            .collect(),
    ))
}

fn column_json(column: DismissColumn) -> Value {
    match column {
        DismissColumn::None => json!({ "kind": "none" }),
        DismissColumn::HeldOpen => json!({ "kind": "heldOpen" }),
        DismissColumn::Button { enabled } => json!({ "kind": "button", "enabled": enabled }),
    }
}

/// How a row's `×` is offered, without the moment: the column does not say it.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum DismissOffer {
    Now,
    NotYet,
    NotOffered,
}

/// `dismissColumn`: the column of a row whose `×` the shell offers by itself — a preview's.
pub(crate) fn dismiss_column_of(offered: DismissOffer, reserves_column: bool) -> Value {
    let no_moment = Moment::from_unix_seconds(0);
    column_json(dismiss_column_kept(
        match offered {
            DismissOffer::Now => RowDismissal::Now,
            DismissOffer::NotYet => RowDismissal::NotYet { at: no_moment },
            DismissOffer::NotOffered => RowDismissal::NotOffered { until: no_moment },
        },
        reserves_column,
    ))
}

/// What the row puts on screen before any view is made (`widget_row_parts`): the parts it draws
/// and where the part that gives way goes among them, what the dismiss column holds, the name it
/// is read aloud by, and when its timer changes tone. All of it follows from what the row's
/// fingerprint names, so a row rebuilt only when that changes never holds a stale one.
fn row_decisions(
    snapshot: &SessionSnapshot,
    layout: &RowLayout,
    offered: RowDismissal,
    shows_resources: bool,
) -> serde_json::Map<String, Value> {
    let drawn = drawn_parts(snapshot, layout, shows_resources);
    let column = column_json(dismiss_column(offered, layout));
    // A moment the app's count cannot hold leaves the timer to the app, not the row unread.
    let timer = match timer_moments(snapshot) {
        TimerMoments::NoSignal => Some(json!({ "noSignal": true })),
        TimerMoments::Never => Some(json!({})),
        TimerMoments::At { quiet, stale } => file_seconds(quiet)
            .zip(file_seconds(stale))
            .map(|(quiet, stale)| json!({ "quietAt": quiet, "staleAt": stale })),
    };
    let mut decisions = serde_json::Map::from_iter([
        (
            "drawn".to_owned(),
            json!(drawn.iter().map(|part| part.name()).collect::<Vec<_>>()),
        ),
        (
            "flexibleIndex".to_owned(),
            json!(flexible_index(&drawn, layout.flexible())),
        ),
        ("dismissColumn".to_owned(), column),
        (
            "accessibleName".to_owned(),
            json!(accessible_row_name(snapshot, layout)),
        ),
    ]);
    if let Some(timer) = timer {
        decisions.insert("timer".to_owned(), timer);
    }
    decisions
}

/// A session's latest figure as the app holds it.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Figure {
    footprint: u64,
    cpu_load: Option<f64>,
}

impl Figure {
    pub(crate) const fn of(figure: ResourceFigure) -> Self {
        Self {
            footprint: figure.footprint,
            cpu_load: figure.cpu_load,
        }
    }

    pub(crate) const fn figure(self) -> ResourceFigure {
        ResourceFigure {
            footprint: self.footprint,
            cpu_load: self.cpu_load,
        }
    }
}

/// `rowResourceTexts`: what each row's resources part reads under the template's resource
/// style (`widget_row_parts::resource_texts`), memory before processor; `None` for a style the
/// core does not know.
pub(crate) fn resource_texts(style: &str, figures: &[Option<Figure>]) -> Option<Value> {
    let style = ResourceStyle::named(style)?;
    Some(json!(
        figures
            .iter()
            .map(|figure| crate::widget_row_parts::resource_texts(
                style,
                figure.map(Figure::figure),
            ))
            .collect::<Vec<_>>()
    ))
}

/// `rowWidestFigures`: the widest memory and load a row keeps room for.
pub(crate) fn widest_figures(cores: u32) -> Value {
    json!({ "memory": WIDEST_MEMORY, "load": widest_load(cores) })
}

/// When a row's timer changes tone, so that the shell can colour it every second without asking:
/// the tone `widget_row_parts::timer_tone` gives at any moment follows from these alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimerMoments {
    /// `no signal`, in the lamp's colour, whatever the moment.
    NoSignal,
    /// Current whatever the moment: the phase explains its own quiet.
    Never,
    /// Current before `quiet`, quiet from it, stale from `stale`.
    At { quiet: Moment, stale: Moment },
}

fn timer_moments(snapshot: &SessionSnapshot) -> TimerMoments {
    if snapshot.phase == SessionPhase::Disconnected {
        TimerMoments::NoSignal
    } else if !tracks_freshness(snapshot.phase) {
        TimerMoments::Never
    } else {
        TimerMoments::At {
            quiet: snapshot.last_observed_at.after(DEFAULT_QUIET_AFTER),
            stale: snapshot.last_observed_at.after(DEFAULT_STALE_AFTER),
        }
    }
}

/// A short name for a value: the same value, the same name. The value's text is canonical —
/// the keys of every object in order — so the order the app wrote them in does not count.
fn fingerprint(value: &Value) -> String {
    let mut name = String::with_capacity(64);
    for byte in Sha256::digest(value.to_string().as_bytes()) {
        // Writing to a `String` cannot fail.
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// One row as `rowListUpdate` compares it: its session and its fingerprint. A row without a
/// fingerprint — one the app drew without an answer from this core — differs from every row,
/// itself included, so it is rebuilt until the core answers for it.
#[derive(Debug, Deserialize)]
pub(crate) struct ListedRow {
    id: String,
    fingerprint: Option<String>,
}

impl PartialEq for ListedRow {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.fingerprint.is_some() && self.fingerprint == other.fingerprint
    }
}

/// `rowListUpdate`: what has to happen to the rows on screen so that they show `new` —
/// `row_list_update` over the rows' fingerprints.
pub(crate) fn list_update(old: &[ListedRow], new: &[ListedRow]) -> Value {
    let update = row_list_update(old, new, |row| row.id.as_str());
    json!({
        "removed": update.removed,
        "rebuilt": update.rebuilt,
        "inserted": update.inserted,
        "order": update.order,
        "changesNothing": update.changes_nothing,
    })
}

/// `dismissals`: whether each session's row can be dismissed at `now`, and from when — for the
/// callers that wake up at that moment or stop watching at it, without the words.
pub(crate) fn dismissals(sessions: Vec<Value>, now: Moment) -> Value {
    each_session(sessions, |snapshot| {
        dismissal_json(dismissal(snapshot, now))
    })
}

/// `answer` for each session in its own place, `null` where the session cannot be read or
/// answered.
fn each_session(sessions: Vec<Value>, answer: impl Fn(&SessionSnapshot) -> Option<Value>) -> Value {
    Value::Array(
        sessions
            .into_iter()
            .map(|session| {
                serde_json::from_value::<SessionRecord>(session)
                    .ok()
                    .and_then(SessionRecord::snapshot)
                    .and_then(|snapshot| answer(&snapshot))
                    .unwrap_or(Value::Null)
            })
            .collect(),
    )
}

/// A dismissal as the app spells it: `now`, or `notYet` and `notOffered` with their moment in
/// seconds since 2001.
fn dismissal_json(dismissal: RowDismissal) -> Option<Value> {
    Some(match dismissal {
        RowDismissal::Now => json!({ "kind": "now" }),
        RowDismissal::NotYet { at } => json!({ "kind": "notYet", "at": file_seconds(at)? }),
        RowDismissal::NotOffered { until } => {
            json!({ "kind": "notOffered", "at": file_seconds(until)? })
        }
    })
}

/// `sessionTexts`: what the hover card says of one session's work and name, beside the row's
/// own words — every kind of work counted, not only the ones the template draws.
pub(crate) fn session_texts(session: SessionRecord) -> Option<Value> {
    let snapshot = session.snapshot()?;
    let counts: Vec<Value> = activity_counts(&snapshot)
        .into_iter()
        .map(|(kind, count)| counted(kind, count))
        .collect();
    Some(json!({
        "activityCounts": counts,
        "activities": activities_text(&snapshot),
        "backgroundWork": background_work_text(&snapshot),
        "thread": thread_text(&snapshot),
        "noName": no_name_text(&snapshot),
    }))
}

/// `counterTexts`: the number beside each counter, `null` for a counter that draws none. Asked
/// for counts no session holds — none, or more than any row shows — by the app's tests that
/// check these words against what the Swift app printed.
pub(crate) fn counter_texts(counts: &[Counted]) -> Option<Value> {
    let texts = counts
        .iter()
        .map(|counted| {
            Some(counter_text(
                ActivityKind::named(&counted.kind)?,
                counted.count,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(json!(texts))
}

/// One kind of work and how many of it run.
#[derive(Debug, Deserialize)]
pub(crate) struct Counted {
    kind: String,
    count: usize,
}

/// Rows as the app measured them, all drawn in one size.
#[derive(Debug, Deserialize)]
pub(crate) struct MeasuredRows {
    rows: Vec<MeasuredRow>,
    spacing: f64,
    comfortable: f64,
    least: f64,
}

#[derive(Debug, Deserialize)]
struct MeasuredRow {
    pieces: Vec<MeasuredPiece>,
    #[serde(rename = "givesWay")]
    gives_way: Option<String>,
    /// From the row's first piece to its last.
    width: f64,
}

#[derive(Debug, Deserialize)]
struct MeasuredPiece {
    part: String,
    counts: Option<String>,
    width: f64,
    bare: Option<f64>,
    #[serde(default, rename = "isSingle")]
    is_single: bool,
}

impl MeasuredPiece {
    fn piece(&self) -> Option<RowPiece> {
        let counts = match &self.counts {
            Some(kind) => Some(ActivityKind::named(kind)?),
            None => None,
        };
        Some(RowPiece {
            part: RowPart::named(&self.part)?,
            counts,
            width: self.width,
            bare: self.bare,
            is_single: self.is_single,
        })
    }
}

/// `rowFits`: what becomes of each piece of each row (`widget_fit`): `whole`, `bare`, `leftOut`,
/// or a number, the width its words are cut to. One question for the whole list, which a new
/// width builds anew. A row with a piece this core does not know
/// is `null` in its own place.
pub(crate) fn fits(measured: &MeasuredRows) -> Value {
    let row_fits = |row: &MeasuredRow| {
        let pieces: Vec<RowPiece> = row
            .pieces
            .iter()
            .map(MeasuredPiece::piece)
            .collect::<Option<_>>()?;
        let gives_way = row.gives_way.as_deref().and_then(RowPart::named);
        let room = RowRoom {
            width: row.width,
            spacing: measured.spacing,
            comfortable: measured.comfortable,
            least: measured.least,
        };
        Some(
            fit_row(&pieces, gives_way, room)
                .into_iter()
                .map(|fit| match fit {
                    PieceFit::Whole => json!("whole"),
                    PieceFit::Bare => json!("bare"),
                    PieceFit::LeftOut => json!("leftOut"),
                    PieceFit::Cut(width) => json!(width),
                })
                .collect::<Vec<_>>(),
        )
    };
    json!(measured.rows.iter().map(row_fits).collect::<Vec<_>>())
}

/// `elapsedTexts`: each row's timer. One question a tick for the whole list.
pub(crate) fn elapsed_texts(seconds: &[f64]) -> Value {
    json!(
        seconds
            .iter()
            .map(|&seconds| compact_elapsed(seconds))
            .collect::<Vec<_>>()
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;

    fn ask(question: &Value) -> Option<Value> {
        let answer = query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    fn template(parts: &[&str], flexible: Option<&str>, kinds: &[&str]) -> Value {
        json!({ "parts": parts, "flexible": flexible, "counterKinds": kinds,
            "nameStyle": "title", "modelStyle": "effort", "contextStyle": "tokens",
            "resourceStyle": "both", "reservesDismissColumn": true })
    }

    /// A template built in the app comes back repaired: one gap at the end, the first part
    /// that can give way, every kind counted when none was chosen, the styles as given.
    #[test]
    fn a_template_from_the_app_comes_back_repaired() {
        let answer = ask(&json!({ "op": "rowLayout",
            "template": template(&["timer", "name", "name"], Some("lamp"), &[]) }))
        .unwrap();

        assert_eq!(
            answer,
            json!({ "parts": ["timer", "name", "gap"], "flexible": "name",
                "counterKinds": ["shell", "subagent", "backgroundTask", "compaction", "advisor",
                    "elicitation", "tool"],
                "nameStyle": "title", "modelStyle": "effort", "contextStyle": "tokens",
                "resourceStyle": "both", "reservesDismissColumn": true })
        );
        assert_eq!(
            ask(&json!({ "op": "rowLayout", "template": template(&[], None, &["tool"]) })).unwrap()
                ["parts"],
            json!(["gap"]),
            "no parts is the gap alone, not the standard template"
        );
    }

    /// A name the core does not know is a mismatch with the app, and is refused.
    #[test]
    fn a_template_naming_what_the_core_does_not_know_is_refused() {
        for unknown in [
            template(&["usageLimits"], None, &[]),
            template(&["gap"], Some("usageLimits"), &[]),
            template(&["gap"], None, &["usageLimits"]),
        ] {
            assert_eq!(
                ask(&json!({ "op": "rowLayout", "template": unknown })),
                None
            );
        }
    }

    /// The settings file's values are read whatever their type — a flag written as `1` is no
    /// flag — and a template is written as strings and one flag.
    #[test]
    fn the_settings_file_is_read_and_written_through_the_bridge() {
        let read = ask(&json!({ "op": "rowLayoutRead", "settings": {
            "rowLayout.parts": " lamp , name ,gap", "rowLayout.reservesDismissColumn": 1 } }))
        .unwrap();
        assert_eq!(read["parts"], json!(["lamp", "name", "gap"]));
        assert_eq!(read["reservesDismissColumn"], false);
        assert_eq!(
            ask(&json!({ "op": "rowLayoutRead", "settings": {} })).unwrap()["parts"],
            json!([
                "timer", "lamp", "agent", "fault", "name", "gap", "counters", "context"
            ])
        );

        assert_eq!(
            ask(&json!({ "op": "rowLayoutValues",
                "template": template(&["lamp", "gap", "context"], None, &["tool", "shell"]) }))
            .unwrap(),
            json!({ "rowLayout.parts": "lamp,gap,context", "rowLayout.flexible": "",
                "rowLayout.nameStyle": "title", "rowLayout.modelStyle": "effort",
                "rowLayout.contextStyle": "tokens", "rowLayout.resourceStyle": "both",
                "rowLayout.counterKinds": "shell,tool",
                "rowLayout.reservesDismissColumn": true })
        );
        assert_eq!(
            ask(&json!({ "op": "rowPartsGivingWay" })).unwrap(),
            json!(["name", "project", "branch", "model", "thread"])
        );
    }

    /// The timer's moments give the tone `timer_tone` gives at every moment around them,
    /// for every phase.
    #[test]
    fn the_timers_moments_give_the_tone_at_any_moment() {
        use crate::memory_files::SessionRecord;
        use crate::widget_row_parts::{TimerTone, timer_tone};
        use std::time::Duration;

        let phases = [
            "idle",
            "planning",
            "executing",
            "waitingForUser",
            "waitingForChildren",
            "completed",
            "failed",
            "rateLimited",
            "terminalClosed",
            "disconnected",
            "sessionClosed",
        ];
        for phase in phases {
            let mut session = busy();
            session["phase"] = json!(phase);
            let snapshot = serde_json::from_value::<SessionRecord>(session)
                .unwrap()
                .snapshot()
                .unwrap();
            let moments = super::timer_moments(&snapshot);
            let last = snapshot.last_observed_at;
            for millis in [
                -1_000_i64, 0, 1, 14_999, 15_000, 15_001, 59_999, 60_000, 60_001, 3_600_000,
            ] {
                let now = if millis < 0 {
                    last.before(Duration::from_millis(1_000))
                } else {
                    last.after(Duration::from_millis(millis.unsigned_abs()))
                };
                let tone = match moments {
                    super::TimerMoments::NoSignal => TimerTone::NoSignal,
                    super::TimerMoments::At { stale, .. } if now >= stale => TimerTone::Stale,
                    super::TimerMoments::At { quiet, .. } if now >= quiet => TimerTone::Quiet,
                    super::TimerMoments::Never | super::TimerMoments::At { .. } => {
                        TimerTone::Current
                    }
                };
                assert_eq!(tone, timer_tone(&snapshot, now), "{phase} {millis}");
            }
        }
    }

    /// Memory before processor, as the template's style asks, a dash where no reading gave
    /// a figure; the widest figures, the load capped at `999%`.
    #[test]
    fn resource_texts_and_the_widest_figures() {
        let figures = json!([{ "footprint": 1_073_741_823_u64, "cpuLoad": 0.5 },
            { "footprint": 1_073_741_824_u64, "cpuLoad": null }, null]);
        assert_eq!(
            ask(&json!({ "op": "rowResourceTexts", "style": "both", "figures": figures })),
            Some(json!([["1024 MB", "50%"], ["1.0 GB", "–"], ["–", "–"]]))
        );
        assert_eq!(
            ask(&json!({ "op": "rowResourceTexts", "style": "processor", "figures": figures })),
            Some(json!([["50%"], ["–"], ["–"]]))
        );
        assert_eq!(
            ask(&json!({ "op": "rowResourceTexts", "style": "neither", "figures": [] })),
            None
        );
        assert_eq!(
            ask(&json!({ "op": "rowWidestFigures", "cores": 14 })),
            Some(json!({ "memory": ["1023 MB", "99.9 GB"], "load": "999%" }))
        );
    }

    #[test]
    fn each_row_is_fitted_in_its_own_place() {
        let pieces = json!([
            { "part": "name", "width": 200.0 },
            { "part": "branch", "width": 80.0 },
            { "part": "gap", "width": 0.0 },
            { "part": "counters", "counts": "shell", "width": 23.0, "bare": 13.0, "isSingle": true },
            { "part": "counters", "counts": "tool", "width": 13.0 },
        ]);
        let fits = |rows: Value| {
            ask(
                &json!({ "op": "rowFits", "spacing": 6.0, "comfortable": 104.0, "least": 52.0,
                "rows": rows }),
            )
        };
        assert_eq!(
            fits(json!([
                { "pieces": pieces, "givesWay": "name", "width": 340.0 },
                { "pieces": pieces, "givesWay": "name", "width": 200.0 },
                { "pieces": pieces, "givesWay": null, "width": 90.0 },
                { "pieces": [{ "part": "nothing", "width": 1.0 }], "width": 90.0 },
            ])),
            Some(json!([
                ["whole", "whole", "whole", "whole", "whole"],
                [156.0, "leftOut", "whole", "bare", "whole"],
                [65.0, "leftOut", "whole", "bare", "leftOut"],
                null,
            ]))
        );
    }

    fn busy() -> Value {
        json!({ "id": "claude:busy", "source": "claude", "arrivalIndex": 0, "mode": "unknown",
            "phase": "executing", "lastObservedAt": 800_000_000, "title": "Port the widget",
            "projectName": "agent-watch", "modelName": "claude-opus-5-5", "reasoningEffort": "high",
            "clientKind": "cli", "contextTelemetry": { "totalInputTokens": 123_456, "usedPercentage": 61.5 },
            "activities": [
                { "id": "s1", "kind": "shell", "startedAt": 799_999_970, "outlivesTurn": false, "outlivesItsCall": false },
                { "id": "s2", "kind": "shell", "startedAt": 799_999_970, "outlivesTurn": false, "outlivesItsCall": false },
                { "id": "t1", "kind": "tool", "startedAt": 799_999_970, "outlivesTurn": false, "outlivesItsCall": false },
            ] })
    }

    /// One question answers every row of a list: each word part the session has something
    /// for, whether or not the template draws it, the counters the template asks for and the
    /// context in its style.
    #[test]
    fn the_words_of_a_list_of_rows_come_in_one_answer() {
        let unnamed = json!({ "id": "codex:quiet", "source": "codex", "arrivalIndex": 1,
            "mode": "unknown", "phase": "idle", "lastObservedAt": 800_000_000, "activities": [],
            "projectName": "plata" });
        let answer = ask(&json!({ "op": "rows", "sessions": [busy(), unnamed], "now": 800_000_400, "watchesResources": false,
            "template": template(&["name", "counters", "context"], Some("name"), &["shell"]) }))
        .unwrap();

        let mut first = answer[0].clone();
        assert!(
            first
                .as_object_mut()
                .unwrap()
                .remove("fingerprint")
                .is_some()
        );
        assert_eq!(
            first,
            json!({ "parts": { "name": "Port the widget", "project": "agent-watch",
                    "model": "claude-opus-5-5 · high", "host": "CLI" },
                "unmarkedName": "Port the widget",
                "counters": [{ "kind": "shell", "count": 2, "text": "2" }],
                "context": "123k",
                "dismissal": { "kind": "notOffered", "at": 800_001_800.0 },
                "showsResources": false,
                "drawn": ["name", "counters", "context", "gap"],
                "flexibleIndex": 0,
                "dismissColumn": { "kind": "heldOpen" },
                "accessibleName": "Port the widget",
                "timer": { "quietAt": 800_000_015.0, "staleAt": 800_000_060.0 } })
        );
        assert_eq!(answer[1]["accessibleName"], json!("Session"));
        assert_eq!(answer[1]["timer"], json!({}));
        assert_eq!(answer[1]["drawn"], json!(["name", "gap"]));
        assert_eq!(
            answer[1]["parts"],
            json!({ "project": "plata" }),
            "a title-only template names nothing unnamed"
        );
        assert_eq!(answer[1]["unmarkedName"], Value::Null);
        assert_eq!(answer[1]["counters"], json!([]));
        assert_eq!(
            ask(
                &json!({ "op": "rows", "sessions": [], "now": 0, "watchesResources": true,
                "template": template(&["gap"], None, &[]) })
            ),
            Some(json!([]))
        );
    }

    /// A session the core cannot read answers `unread` and its fingerprint in its own place and
    /// leaves the other rows their words; a template it cannot read refuses the whole list. A
    /// moment before 1677 is not unreadable: it is taken as the earliest moment the core holds,
    /// as every moment the app hands in is.
    #[test]
    fn an_unreadable_session_is_unread_in_its_place_and_an_unreadable_template_refuses() {
        let mut far = busy();
        far["lastObservedAt"] = json!(-63_114_076_800.0);
        let answer = ask(
            &json!({ "op": "rows", "now": 800_000_400, "watchesResources": false,
            "sessions": [{ "id": "claude:x" }, busy(), far],
            "template": template(&["gap"], None, &[]) }),
        )
        .unwrap();
        assert_eq!(answer[0]["unread"], true, "a record missing its fields");
        assert!(answer[0]["fingerprint"].is_string());
        assert_eq!(answer[0].get("parts"), None);
        assert_eq!(answer[1]["parts"]["project"], "agent-watch");
        assert_eq!(answer[2].get("unread"), None, "a moment before 1677");
        assert_eq!(answer[2]["parts"]["project"], "agent-watch");
        assert_eq!(
            ask(
                &json!({ "op": "rows", "sessions": [busy()], "now": 0, "watchesResources": false,
                "template": template(&["usageLimits"], None, &[]) })
            ),
            None
        );
    }

    /// The row's `×` follows the clock — no button while it works, a working one once it has
    /// been silent half an hour — and the memory column only a session with a process of its
    /// own, under a template that draws it, while watching is on.
    #[test]
    fn a_row_answers_its_dismissal_and_whether_it_measures() {
        let mut measured = busy();
        measured["agentProcessID"] = json!(4242);
        let ask_rows = |now: i64, watches: bool, parts: &[&str]| {
            ask(
                &json!({ "op": "rows", "sessions": [busy(), measured.clone()], "now": now,
                "watchesResources": watches, "template": template(parts, None, &[]) }),
            )
            .unwrap()
        };
        let early = ask_rows(800_000_400, true, &["resources"]);
        assert_eq!(
            early[1]["dismissal"],
            json!({ "kind": "notOffered", "at": 800_001_800.0 })
        );
        assert_eq!(early[0]["showsResources"], false, "no process of its own");
        assert_eq!(early[1]["showsResources"], true);
        assert_eq!(
            ask_rows(800_001_800, true, &["resources"])[1]["dismissal"],
            json!({ "kind": "now" })
        );
        assert_eq!(
            ask_rows(800_000_400, false, &["resources"])[1]["showsResources"],
            false,
            "not watching"
        );
        assert_eq!(
            ask_rows(800_000_400, true, &["gap"])[1]["showsResources"],
            false,
            "not drawn"
        );

        let mut done = busy();
        done["phase"] = json!("completed");
        assert_eq!(
            ask(&json!({ "op": "dismissals", "now": 800_000_400,
                "sessions": [done, { "id": "claude:x" }, busy()] })),
            Some(json!([{ "kind": "notYet", "at": 800_001_800.0 }, null,
                { "kind": "notOffered", "at": 800_001_800.0 }]))
        );
    }

    /// A row's fingerprint names what it is drawn from: the same session, template and moment
    /// give the same one whatever order the app wrote the keys in, and any field of the session
    /// changes it — one this core does not read included — as do the template, the `×` and
    /// the memory column.
    #[test]
    fn a_rows_fingerprint_changes_with_anything_it_is_drawn_from() {
        let print = |session: Value, parts: &[&str], now: i64, watches: bool| {
            ask(&json!({ "op": "rows", "sessions": [session], "now": now, "watchesResources": watches,
                "template": template(parts, None, &[]) }))
            .unwrap()[0]["fingerprint"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let base = print(busy(), &["name", "resources"], 800_000_400, true);
        let reordered: Value = serde_json::from_str(&format!(
            "{{\"title\":\"Port the widget\",{}",
            &busy().to_string()[1..]
        ))
        .unwrap();
        assert_eq!(
            print(reordered, &["name", "resources"], 800_000_400, true),
            base
        );
        assert_eq!(
            print(busy(), &["name", "resources"], 800_001_000, true),
            base,
            "the same `×`"
        );

        let mut retitled = busy();
        retitled["title"] = json!("Port the core");
        let mut unknown = busy();
        unknown["fieldOnlyTheAppKnows"] = json!(1);
        let mut measured = busy();
        measured["agentProcessID"] = json!(4242);
        for (changed, why) in [
            (
                print(retitled, &["name", "resources"], 800_000_400, true),
                "a field",
            ),
            (
                print(unknown, &["name", "resources"], 800_000_400, true),
                "a field the core skips",
            ),
            (
                print(busy(), &["name", "gap"], 800_000_400, true),
                "the template",
            ),
            (
                print(busy(), &["name", "resources"], 800_001_800, true),
                "the `×`",
            ),
            (
                print(measured.clone(), &["name", "resources"], 800_000_400, false),
                "watching off",
            ),
        ] {
            assert_ne!(changed, base, "{why}");
        }
        assert_ne!(
            print(measured.clone(), &["name", "resources"], 800_000_400, true),
            print(measured, &["name", "resources"], 800_000_400, false),
            "the memory column"
        );
    }

    /// The rows on screen against a new list, by session and fingerprint: one changed row is
    /// rebuilt, a reorder only reorders, and a row without a fingerprint is always rebuilt.
    #[test]
    fn a_new_list_rebuilds_only_the_rows_whose_fingerprint_changed() {
        let row = |id: &str, print: Option<&str>| json!({ "id": id, "fingerprint": print });
        let update = |old: Value, new: Value| {
            ask(&json!({ "op": "rowListUpdate", "old": old, "new": new })).unwrap()
        };
        assert_eq!(
            update(
                json!([
                    row("a", Some("1")),
                    row("b", Some("2")),
                    row("gone", Some("3"))
                ]),
                json!([
                    row("b", Some("2*")),
                    row("a", Some("1")),
                    row("new", Some("4"))
                ])
            ),
            json!({ "removed": ["gone"], "rebuilt": ["b"], "inserted": ["new"],
                "order": ["b", "a", "new"], "changesNothing": false })
        );
        let same = json!([row("a", Some("1")), row("b", Some("2"))]);
        assert_eq!(update(same.clone(), same)["changesNothing"], true);
        assert_eq!(
            update(json!([row("a", None)]), json!([row("a", None)]))["rebuilt"],
            json!(["a"])
        );
    }

    /// The card's words about a session's work count every kind, not only the template's.
    #[test]
    fn the_cards_words_count_every_kind_of_work() {
        let answer = ask(&json!({ "op": "sessionTexts", "session": busy() })).unwrap();
        assert_eq!(
            answer["activityCounts"],
            json!([{ "kind": "shell", "count": 2, "text": "2" },
                { "kind": "tool", "count": 1, "text": "1" }])
        );
        assert_eq!(
            answer["activities"],
            "waiting on 2 shell commands · 1 tool call"
        );
        assert_eq!(answer["backgroundWork"], "");
        assert_eq!(answer["thread"], Value::Null);
    }

    /// Numbers and timers are asked for a whole list at once; a kind the core does not know
    /// is a mismatch with the app.
    #[test]
    fn counters_and_timers_are_answered_for_a_list() {
        assert_eq!(
            ask(&json!({ "op": "counterTexts",
                "counts": [{ "kind": "shell", "count": 3 }, { "kind": "advisor", "count": 1 }] })),
            Some(json!(["3", null]))
        );
        assert_eq!(
            ask(
                &json!({ "op": "counterTexts", "counts": [{ "kind": "usageLimits", "count": 1 }] })
            ),
            None
        );
        assert_eq!(
            ask(&json!({ "op": "elapsedTexts", "seconds": [-5, 59.4, 3_600, 9e9] })),
            Some(json!(["0s", "59s", "1h", "99d"]))
        );
    }
}
