//! Themes against what the Swift app read and decided: `Fixtures/Themes`, recorded by
//! `ThemeFixtureTests` on macOS 27.2 before the theme rules move to the core (step 3.4 of the
//! Windows plan). Each file Swift read is read here too, and each look is asked what Swift asked
//! it; the answers are compared as the colours Swift draws (`#RRGGBB`, `AA` after when not
//! opaque) and as numbers.
//!
//! Where the two differ on purpose, the difference is listed by case and place in `KNOWN`, with
//! why; any other difference fails.

use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_watch_core::theme::{
    LampStyle, Look, Theme, ThemeRefusal, ThemeRole, Timing, read_theme, rgba_hex, theme_file,
};
use agent_watch_core::theme_look::{ColourSource, PhaseCounts, icon_cells, wants_dark_text};
use agent_watch_core::theme_store::ThemeShelf;
use agent_watch_core::{SessionAttention, SessionAttentionCounts, SessionPhase};
use serde_json::{Value, json};

/// The differences between Swift and the core this fixture shows, each with why it stays: the
/// test (`files`, `text`, `folders`), the case, the place — `*` stands for one step of it, a last
/// `**` for everything below — what Swift said there, when only that answer is the known one, and
/// why. Each one has to turn up, or it is no longer a difference.
const KNOWN: &[(&str, &str, &str, Option<&str>, &str)] = &[
    (
        "files",
        "*",
        "*.ownAccents.closed",
        Some(GREY),
        "Swift's look has no colour for a closed session and answers grey; the core answers the \
         built-in quiet colour. Both draw a closed state in the theme's quiet colour \
         (SessionAttention.accent, attention_accent)",
    ),
    (
        "files",
        "*",
        "*.samples.*.accents.closed",
        Some(GREY),
        "as ownAccents.closed",
    ),
    (
        "files",
        "*",
        "*.samples.*.menuMarks.sessionClosed.color",
        Some(GREY),
        "as ownAccents.closed; the menu never lists a closed session (ADR-0002)",
    ),
    (
        "files",
        "signed-digits",
        "dark.**",
        None,
        "Swift reads `#-FFFFF` through Int(_:radix:), which takes the sign, and draws the bits of a \
         negative number; the core reads only hexadecimal digits",
    ),
    ("text", "text", "#-FFFFF.drawn", None, "as signed-digits"),
];

/// `NSColor.gray`, what Swift's look answers for a state it has no colour for, as JSON.
const GREY: &str = "\"#808080\"";

/// Whether `place` is what `pattern` describes.
fn matches(pattern: &str, place: &str) -> bool {
    let pattern: Vec<_> = pattern.split('.').collect();
    let place: Vec<_> = place.split('.').collect();
    let (steps, below) = match pattern.split_last() {
        Some((&"**", steps)) => (steps, true),
        _ => (&pattern[..], false),
    };
    (if below {
        place.len() > steps.len()
    } else {
        place.len() == steps.len()
    }) && steps
        .iter()
        .zip(&place)
        .all(|(pattern, step)| *pattern == "*" || pattern == step)
}

/// Collects what differs, less the known differences, and says which known ones turned up.
struct Differences {
    test: &'static str,
    used: Vec<bool>,
    unexplained: Vec<String>,
}

impl Differences {
    fn new(test: &'static str) -> Self {
        Self {
            test,
            used: vec![false; KNOWN.len()],
            unexplained: Vec::new(),
        }
    }

    /// The places of `case` where `actual` differs from `expected`.
    fn compare(&mut self, case: &str, at: &str, expected: &Value, actual: &Value) {
        let mut found = Vec::new();
        differences(at, expected, actual, &mut found);
        for (place, swift, line) in found {
            let known = KNOWN
                .iter()
                .position(|(test, known_case, pattern, said, _)| {
                    *test == self.test
                        && (*known_case == "*" || *known_case == case)
                        && matches(pattern, &place)
                        && said.is_none_or(|said| said == swift)
                });
            match known {
                Some(index) => self.used[index] = true,
                None => self.unexplained.push(format!("{case}: {line}")),
            }
        }
    }

    fn check(self) {
        assert!(
            self.unexplained.is_empty(),
            "{}",
            self.unexplained.join("\n")
        );
        for (index, (test, case, place, _, why)) in KNOWN.iter().enumerate() {
            assert!(
                *test != self.test || self.used[index],
                "{case} {place} no longer differs ({why}): take it off the list"
            );
        }
    }
}

