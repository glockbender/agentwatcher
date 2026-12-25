//! A theme's look, for a shell that asks through the bridge: what it decides (`theme_look`),
//! what a change to it writes, and what does not depend on a theme at all (`constants`).
//!
//! A look is asked at every drawing — a lamp, a mark, a menu line, a role's colour — so the
//! bridge answers everything a look decides for one count of sessions by phase in one answer,
//! and the shell keeps it until the look or the counts change. A change goes over as the look
//! and one named change, and comes back as the look to keep.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::session::{SessionAttention, SessionAttentionCounts, SessionPhase};
use crate::theme::{
    ANIMATION_CYCLE_RANGE, DotTiming, FRACTION_RANGE, HALO_CYCLE_RANGE, HALO_RADIUS_RANGE,
    LampMotion, LampStyle, Look, MARK_CYCLE, MenuBarTiming, MenuColors, MenuMotion, OPACITY_RANGE,
    SWAY_CYCLE_RANGE, SWAY_DEGREES_RANGE, SWELL_SCALE_RANGE, SWELL_SECONDS_RANGE, Theme, ThemeMode,
    ThemeRole, Timing, TimingField, TimingUnit, WidgetMaterial, WidgetTiming, is_colour,
    look_value, read_theme, rgba_hex, theme_value, timing_value,
};
use crate::theme_look::{
    ColourSource, MOST_SESSIONS, PhaseCounts, WHITE, breath_depth, icon_cells, phases_of,
    wants_dark_text,
};
use crate::widget_card::{LampShape, lamp_shape};

/// A look as the theme file writes it, with the counts of sessions by phase it is asked about.
#[derive(Deserialize)]
pub(crate) struct LookQuestion {
    look: Value,
    #[serde(default)]
    phases: BTreeMap<String, usize>,
}

/// The look read as the file holds it: the shell sends every field, so nothing is filled in.
fn read_look(look: &Value) -> Option<Look> {
    let file = json!({ "dark": look });
    read_theme(file.to_string().as_bytes())
        .ok()
        .map(|theme| theme.dark)
}

/// The timing as the theme file holds it; the shell sends every number the rule reads.
fn read_timing(timing: &Value) -> Option<Timing> {
    let file = json!({ "timing": timing });
    read_theme(file.to_string().as_bytes())
        .ok()
        .map(|theme| theme.timing)
}

fn phase_counts(phases: &BTreeMap<String, usize>) -> Option<PhaseCounts> {
    phases
        .iter()
        .map(|(phase, count)| Some((SessionPhase::named(phase)?, *count)))
        .collect()
}

/// A colour as the shell draws it: `#RRGGBB`, `AA` after when not opaque. Every colour a look
/// decides is one; a spelling that is not is passed on, and the shell's reading refuses it.
fn colour(spelling: &str) -> Value {
    json!(rgba_hex(spelling).unwrap_or_else(|| spelling.to_owned()))
}

fn style(style: &LampStyle) -> Value {
    json!({
        "color": colour(&style.color),
        "motion": style.motion.name(),
        "fadeTo": colour(&style.fade_to),
        "cycle": style.cycle,
    })
}

fn by_name<T: Copy>(
    items: &[T],
    name: impl Fn(T) -> &'static str,
    value: impl Fn(T) -> Value,
) -> Value {
    Value::Object(
        items
            .iter()
            .map(|item| (name(*item).to_owned(), value(*item)))
            .collect::<Map<_, _>>(),
    )
}

