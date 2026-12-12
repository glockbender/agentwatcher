//! The row's template (`widget_row`), its words (`widget_text`) and what it decides
//! (`presence`, `widget_row`) for the Swift app, over JSON (ADR-0032).
//!
//! A template crosses as its spelling, the words the settings file uses, so the app keeps its
//! own typed value and the core keeps the rules: how a template is repaired, how it is read
//! from the settings file and written back, and which parts give way when the widget narrows.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::json::JsonValue;
use crate::memory_files::{SessionRecord, file_seconds};
use crate::presence::{RowDismissal, dismissal};
use crate::session::{ActivityKind, SessionSnapshot};
use crate::time::Moment;
use crate::widget_card::no_name_text;
use crate::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    can_measure_resources, row_layout_from_settings, row_layout_settings,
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
    fn of(layout: &RowLayout) -> Self {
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
    fn layout(&self) -> Option<RowLayout> {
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
/// Every word part but the name is answered whether or not the template draws it, so that the
/// app can ask for one part of any session (`rowPartText`) with the same question. The name is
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
/// row's `×` (`dismissal`) and whether it draws its memory and processor part
/// (`showsResources`, `RowModel`'s rule).
///
/// A session this core cannot read — a moment outside the span it holds, a field it does not
/// know — answers `null` in its own place, and the other rows keep their answers. A template it
/// cannot read refuses the whole question: no row could be answered.
pub(crate) fn rows(
    sessions: Vec<Value>,
    template: &Template,
    now: Moment,
    watches_resources: bool,
) -> Option<Value> {
    let layout = template.layout()?;
    let draws_resources = watches_resources && layout.shows(RowPart::Resources);
    Some(each_session(sessions, |snapshot| {
        let mut row = row_texts(snapshot, &layout);
        row.insert(
            "dismissal".to_owned(),
            dismissal_json(dismissal(snapshot, now))?,
        );
        row.insert(
            "showsResources".to_owned(),
            json!(draws_resources && can_measure_resources(snapshot)),
        );
        Some(Value::Object(row))
    }))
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

        assert_eq!(
            answer[0],
            json!({ "parts": { "name": "Port the widget", "project": "agent-watch",
                    "model": "claude-opus-5-5 · high", "host": "CLI" },
                "unmarkedName": "Port the widget",
                "counters": [{ "kind": "shell", "count": 2, "text": "2" }],
                "context": "123k",
                "dismissal": { "kind": "notOffered", "at": 800_001_800.0 },
                "showsResources": false })
        );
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

    /// A session the core cannot read answers `null` in its own place and leaves the other
    /// rows their words; a template it cannot read refuses the whole list.
    #[test]
    fn an_unreadable_session_is_null_in_its_place_and_an_unreadable_template_refuses() {
        let mut far = busy();
        far["lastObservedAt"] = json!(-63_114_076_800.0);
        let answer = ask(
            &json!({ "op": "rows", "now": 800_000_400, "watchesResources": false,
            "sessions": [{ "id": "claude:x" }, busy(), far],
            "template": template(&["gap"], None, &[]) }),
        )
        .unwrap();
        assert_eq!(answer[0], Value::Null, "a record missing its fields");
        assert_eq!(answer[1]["parts"]["project"], "agent-watch");
        assert_eq!(answer[2], Value::Null, "a moment before 1677");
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