fn recorded(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/Themes")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).expect("JSON")
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a text: {value:?}"))
}

/// How Swift draws a colour the core decided: every colour a look decides is one.
fn drawn(spelling: &str) -> String {
    rgba_hex(spelling).unwrap_or_else(|| format!("not a colour: {spelling}"))
}

/// Every place `actual` differs from `expected`, numbers compared as numbers.
fn differences(
    at: &str,
    expected: &Value,
    actual: &Value,
    found: &mut Vec<(String, String, String)>,
) {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => {
            for key in expected
                .keys()
                .chain(actual.keys().filter(|key| !expected.contains_key(*key)))
            {
                let place = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                differences(
                    &place,
                    expected.get(key).unwrap_or(&Value::Null),
                    actual.get(key).unwrap_or(&Value::Null),
                    found,
                );
            }
        }
        (Value::Array(expected), Value::Array(actual)) if expected.len() == actual.len() => {
            for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
                differences(&format!("{at}.{index}"), expected, actual, found);
            }
        }
        (Value::Number(expected), Value::Number(actual))
            if expected.as_f64() == actual.as_f64() => {}
        _ if expected == actual => {}
        _ => found.push((
            at.to_owned(),
            expected.to_string(),
            format!("{at}: Swift {expected}, core {actual}"),
        )),
    }
}

// MARK: - What the core read, in Swift's form

fn theme_json(theme: &Theme) -> Value {
    json!({
        "name": theme.name,
        "light": look_json(&theme.light),
        "dark": look_json(&theme.dark),
        "timing": timing_json(&theme.timing),
    })
}

fn look_json(look: &Look) -> Value {
    let sphere = &look.sphere;
    json!({
        "background": look.background,
        "material": look.material,
        "opacity": look.opacity,
        "lamps": look.lamps.iter().map(|(phase, lamp)| (phase.clone(), json!({
            "color": lamp.color, "motion": lamp.motion, "fadeTo": lamp.fade_to, "cycle": lamp.cycle,
        }))).collect::<serde_json::Map<_, _>>(),
        "attention": look.attention,
        "attentionLamps": look.attention_lamps,
        "attentionMotion": look.attention_motion.iter().map(|(attention, motion)| (attention.clone(), json!({
            "motion": motion.motion, "fadeTo": motion.fade_to, "cycle": motion.cycle,
        }))).collect::<serde_json::Map<_, _>>(),
        "colors": look.colors,
        "menu": { "colors": look.menu.colors, "motion": look.menu.motion },
        "sphere": {
            "halo": sphere.halo, "haloBreathes": sphere.halo_breathes, "haloCycle": sphere.halo_cycle,
            "sway": sphere.sway, "swayDegrees": sphere.sway_degrees, "swayCycle": sphere.sway_cycle,
            "swell": sphere.swell, "swellSeconds": sphere.swell_seconds, "swellScale": sphere.swell_scale,
            "haloRadius": sphere.halo_radius, "haloOpacity": sphere.halo_opacity,
            "haloBreathLow": sphere.halo_breath_low, "haloBreathHigh": sphere.halo_breath_high,
        },
    })
}

fn timing_json(timing: &Timing) -> Value {
    fn group<G>(
        group: &G,
        fields: Vec<agent_watch_core::theme::TimingField<G>>,
    ) -> serde_json::Map<String, Value> {
        fields
            .into_iter()
            .map(|field| (field.key.to_owned(), json!((field.get)(group))))
            .collect()
    }
    let mut dot = group(&timing.dot, agent_watch_core::theme::DotTiming::fields());
    dot.insert("corner".to_owned(), json!(timing.dot.corner));
    json!({
        "widget": group(&timing.widget, agent_watch_core::theme::WidgetTiming::fields()),
        "menuBar": group(&timing.menu_bar, agent_watch_core::theme::MenuBarTiming::fields()),
        "dot": dot,
    })
}

fn refusal_json(refusal: &ThemeRefusal) -> Value {
    match refusal {
        ThemeRefusal::NotJson => json!({ "kind": "notJson", "at": "" }),
        ThemeRefusal::Missing { at } => json!({ "kind": "missing", "at": at }),
        ThemeRefusal::WrongKind { at } => json!({ "kind": "wrongKind", "at": at }),
    }
}

// MARK: - What a look decides, in Swift's form

fn style_json(style: &LampStyle) -> Value {
    json!({
        "color": drawn(&style.color), "motion": style.motion.name(),
        "fadeTo": drawn(&style.fade_to), "cycle": style.cycle,
    })
}