/// Everything the look decides for these counts, or `None` when the look or a phase cannot be
/// read.
pub(crate) fn look_decisions(question: &LookQuestion) -> Option<Value> {
    let look = read_look(&question.look)?;
    let phases = phase_counts(&question.phases)?;
    let sphere = look.sphere_motion();
    // The colours of text on a light and on a dark background: they do not depend on which.
    let text_on = |background: &str| {
        let colours = look.text_colours(background, &WidgetTiming::default());
        json!({
            "text": colour(&colours.text),
            "secondary": colour(&colours.secondary),
            "warning": colour(&colours.warning),
        })
    };
    Some(json!({
        "background": background(&look.widget_background()),
        "textOnLight": text_on(WHITE),
        "textOnDark": text_on("#000000"),
        "lamps": by_name(&SessionPhase::ALL, SessionPhase::name, |phase| style(&look.lamp_style(phase))),
        "roles": by_name(&ThemeRole::ALL, ThemeRole::name, |role| colour(&look.color(role))),
        "ownAccents": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            colour(&look.own_accent(attention))
        }),
        "sources": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            json!(match look.colour_source(attention) {
                ColourSource::Own => "own",
                ColourSource::MostSessions => MOST_SESSIONS,
                ColourSource::Lamp(phase) => phase.name(),
            })
        }),
        "lampFor": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            json!(look.lamp_for(attention, &phases).map(SessionPhase::name))
        }),
        "accents": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            colour(&look.accent(attention, &phases))
        }),
        "marks": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            style(&look.mark_style(attention, &phases))
        }),
        "menuMarks": by_name(&SessionPhase::ALL, SessionPhase::name, |phase| {
            style(&look.menu_mark_style(phase, &phases))
        }),
        "followsLamps": look.follows_lamps(),
        "dependsOnSessionPhases": look.depends_on_session_phases(),
        "menuColors": look.menu_colors().name(),
        "menuMotion": look.menu_motion().name(),
        "material": look.widget_material().name(),
        "opacity": look.widget_opacity(),
        "sphere": {
            "halo": sphere.halo, "haloBreathes": sphere.halo_breathes, "haloCycle": sphere.halo_cycle,
            "sway": sphere.sway, "swayDegrees": sphere.sway_degrees, "swayCycle": sphere.sway_cycle,
            "swell": sphere.swell, "swellSeconds": sphere.swell_seconds, "swellScale": sphere.swell_scale,
            "haloRadius": sphere.halo_radius, "haloOpacity": sphere.halo_opacity,
            "haloBreathLow": sphere.halo_breath_low, "haloBreathHigh": sphere.halo_breath_high,
        },
    }))
}

// MARK: - Everything else

/// One question about a look, a colour or a theme's timing.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The built-in theme, and the names, ranges and fields no theme changes.
    #[serde(rename_all = "camelCase")]
    Constants { system_has_liquid_glass: bool },
    /// The look once this change is made.
    Edit { look: Value, change: Change },
    /// The timing with every number held to its range.
    Timing { timing: Value },
    /// What the widget's text is drawn for: the theme's background, or the desktop behind glass.
    #[serde(rename_all = "camelCase")]
    TextBackground {
        look: Value,
        dark: bool,
        /// As `constants` answered it for the material and this system.
        drawn_material: String,
    },
    /// How far each state's mark fades at the bottom of its breath.
    BreathDepths { timing: Value },
    /// The menu bar's icon, a cell for each state shown.
    IconCells(Box<IconQuestion>),
}

#[derive(Deserialize)]
pub(crate) struct IconQuestion {
    /// Needs you, working, done, idle.
    counts: [usize; 4],
    shown: Vec<String>,
    look: Value,
    #[serde(default)]
    phases: BTreeMap<String, usize>,
    /// The timing in use, or its `menuBar` block alone.
    timing: Value,
}

/// One change of the theme editor's to a look.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Change {
    Role {
        role: String,
        colour: String,
    },
    OwnAccent {
        attention: String,
        colour: String,
    },
    /// `own`, `mostSessions` or a phase.
    Source {
        attention: String,
        source: String,
    },
    FollowsLamps {
        on: bool,
    },
    MarkMotion {
        attention: String,
        motion: String,
        fade_to: String,
        cycle: f64,
    },
    MenuColors {
        value: String,
    },
    MenuMotion {
        value: String,
    },
    Background {
        colour: String,
    },
    Material {
        value: String,
    },
    Opacity {
        value: f64,
    },
    Lamp {
        phase: String,
        color: String,
        motion: String,
        fade_to: String,
        cycle: f64,
    },
    RestoreLamps,
}

