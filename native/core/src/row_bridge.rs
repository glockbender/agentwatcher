//! The row's template (`widget_row`) for the Swift app, over JSON (ADR-0032).
//!
//! A template crosses as its spelling, the words the settings file uses, so the app keeps its
//! own typed value and the core keeps the rules: how a template is repaired, how it is read
//! from the settings file and written back, and which parts give way when the widget narrows.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::json::JsonValue;
use crate::session::ActivityKind;
use crate::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    row_layout_from_settings, row_layout_settings,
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
}
