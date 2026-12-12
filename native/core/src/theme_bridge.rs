//! What a theme's look decides, for a shell that asks through the bridge (`theme_look`).
//!
//! A look is asked at every drawing — a lamp, a mark, a menu line, a role's colour — so the
//! bridge answers everything a look decides for one count of sessions by phase in one answer,
//! and the shell keeps it until the look or the counts change. The background, the text drawn
//! on it and the icon's cells stay with the shell for now (`docs/rust-core-themes.md`).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::session::{SessionAttention, SessionPhase};
use crate::theme::{LampStyle, Look, ThemeRole, read_theme, rgba_hex};
use crate::theme_look::{ColourSource, PhaseCounts};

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
    Some(json!({
        "lamps": by_name(&SessionPhase::ALL, SessionPhase::name, |phase| style(&look.lamp_style(phase))),
        "roles": by_name(&ThemeRole::ALL, ThemeRole::name, |role| colour(&look.color(role))),
        "ownAccents": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            colour(&look.own_accent(attention))
        }),
        "sources": by_name(&SessionAttention::ALL, SessionAttention::name, |attention| {
            json!(match look.colour_source(attention) {
                ColourSource::Own => "own",
                ColourSource::MostSessions => "mostSessions",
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
}