pub(crate) fn answer(rule: &Rule) -> Option<Value> {
    Some(match rule {
        Rule::Constants {
            system_has_liquid_glass,
        } => constants(*system_has_liquid_glass),
        Rule::Edit { look, change } => {
            let mut look = read_look(look)?;
            edit(&mut look, change)?;
            json!(look_value(&look))
        }
        Rule::Timing { timing } => json!(timing_value(&read_timing(timing)?.clamped())),
        Rule::TextBackground {
            look,
            dark,
            drawn_material,
        } => {
            let glass = WidgetMaterial::named(drawn_material)?.needs_liquid_glass();
            background(&read_look(look)?.text_background(*dark, glass))
        }
        Rule::BreathDepths { timing } => {
            let menu_bar = read_timing(timing)?.menu_bar;
            by_name(
                &SessionAttention::ALL,
                SessionAttention::name,
                |attention| json!(breath_depth(attention, &menu_bar)),
            )
        }
        Rule::IconCells(question) => cells(question)?,
    })
}

/// A background and whether its text is dark.
fn background(spelling: &str) -> Value {
    json!({ "colour": colour(spelling), "darkText": wants_dark_text(spelling) })
}

/// Makes the change, or nothing for a name the core does not know.
fn edit(look: &mut Look, change: &Change) -> Option<()> {
    match change {
        Change::Role { role, colour } => look.set_color(ThemeRole::named(role)?, colour),
        Change::OwnAccent { attention, colour } => {
            look.set_own_accent(SessionAttention::named(attention)?, colour);
        }
        Change::Source { attention, source } => {
            let source = match source.as_str() {
                "own" => ColourSource::Own,
                MOST_SESSIONS => ColourSource::MostSessions,
                phase => ColourSource::Lamp(SessionPhase::named(phase)?),
            };
            look.set_colour_source(SessionAttention::named(attention)?, source);
        }
        Change::FollowsLamps { on } => look.set_follows_lamps(*on),
        Change::MarkMotion {
            attention,
            motion,
            fade_to,
            cycle,
        } => look.set_mark_motion(
            SessionAttention::named(attention)?,
            LampMotion::named(motion)?,
            fade_to,
            *cycle,
        ),
        Change::MenuColors { value } => look.set_menu_colors(MenuColors::named(value)?),
        Change::MenuMotion { value } => look.set_menu_motion(MenuMotion::named(value)?),
        Change::Background { colour } => look.set_background(colour),
        Change::Material { value } => look.set_widget_material(WidgetMaterial::named(value)?),
        Change::Opacity { value } => look.set_widget_opacity(*value),
        Change::Lamp {
            phase,
            color,
            motion,
            fade_to,
            cycle,
        } => {
            let phase = SessionPhase::named(phase)?;
            let style = LampStyle {
                color: is_colour(color).then(|| color.clone())?,
                motion: LampMotion::named(motion)?,
                fade_to: is_colour(fade_to).then(|| fade_to.clone())?,
                cycle: *cycle,
            };
            look.set_lamp_style(phase, &style);
        }
        Change::RestoreLamps => look.restore_default_lamps(),
    }
    Some(())
}

fn cells(question: &IconQuestion) -> Option<Value> {
    let [needs_person, working, done, quiet] = question.counts;
    let shown = question
        .shown
        .iter()
        .map(|name| SessionAttention::named(name))
        .collect::<Option<Vec<_>>>()?;
    let cells = icon_cells(
        SessionAttentionCounts {
            needs_person,
            working,
            done,
            quiet,
        },
        &shown,
        &read_look(&question.look)?,
        &phase_counts(&question.phases)?,
        &read_timing(&question.timing)?.menu_bar,
    );
    Some(Value::Array(
        cells
            .iter()
            .map(|cell| {
                json!({
                    "attention": cell.attention.name(),
                    "count": cell.count,
                    "accent": colour(&cell.accent),
                    "breathDepth": cell.breath_depth,
                    "cycle": cell.cycle,
                    "fadeTo": cell.fade_to.as_deref().map(colour),
                })
            })
            .collect(),
    ))
}

fn range(range: &RangeInclusive<f64>) -> Value {
    json!([range.start(), range.end()])
}