/// The counts of sessions by phase Swift asked a look about. Swift asked about more than none
/// only when a state's colour follows where most of its sessions are, so a core whose colours
/// wrongly followed the phases of any other look would go unseen here; `theme_look`'s own tests
/// cover that.
fn phases_of_sample(sample: &Value) -> PhaseCounts {
    sample["phases"]
        .as_object()
        .map(|phases| {
            phases
                .iter()
                .map(|(phase, count)| {
                    (
                        SessionPhase::named(phase).unwrap_or_else(|| panic!("no phase {phase}")),
                        usize::try_from(count.as_u64().unwrap_or_default()).unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn decisions_json(look: &Look, dark: bool, timing: &Timing, recorded: &Value) -> Value {
    let background = look.widget_background();
    let text_background = look.text_background(dark, true);
    let text = look.text_colours(&text_background, &timing.widget);
    let samples = recorded["samples"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let counts = SessionAttentionCounts {
        needs_person: 1,
        working: 2,
        done: 0,
        quiet: 3,
    };
    json!({
        "lamps": SessionPhase::ALL.iter().map(|phase| (phase.name().to_owned(), style_json(&look.lamp_style(*phase))))
            .collect::<serde_json::Map<_, _>>(),
        "roles": ThemeRole::ALL.iter().map(|role| (role.name().to_owned(), json!(drawn(&look.color(*role)))))
            .collect::<serde_json::Map<_, _>>(),
        "ownAccents": SessionAttention::ALL.iter()
            .map(|attention| (attention.name().to_owned(), json!(drawn(&look.own_accent(*attention)))))
            .collect::<serde_json::Map<_, _>>(),
        "sources": SessionAttention::ALL.iter().map(|attention| (attention.name().to_owned(), json!(
            match look.colour_source(*attention) {
                ColourSource::Own => "own",
                ColourSource::MostSessions => "mostSessions",
                ColourSource::Lamp(phase) => phase.name(),
            }))).collect::<serde_json::Map<_, _>>(),
        "followsLamps": look.follows_lamps(),
        "dependsOnSessionPhases": look.depends_on_session_phases(),
        "background": drawn(&background),
        "backgroundTakesDarkText": wants_dark_text(&background),
        "material": look.widget_material().name(),
        "opacity": look.widget_opacity(),
        "sphere": look_json(&Look { sphere: look.sphere_motion(), ..look.clone() })["sphere"],
        "textBackground": drawn(&text_background),
        "text": {
            "darkText": text.dark_text, "text": drawn(&text.text), "secondary": drawn(&text.secondary),
            "warning": drawn(&text.warning), "hoverWash": text.hover_wash,
        },
        "samples": samples.iter().enumerate().map(|(index, sample)| {
            let phases = phases_of_sample(sample);
            let mut answer = json!({
                "phases": sample["phases"],
                "accents": SessionAttention::ALL.iter()
                    .map(|attention| (attention.name().to_owned(), json!(drawn(&look.accent(*attention, &phases)))))
                    .collect::<serde_json::Map<_, _>>(),
                "marks": SessionAttention::COUNTED.iter()
                    .map(|attention| (attention.name().to_owned(), style_json(&look.mark_style(*attention, &phases))))
                    .collect::<serde_json::Map<_, _>>(),
                "cells": icon_cells(counts, &SessionAttention::COUNTED, look, &phases, &timing.menu_bar)
                    .iter().map(|cell| json!({
                        "attention": cell.attention.name(), "count": cell.count, "accent": drawn(&cell.accent),
                        "breathDepth": cell.breath_depth, "cycle": cell.cycle,
                        "fadeTo": cell.fade_to.as_deref().map(drawn),
                    })).collect::<Vec<_>>(),
            });
            if index < 2 {
                answer["menuMarks"] = SessionPhase::ALL.iter()
                    .map(|phase| (phase.name().to_owned(), style_json(&look.menu_mark_style(*phase, &phases))))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
            }
            answer
        }).collect::<Vec<_>>(),
    })
}

// MARK: - Theme files

#[test]
fn every_theme_file_reads_and_decides_as_in_swift() {
    let cases = recorded("files.json");
    let cases = cases.as_array().expect("cases");
    assert_eq!(cases.len(), 33);
    let mut found = Differences::new("files");
    for case in cases {
        let name = text(&case["name"]);
        match read_theme(text(&case["file"]).as_bytes()) {
            Ok(theme) => {
                found.compare(name, "read", &case["read"], &theme_json(&theme));
                let timing = theme.timing.clamped();
                found.compare(name, "timing", &case["timing"], &timing_json(&timing));
                for (mode, look, dark) in
                    [("light", &theme.light, false), ("dark", &theme.dark, true)]
                {
                    found.compare(
                        name,
                        mode,
                        &case[mode],
                        &decisions_json(look, dark, &timing, &case[mode]),
                    );
                }
            }
            Err(refusal) => {
                let mut expected = case["refused"].clone();
                if let Some(object) = expected.as_object_mut() {
                    object.remove("words");
                }
                found.compare(name, "refused", &expected, &refusal_json(&refusal));
            }
        }
    }
    found.check();
}

// MARK: - Text on a background

#[test]
fn text_on_every_background_is_as_in_swift() {
    let backgrounds = recorded("text.json");
    assert_eq!(backgrounds.as_array().map(Vec::len), Some(278));
    let mut found = Differences::new("text");
    for entry in backgrounds.as_array().expect("backgrounds") {
        let spelling = text(&entry["background"]);
        let look = Look {
            background: spelling.to_owned(),
            ..Theme::standard().dark
        };
        let background = look.widget_background();
        found.compare(
            "text",
            spelling,
            entry,
            &json!({
                "background": spelling, "drawn": drawn(&background), "darkText": wants_dark_text(&background),
            }),
        );
    }
    found.check();
}

// MARK: - Folders

#[test]
fn a_folder_offers_the_themes_swift_offered() {
    let folders = recorded("folders.json");
    assert_eq!(folders.as_array().map(Vec::len), Some(3));
    let mut found = Differences::new("folders");
    for folder in folders.as_array().expect("folders") {
        let name = text(&folder["name"]);
        let files: Vec<(String, String)> = folder["files"]
            .as_array()
            .expect("files")
            .iter()
            .map(|file| {
                (
                    text(&file["file"]).to_owned(),
                    text(&file["text"]).to_owned(),
                )
            })
            .collect();
        let shelf = ThemeShelf::load(
            files
                .iter()
                .map(|(file, text)| (file.as_str(), text.as_bytes())),
        );
        let file_of: BTreeMap<&str, &str> = shelf
            .custom_themes()
            .filter_map(|theme| Some((shelf.file(&theme.name)?, theme.name.as_str())))
            .collect();
        let mut expected = folder.clone();
        if let Some(object) = expected.as_object_mut() {
            object.remove("files");
            object.remove("name");
        }
        found.compare(
            name,
            "",
            &expected,
            &json!({
                "themes": shelf.themes().iter().map(|theme| theme.name.as_str()).collect::<Vec<_>>(),
                "fileOf": file_of,
                "problems": shelf.problems().iter().map(|(file, _)| file.as_str()).collect::<Vec<_>>(),
            }),
        );
    }
    found.check();
}

/// The custom theme `ThemeFixtureTests` reads before it writes `written-custom.json`: keys that
/// sort differently by bytes and by letters, a fraction one step above 1, the least number.
const CUSTOM_FOR_WRITING: &str = r##"
{"name": "Written", "dark": {"opacity": 0.1,
  "attention": {"Ab": "#000001", "ab": "#000002", "a10": "#000003", "a2": "#000004",
                "é": "#000005", "a": "#000006", "aa": "#000007", "Z": "#000008", "_": "#000009"},
  "sphere": {"swellScale": 1.0000000000000002, "haloOpacity": 5e-324}},
 "light": {"opacity": 1.0}}
"##;

/// A theme file written as Swift's `ThemeStore.encode` writes it, byte for byte.
#[test]
fn a_theme_is_written_as_swift_writes_it() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/Themes");
    let standard = std::fs::read(folder.join("written-standard.json")).expect("the fixture");
    assert_eq!(
        String::from_utf8(theme_file(&Theme::standard()).expect("written")).unwrap(),
        String::from_utf8(standard).unwrap()
    );
    let custom = read_theme(CUSTOM_FOR_WRITING.as_bytes()).expect("a theme");
    let written = std::fs::read(folder.join("written-custom.json")).expect("the fixture");
    assert_eq!(
        String::from_utf8(theme_file(&custom).expect("written")).unwrap(),
        String::from_utf8(written).unwrap()
    );
    // And read back, the same theme.
    let again = read_theme(&theme_file(&custom).unwrap()).expect("a theme");
    assert_eq!(again, custom);
}
