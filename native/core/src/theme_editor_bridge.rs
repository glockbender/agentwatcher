//! The theme editor's rules as the Swift app's settings window asks for them over the bridge
//! (ADR-0032): the scopes an edit may go into, which of the editor's fields apply, the notes the
//! Appearance, Theme and Timing pages show, how a Timing number is written and the editor's
//! examples. The rules are `theme_editor`'s; this module only spells them for the app.
//!
//! What does not depend on the theme on screen comes back in one answer, `vocabulary`, for the
//! app to keep: the editor's views read it on every slider tick. The notes that do depend on it
//! are `notes`. A change itself stays a closure of the app's: the core says which looks a scope
//! writes, and whether anything changed is compared where the change is made.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::session::SessionPhase;
use crate::theme::{LampMotion, Theme, TimingUnit, WidgetMaterial};
use crate::theme_editor::{
    FOLDER_NOTE, PREVIEW_COUNTS, PREVIEW_COUNTS_SECONDS, PREVIEW_LINES, SAMPLE_PHASES, ThemeScope,
    corner_written, cycle_applies, fade_to_applies, material_note, name_note, opacity_applies,
    opacity_text, slider_text, state_colour_help, themes_note,
};

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Everything the editor says that the theme on screen does not change.
    #[serde(rename_all = "camelCase")]
    Vocabulary { system_has_liquid_glass: bool },
    /// The notes under the theme's name and under the Appearance page's themes.
    #[serde(rename_all = "camelCase")]
    Notes {
        #[serde(default)]
        problem: Option<String>,
        #[serde(default)]
        unreadable: Vec<String>,
        in_use_name: String,
    },
    /// The opacity slider's help.
    OpacityText { opacity: f64 },
    /// The number beside a slider, with its unit.
    SliderText {
        value: f64,
        decimals: usize,
        unit: String,
    },
}

const UNITS: [(&str, TimingUnit); 3] = [
    ("seconds", TimingUnit::Seconds),
    ("fraction", TimingUnit::Fraction),
    ("points", TimingUnit::Points),
];

pub(crate) fn answer(rule: Rule) -> Value {
    match rule {
        Rule::Vocabulary {
            system_has_liquid_glass,
        } => vocabulary(system_has_liquid_glass),
        Rule::Notes {
            problem,
            unreadable,
            in_use_name,
        } => {
            let mut in_use = Theme::standard();
            in_use.name = in_use_name;
            json!({
                "name": name_note(problem.as_deref(), &in_use),
                "themes": themes_note(problem.as_deref(), &unreadable),
            })
        }
        Rule::OpacityText { opacity } => json!(opacity_text(opacity)),
        // No slider shows more than two decimals; the bound keeps a wrong number from asking for
        // a string of any length.
        Rule::SliderText {
            value,
            decimals,
            unit,
        } => json!(slider_text(value, decimals.min(6), &unit)),
    }
}