fn fields<Group>(fields: &[TimingField<Group>]) -> Value {
    Value::Array(
        fields
            .iter()
            .map(|field| {
                json!({
                    "key": field.key,
                    "title": field.title,
                    "range": range(&field.range),
                    "unit": match field.unit {
                        TimingUnit::Seconds => "seconds",
                        TimingUnit::Fraction => "fraction",
                        TimingUnit::Points => "points",
                    },
                })
            })
            .collect(),
    )
}

fn constants(system_has_liquid_glass: bool) -> Value {
    json!({
        "standard": theme_value(&Theme::standard()),
        "roles": by_name(&ThemeRole::ALL, ThemeRole::name, |role| json!(role.title())),
        "modes": by_name(&ThemeMode::ALL, ThemeMode::name, |mode| json!(mode.title())),
        "motions": by_name(&LampMotion::ALL, LampMotion::name, |motion| json!(motion.title())),
        "materials": by_name(&WidgetMaterial::ALL, WidgetMaterial::name, |material| json!({
            "title": material.title(),
            "needsLiquidGlass": material.needs_liquid_glass(),
            "drawn": material.drawn_with(system_has_liquid_glass, false).name(),
            "drawnReducingTransparency": material.drawn_with(system_has_liquid_glass, true).name(),
        })),
        "lampShapes": by_name(&SessionPhase::ALL, SessionPhase::name, |phase| {
            json!(match lamp_shape(phase) {
                LampShape::Disc => "disc",
                LampShape::Ring => "ring",
                LampShape::Pause => "pause",
            })
        }),
        // The phases whose lamp can stand for a state.
        "statePhases": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            json!(phases_of(attention).map(SessionPhase::name).collect::<Vec<_>>())
        }),
        "markCycle": MARK_CYCLE,
        "ranges": {
            "opacity": range(&OPACITY_RANGE),
            "cycle": range(&ANIMATION_CYCLE_RANGE),
            "haloCycle": range(&HALO_CYCLE_RANGE),
            "swayDegrees": range(&SWAY_DEGREES_RANGE),
            "swayCycle": range(&SWAY_CYCLE_RANGE),
            "swellSeconds": range(&SWELL_SECONDS_RANGE),
            "swellScale": range(&SWELL_SCALE_RANGE),
            "haloRadius": range(&HALO_RADIUS_RANGE),
            "fraction": range(&FRACTION_RANGE),
        },
        "timing": {
            "widget": fields(&WidgetTiming::fields()),
            "menuBar": fields(&MenuBarTiming::fields()),
            "dot": fields(&DotTiming::fields()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::query;
    use crate::theme::Theme;

    fn ask(question: &Value) -> Option<Value> {
        let answer = query(question.to_string().as_bytes())?;
        serde_json::from_slice::<Value>(&answer)
            .ok()
            .map(|answer| answer["result"].clone())
    }

    fn look(changes: &Value) -> Value {
        let mut look = json!({
            "background": "#006996", "material": "glass", "opacity": 0.82,
            "lamps": { "idle": { "color": "#98989D", "motion": "steady", "fadeTo": "#FFFFFF", "cycle": 2.8 } },
            "attention": { "working": "#0A85FF" }, "attentionLamps": {},
            "attentionMotion": { "working": { "motion": "dim", "fadeTo": "#FFFFFF", "cycle": 1.4 } },
            "colors": {}, "menu": { "colors": "state", "motion": "none" }, "sphere": {},
        });
        if let (Some(look), Some(changes)) = (look.as_object_mut(), changes.as_object()) {
            look.extend(changes.clone());
        }
        look
    }

    #[test]
    fn a_look_answers_everything_it_decides_at_once() {
        let answer =
            ask(&json!({ "op": "lookDecisions", "look": look(&json!({})) })).unwrap_or_default();
        assert_eq!(answer["accents"]["working"], "#0A85FF");
        assert_eq!(answer["marks"]["working"]["motion"], "dim");
        assert_eq!(answer["sources"]["working"], "own");
        assert_eq!(
            answer["menuMotion"],
            Theme::standard().dark.menu_motion().name()
        );
    }

    #[test]
    fn a_state_following_most_sessions_answers_for_the_counts_given() {
        let following = look(&json!({ "attentionLamps": { "working": "mostSessions" },
            "lamps": {
                "planning": { "color": "#111111", "motion": "steady", "fadeTo": "#FFFFFF", "cycle": 2 },
                "executing": { "color": "#222222", "motion": "steady", "fadeTo": "#FFFFFF", "cycle": 2 },
            } }));
        let accent = |phases: Value| {
            ask(&json!({ "op": "lookDecisions", "look": following, "phases": phases }))
                .unwrap_or_default()["accents"]["working"]
                .clone()
        };
        assert_eq!(accent(json!({ "planning": 3, "executing": 1 })), "#111111");
        assert_eq!(accent(json!({ "planning": 1, "executing": 3 })), "#222222");
        assert_eq!(
            ask(&json!({ "op": "lookDecisions", "look": following, "phases": { "flying": 1 } })),
            None
        );
    }

    #[test]
    fn a_look_the_core_cannot_read_has_no_answer() {
        assert_eq!(
            ask(&json!({ "op": "lookDecisions", "look": { "opacity": "high" } })),
            None
        );
    }

    fn rule(rule: &Value) -> Option<Value> {
        ask(&json!({ "op": "themeRule", "rule": rule }))
    }

    fn edited(change: &Value) -> Option<Value> {
        rule(&json!({ "rule": "edit", "look": look(&json!({})), "change": change }))
    }

    #[test]
    fn a_change_answers_the_look_to_keep() {
        let role = json!({ "kind": "role", "role": "ink", "colour": "#11223344" });
        assert_eq!(edited(&role).unwrap()["colors"]["ink"], "#11223344");
        let own = json!({ "kind": "ownAccent", "attention": "done", "colour": "#abcdef" });
        assert_eq!(edited(&own).unwrap()["attention"]["done"], "#ABCDEF");
        let opacity = json!({ "kind": "opacity", "value": 0 });
        assert_eq!(edited(&opacity).unwrap()["opacity"], 0.05);
        let lamp = json!({ "kind": "lamp", "phase": "idle", "color": "#010203", "motion": "dim",
            "fadeTo": "#040506", "cycle": 99 });
        assert_eq!(
            edited(&lamp).unwrap()["lamps"]["idle"],
            json!({ "color": "#010203", "motion": "dim", "fadeTo": "#040506", "cycle": 10 })
        );
        let mark = json!({ "kind": "markMotion", "attention": "quiet", "motion": "gradient",
            "fadeTo": "#0a0b0c", "cycle": 2 });
        assert_eq!(
            edited(&mark).unwrap()["attentionMotion"]["quiet"],
            json!({ "motion": "gradient", "fadeTo": "#0A0B0C", "cycle": 2 })
        );
        let background = json!({ "kind": "background", "colour": "#aabbccdd" });
        assert_eq!(edited(&background).unwrap()["background"], "#AABBCC");
        let material = json!({ "kind": "material", "value": "solid" });
        assert_eq!(edited(&material).unwrap()["material"], "solid");
        let restored = edited(&json!({ "kind": "restoreLamps" })).unwrap();
        assert_eq!(restored["lamps"]["planning"]["color"], "#00EEEC");
        let motion = json!({ "kind": "menuMotion", "value": "lamp" });
        assert_eq!(edited(&motion).unwrap()["menu"]["motion"], "lamp");
        let colours = json!({ "kind": "menuColors", "value": "lamp" });
        assert_eq!(edited(&colours).unwrap()["menu"]["colors"], "lamp");
    }

    #[test]
    fn a_state_takes_a_lamp_of_its_own_or_none() {
        let source = |attention: &str, source: &str| {
            edited(&json!({ "kind": "source", "attention": attention, "source": source })).unwrap()
                ["attentionLamps"]
                .clone()
        };
        assert_eq!(
            source("working", "planning"),
            json!({ "working": "planning" })
        );
        assert_eq!(source("working", "idle"), json!({}));
        assert_eq!(
            source("done", "mostSessions"),
            json!({ "done": "mostSessions" })
        );
        assert_eq!(source("done", "own"), json!({}));
        let all = edited(&json!({ "kind": "followsLamps", "on": true })).unwrap();
        assert_eq!(all["attentionLamps"].as_object().unwrap().len(), 4);
        assert_eq!(all["menu"]["colors"], "lamp");
        assert_eq!(
            edited(&json!({ "kind": "source", "attention": "working", "source": "flying" })),
            None
        );
    }

    #[test]
    fn a_timing_is_held_to_its_ranges_and_the_beacon_to_its_corners() {
        let timing = json!({ "widget": { "glassTint": 7 }, "dot": { "corner": "bottom" } });
        let answer = rule(&json!({ "rule": "timing", "timing": timing })).unwrap();
        assert_eq!(answer["widget"]["glassTint"], 1.0);
        assert_eq!(answer["widget"]["highlightSeconds"], 5.0);
        assert_eq!(answer["dot"]["corner"], "topRight");
    }

    #[test]
    fn text_is_drawn_for_the_background_or_for_the_desktop_behind_glass() {
        let on = |material: &str, dark: bool| {
            rule(
                &json!({ "rule": "textBackground", "look": look(&json!({})), "dark": dark,
                "drawnMaterial": material }),
            )
            .unwrap()
        };
        assert_eq!(
            on("solid", true),
            json!({ "colour": "#006996", "darkText": false })
        );
        assert_eq!(
            on("glass", true),
            json!({ "colour": "#2C3036", "darkText": false })
        );
        assert_eq!(
            on("glass", false),
            json!({ "colour": "#F1F5FB", "darkText": true })
        );
        let of = |colour: &str| {
            let look = look(&json!({ "background": colour }));
            ask(&json!({ "op": "lookDecisions", "look": look })).unwrap()["background"].clone()
        };
        assert_eq!(
            of("#82828200"),
            json!({ "colour": "#828282", "darkText": false })
        );
        assert_eq!(
            of("#838383"),
            json!({ "colour": "#838383", "darkText": true })
        );
        assert_eq!(of("red"), json!({ "colour": "#006996", "darkText": false }));
        let decided = ask(&json!({ "op": "lookDecisions", "look": look(&json!({})) })).unwrap();
        assert_eq!(decided["background"]["colour"], "#006996");
        assert_eq!(decided["textOnLight"]["text"], "#222933");
        assert_eq!(decided["textOnDark"]["secondary"], "#FFFFFFAD");
    }

    #[test]
    fn the_icon_has_a_cell_for_each_state_shown() {
        let answer = rule(&json!({ "rule": "iconCells", "counts": [1, 2, 0, 3],
            "shown": ["quiet", "working"], "look": look(&json!({})),
            "timing": { "menuBar": { "dimOthers": 0.25 } } }))
        .unwrap();
        assert_eq!(answer[0]["attention"], "working");
        assert_eq!(answer[0]["count"], 2);
        assert_eq!(answer[0]["breathDepth"], 0.25);
        let depths = rule(&json!({ "rule": "breathDepths", "timing": {} })).unwrap();
        assert_eq!(depths["needsPerson"], 0.65);
        assert_eq!(depths["working"], 0.45);
        assert_eq!(answer[1]["attention"], "quiet");
        assert_eq!(answer[1]["fadeTo"], Value::Null);
    }

    #[test]
    fn the_constants_hold_the_built_in_theme_and_every_name() {
        let with = rule(&json!({ "rule": "constants", "systemHasLiquidGlass": true })).unwrap();
        let without = rule(&json!({ "rule": "constants", "systemHasLiquidGlass": false })).unwrap();
        assert_eq!(with["standard"]["name"], "Default");
        assert_eq!(with["materials"]["glass"]["drawn"], "glass");
        assert_eq!(without["materials"]["glass"]["drawn"], "frosted");
        assert_eq!(
            with["materials"]["glass"]["drawnReducingTransparency"],
            "solid"
        );
        assert_eq!(with["lampShapes"]["rateLimited"], "pause");
        assert_eq!(with["lampShapes"]["sessionClosed"], "ring");
        assert_eq!(with["statePhases"]["closed"], json!(["sessionClosed"]));
        assert_eq!(with["ranges"]["cycle"], json!([0.5, 10.0]));
        assert_eq!(with["timing"]["dot"][0]["key"], "ringDiameter");
        assert_eq!(
            with["roles"].as_object().unwrap().len(),
            ThemeRole::ALL.len()
        );
    }
}