fn vocabulary(system_has_liquid_glass: bool) -> Value {
    let scopes: Map<String, Value> = ThemeScope::ALL
        .into_iter()
        .map(|scope| {
            // Which looks a scope writes, read from the change it makes: a mark only an edit
            // puts there.
            let mut theme = Theme::standard();
            scope.apply(&mut theme, |look| look.opacity = -1.0);
            let writes = (theme.light.opacity < 0.0, theme.dark.opacity < 0.0);
            (
                scope.name().to_owned(),
                json!({
                    "title": scope.title(),
                    "writesLight": writes.0,
                    "writesDark": writes.1,
                    "showsDarkOnLight": scope.shows_dark(false),
                    "showsDarkOnDark": scope.shows_dark(true),
                }),
            )
        })
        .collect();
    let materials: Map<String, Value> = WidgetMaterial::ALL
        .into_iter()
        .map(|material| {
            (
                material.name().to_owned(),
                json!({
                    "note": material_note(material, system_has_liquid_glass),
                    "opacityApplies": opacity_applies(material, system_has_liquid_glass),
                }),
            )
        })
        .collect();
    let motions: Map<String, Value> = LampMotion::ALL
        .into_iter()
        .map(|motion| {
            (
                motion.name().to_owned(),
                json!({
                    "fadeToApplies": fade_to_applies(motion),
                    "cycleApplies": cycle_applies(motion),
                }),
            )
        })
        .collect();
    let mut colour_help: Map<String, Value> = SessionPhase::ALL
        .into_iter()
        .map(|phase| {
            (
                phase.name().to_owned(),
                json!(state_colour_help(Some(phase))),
            )
        })
        .collect();
    colour_help.insert("own".to_owned(), json!(state_colour_help(None)));
    let units: Map<String, Value> = UNITS
        .into_iter()
        .map(|(name, unit)| {
            (
                name.to_owned(),
                json!({
                    "decimals": unit.decimals(),
                    "suffix": unit.suffix(),
                    // Points are written whole; the app rounds as `written` does, half away from zero.
                    "whole": (unit.written(0.4) - 0.4).abs() > f64::EPSILON,
                }),
            )
        })
        .collect();
    json!({
        "scopes": scopes,
        "materials": materials,
        "motions": motions,
        "stateColourHelp": colour_help,
        "folderNote": FOLDER_NOTE,
        "units": units,
        "corners": { "right": corner_written(true), "left": corner_written(false) },
        "samplePhases": SAMPLE_PHASES.map(SessionPhase::name),
        "previewCounts": PREVIEW_COUNTS.map(|counts| json!({
            "needsPerson": counts.needs_person,
            "working": counts.working,
            "done": counts.done,
            "quiet": counts.quiet,
        })),
        "previewCountsSeconds": PREVIEW_COUNTS_SECONDS,
        "previewLines": PREVIEW_LINES.map(|(title, phase)| json!({ "title": title, "phase": phase.name() })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::query;

    fn ask(rule: &Value) -> Option<Value> {
        let answer = query(
            serde_json::to_vec(&json!({ "op": "themeEditorRule", "rule": rule }))
                .unwrap()
                .as_slice(),
        )?;
        serde_json::from_slice::<Value>(&answer)
            .ok()?
            .get("result")
            .cloned()
    }

    #[test]
    fn a_scope_writes_the_looks_it_names_and_shows_the_one_on_screen_for_both() {
        let answer = ask(&json!({ "rule": "vocabulary", "systemHasLiquidGlass": true })).unwrap();
        let both = &answer["scopes"]["both"];
        assert_eq!(both["title"], "Light and Dark");
        assert_eq!(
            (both["writesLight"].as_bool(), both["writesDark"].as_bool()),
            (Some(true), Some(true))
        );
        assert_eq!(both["showsDarkOnDark"], true);
        let light = &answer["scopes"]["light"];
        assert_eq!(
            (
                light["writesLight"].as_bool(),
                light["writesDark"].as_bool()
            ),
            (Some(true), Some(false))
        );
        assert_eq!(light["showsDarkOnDark"], false);
        assert_eq!(answer["scopes"]["dark"]["showsDarkOnLight"], true);
    }

    #[test]
    fn a_sliders_number_is_written_with_its_unit() {
        let text = |value: f64, decimals: usize, unit: &str| {
            ask(
                &json!({ "rule": "sliderText", "value": value, "decimals": decimals, "unit": unit }),
            )
        };
        assert_eq!(text(2.55, 1, "s"), Some(json!("2.5 s")));
        assert_eq!(text(0.125, 2, ""), Some(json!("0.12 ")));
        assert_eq!(text(24.0, 0, "pt"), Some(json!("24 pt")));
    }

    #[test]
    fn the_vocabulary_names_every_material_motion_unit_and_example() {
        let without = ask(&json!({ "rule": "vocabulary", "systemHasLiquidGlass": false })).unwrap();
        assert!(
            without["materials"]["glass"]["note"]
                .as_str()
                .unwrap()
                .starts_with("Glass needs macOS 26.")
        );
        assert_eq!(without["materials"]["solid"]["opacityApplies"], false);
        assert_eq!(without["motions"]["steady"]["cycleApplies"], false);
        assert_eq!(without["motions"]["gradient"]["fadeToApplies"], true);
        assert_eq!(without["units"]["points"]["whole"], true);
        assert_eq!(without["units"]["seconds"]["whole"], false);
        assert_eq!(
            without["stateColourHelp"]["own"],
            "This state's own colour."
        );
        assert_eq!(without["units"]["fraction"]["decimals"], 2);
        assert_eq!(
            without["corners"],
            json!({ "right": "topRight", "left": "topLeft" })
        );
        assert_eq!(
            without["samplePhases"],
            json!(["waitingForUser", "executing", "completed"])
        );
        assert_eq!(
            without["previewCounts"][0],
            json!({ "needsPerson": 1, "working": 3, "done": 1, "quiet": 6 })
        );
        assert_eq!(without["previewCountsSeconds"], 3.0);
        assert_eq!(
            without["previewLines"][1],
            json!({ "title": "Port the probe", "phase": "failed" })
        );
        let note = |answer: &Value, material: &str| {
            answer["materials"][material]["note"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let with = ask(&json!({ "rule": "vocabulary", "systemHasLiquidGlass": true })).unwrap();
        assert!(note(&with, "glass").starts_with("Glass is recommended"));
        assert!(note(&with, "clearGlass").starts_with("Clear glass shows more"));
        assert!(note(&without, "clearGlass").starts_with("Glass needs macOS 26."));
        assert_eq!(
            note(&with, "frosted"),
            "Frosted blurs what is behind the widget."
        );
        assert_eq!(with["materials"]["clearGlass"]["opacityApplies"], true);
    }

    #[test]
    fn a_note_says_the_refusal_first_then_what_a_change_does() {
        let refused =
            ask(&json!({ "rule": "notes", "problem": "No.", "inUseName": "Default" })).unwrap();
        assert_eq!(refused, json!({ "name": "No.", "themes": "No." }));
        let built_in =
            ask(&json!({ "rule": "notes", "unreadable": ["a.json: bad"], "inUseName": "Default" }))
                .unwrap();
        assert!(
            built_in["name"]
                .as_str()
                .unwrap()
                .starts_with("Default is built in.")
        );
        assert_eq!(
            built_in["themes"],
            "Some theme files could not be read: a.json: bad"
        );
        let own = ask(&json!({ "rule": "notes", "inUseName": "Mine" })).unwrap();
        assert!(
            own["name"]
                .as_str()
                .unwrap()
                .starts_with("Every change is used")
        );
        assert_eq!(
            ask(&json!({ "rule": "notes" })),
            None,
            "a question without the theme in use"
        );
    }

    #[test]
    fn the_opacity_is_a_whole_percentage() {
        assert_eq!(
            ask(&json!({ "rule": "opacityText", "opacity": 0.735 })),
            Some(json!("74%"))
        );
        assert_eq!(
            ask(&json!({ "rule": "opacityText", "opacity": 0.125 })),
            Some(json!("13%"))
        );
    }
}
