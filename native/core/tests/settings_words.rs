//! The words of the settings window against what Swift printed: `Fixtures/Settings/pages.json`,
//! recorded on the Mac by `SettingsWordsFixtureTests` through Accessibility — each page's words
//! in the order a screen reader walks them, and what each pop-up shows for every choice.
//!
//! Only the words the core holds are checked here, each where Swift printed it. Which module
//! the rest of each page's words belong to is in `docs/rust-core-settings.md`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use agent_watch_core::menu::attention_name;
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::session::{ActivityKind, SessionAttention};
use agent_watch_core::settings_pages::{SettingsPage, general, widget};
use agent_watch_core::settings_window::{
    SAMPLE_SHOWN_AFTER, block_explanation, block_title, counter_kinds_title, listed_parts,
    order_explanation, order_title, part_appears_when, part_note, part_settings_name,
    part_variant_titles, sample_pair, synced_listed_parts,
};
use agent_watch_core::theme::{DotTiming, ThemeMode};
use agent_watch_core::widget_card::{
    monitoring_fault_summary, transcript_interval_title, transcript_reading_summary,
};
use agent_watch_core::widget_row::{RowLayout, RowLayoutChange, RowPart};
use agent_watch_core::widget_row_parts::drawn_parts;
use agent_watch_core::widget_settings::{
    ClosedSessionRetention, MenuBarIconStyle, OFFERED_CLOSED_SESSION_RETENTIONS,
    OFFERED_TRANSCRIPT_POLL_INTERVALS,
};
use agent_watch_core::widget_text::{
    activity_counts, activity_name, compact_elapsed, counter_text, row_part_text,
    widget_context_text,
};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
struct Word {
    role: String,
    label: Option<String>,
    value: Option<String>,
    help: Option<String>,
}

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/Settings/pages.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).expect("JSON")
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The words of `page` in `state`, as Swift printed them.
fn words(page: &str, state: &str) -> Vec<Word> {
    let fixture = fixture();
    let shown = fixture["pages"]
        .as_array()
        .expect("pages")
        .iter()
        .find(|shown| shown["page"] == page && shown["state"] == state)
        .unwrap_or_else(|| panic!("{page} {state} was not recorded"));
    shown["words"]
        .as_array()
        .expect("words")
        .iter()
        .map(|word| Word {
            role: text(word, "role").expect("a role"),
            label: text(word, "label"),
            value: text(word, "value"),
            help: text(word, "help"),
        })
        .collect()
}

/// What the pop-up `control` on `page` showed for each of its choices.
fn choices(page: &str, control: &str) -> Vec<String> {
    let fixture = fixture();
    let choice = fixture["choices"]
        .as_array()
        .expect("choices")
        .iter()
        .find(|choice| choice["page"] == page && choice["control"] == control)
        .unwrap_or_else(|| panic!("{page} {control} was not recorded"));
    choice["shown"]
        .as_array()
        .expect("shown")
        .iter()
        .map(|shown| shown.as_str().expect("a word").to_owned())
        .collect()
}

fn with_role<'a>(words: &'a [Word], role: &'a str) -> impl Iterator<Item = &'a Word> {
    words.iter().filter(move |word| word.role == role)
}

fn says(words: &[Word], value: &str) -> bool {
    words
        .iter()
        .any(|word| word.value.as_deref() == Some(value))
}

/// Whether the page says `text` anywhere: as a word, a label or what the pointer reads.
fn appears(words: &[Word], text: &str) -> bool {
    words.iter().any(|word| {
        [&word.label, &word.value, &word.help]
            .into_iter()
            .any(|said| said.as_deref() == Some(text))
    })
}

#[test]
fn each_page_has_the_title_the_core_gives_it() {
    let fixture = fixture();
    for shown in fixture["pages"].as_array().expect("pages") {
        let page = match shown["page"].as_str().expect("a page") {
            "general" => SettingsPage::General,
            "menuBar" => SettingsPage::MenuBar,
            "waitingBeacon" => SettingsPage::WaitingBeacon,
            "widget" => SettingsPage::Widget,
            "rows" => SettingsPage::Rows,
            "order" => SettingsPage::Order,
            "appearance" => SettingsPage::Appearance,
            other => panic!("{other} has no page here"),
        };
        assert_eq!(shown["title"], page.title(), "{page:?}");
    }
}

#[test]
fn the_general_page_says_the_cores_words() {
    let words = words("general", "a fresh file");
    for text in [
        general::SHOW_WIDGET,
        general::LOCK_POSITION,
        general::LOCK_POSITION_HELP,
        general::LOCK_SIZE,
        general::LOCK_SIZE_HELP,
        general::RESET_POSITION,
        general::RESET_SIZE,
        general::HEADLESS_RUNS,
        general::SHOW_HEADLESS_RUNS,
        general::HEADLESS_RUNS_FOOTNOTE,
        general::CLOSED_SESSIONS,
        general::TRANSCRIPTS,
        general::READ_TRANSCRIPTS,
    ] {
        assert!(appears(&words, text), "{text}");
    }
}

#[test]
fn the_menu_bar_page_names_the_icon_styles_and_the_states() {
    let words = words("menuBar", "a fresh file");
    let styles: Vec<_> = with_role(&words, "radioButton")
        .map(|word| word.label.clone().expect("a label"))
        .collect();
    assert_eq!(
        styles,
        MenuBarIconStyle::ALL.map(|style| style.title().to_owned())
    );
    let names: Vec<&str> = SessionAttention::COUNTED.map(attention_name).to_vec();
    let states: Vec<&str> = with_role(&words, "staticText")
        .filter_map(|word| word.value.as_deref())
        .filter(|value| names.contains(value))
        .collect();
    assert_eq!(
        states,
        [names.clone(), names].concat(),
        "the icon's, then the menu's"
    );
}

#[test]
fn the_general_page_offers_the_retentions_and_intervals_and_says_what_is_read() {
    assert_eq!(
        choices("general", "Closed sessions"),
        OFFERED_CLOSED_SESSION_RETENTIONS.map(ClosedSessionRetention::title)
    );
    assert_eq!(
        choices("general", "Read transcripts"),
        OFFERED_TRANSCRIPT_POLL_INTERVALS.map(transcript_interval_title)
    );
    // Nothing works in a window with no sessions: the interval is read, but nothing is.
    assert!(says(
        &words("general", "a fresh file"),
        &transcript_reading_summary(Some(5.0), false, 0)
    ));
    assert!(says(
        &words("general", "transcripts not read"),
        &transcript_reading_summary(None, false, 0)
    ));
}

#[test]
fn the_appearance_page_names_the_modes() {
    let modes: Vec<_> = with_role(&words("appearance", "a fresh file"), "radioButton")
        .map(|word| word.label.clone().expect("a label"))
        .collect();
    assert_eq!(modes, ThemeMode::ALL.map(|mode| mode.title().to_owned()));
}

/// Each part in the order the list shows it: a switch named for it, what the pointer reads on
/// it, whether it is on, and the note beside it. The gap is a line of its own, with no switch,
/// in its place among them. The window opens on the fresh template's list and keeps its order
/// as the template changes.
fn check_parts(state: &str, layout: &RowLayout, watches_resources: bool) {
    let words = words("rows", state);
    let listed = synced_listed_parts(&listed_parts(&RowLayout::standard()), layout);
    let switches = with_role(&words, "checkBox")
        .filter(|word| word.label.is_some())
        .count();
    assert_eq!(
        switches,
        listed.len() - 1,
        "{state}: a switch for each part but the gap"
    );
    let mut at = 0;
    for part in listed {
        let name = part_settings_name(part);
        if part == RowPart::Gap {
            let gap = format!("{name} — ");
            at += words[at..]
                .iter()
                .position(|word| {
                    word.value
                        .as_deref()
                        .is_some_and(|value| value.starts_with(&gap))
                })
                .unwrap_or_else(|| panic!("{state}: the gap's line in its place"));
            continue;
        }
        at += words[at..]
            .iter()
            .position(|word| word.role == "checkBox" && word.label.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{state}: {name} in its place"));
        let switch = &words[at];
        assert_eq!(
            switch.help.as_deref(),
            Some(format!("{name}: {}", part_appears_when(part)).as_str()),
            "{state}: {name}"
        );
        assert_eq!(
            switch.value.as_deref(),
            Some(if layout.shows(part) { "1" } else { "0" }),
            "{state}: {name}"
        );
        assert_eq!(
            words[at + 1].value.as_deref(),
            Some(part_note(part, layout, watches_resources)),
            "{state}: the note beside {name}"
        );
    }
}

#[test]
fn the_rows_page_lists_each_part_with_its_name_and_notes() {
    check_parts("a fresh file", &RowLayout::standard(), false);
    // The last part cannot be switched off, and the note says why.
    check_parts("one part", &RowLayout::new(&[RowPart::Name]), false);
    let mut parts = RowLayout::standard().parts().to_vec();
    parts.push(RowPart::Resources);
    check_parts(
        "resource monitoring on, its part shown",
        &RowLayout::standard().changing(RowLayoutChange {
            parts: Some(parts),
            ..RowLayoutChange::default()
        }),
        true,
    );
}

#[test]
fn the_rows_page_offers_each_parts_variants_and_counts_the_kinds() {
    for part in RowPart::ALL {
        let titles = part_variant_titles(part);
        if !titles.is_empty() {
            assert_eq!(
                choices("rows", part_settings_name(part)),
                titles,
                "{part:?}"
            );
        }
    }
    let mut parts = RowLayout::standard().parts().to_vec();
    parts.extend([
        RowPart::Project,
        RowPart::Branch,
        RowPart::Model,
        RowPart::Thread,
    ]);
    let every_part_giving_way = RowLayout::standard().changing(RowLayoutChange {
        parts: Some(parts),
        ..RowLayoutChange::default()
    });
    let shortened: Vec<&str> = every_part_giving_way
        .parts()
        .iter()
        .filter(|part| part.can_give_way())
        .map(|part| part_settings_name(*part))
        .collect();
    assert_eq!(
        choices("rows", "When the widget is narrow, shorten"),
        shortened
    );
    let all: BTreeSet<ActivityKind> = ActivityKind::ALL.into_iter().collect();
    let one: BTreeSet<ActivityKind> = ActivityKind::ALL[..1].iter().copied().collect();
    let two: BTreeSet<ActivityKind> = ActivityKind::ALL[..2].iter().copied().collect();
    assert_eq!(
        choices("rows", "Counters"),
        [&all, &one, &two].map(counter_kinds_title)
    );
}

/// Each block in the list: its name, with its explanation on hover, then the explanation.
fn check_blocks(state: &str, words: &[Word], order: &[SessionBlock]) {
    let shown: Vec<(String, String)> = with_role(words, "staticText")
        .filter(|word| word.help.is_some())
        .map(|word| (word.value.clone().unwrap(), word.help.clone().unwrap()))
        .collect();
    let expected: Vec<(String, String)> = order
        .iter()
        .flat_map(|block| {
            let explanation = block_explanation(*block).to_owned();
            [
                (block_title(*block).to_owned(), explanation.clone()),
                (explanation.clone(), explanation),
            ]
        })
        .collect();
    assert_eq!(shown, expected, "{state}");
}

#[test]
fn the_order_page_names_each_order_and_block() {
    for chosen in SessionOrder::ALL {
        let state = format!("ordered by {}", chosen.name());
        let words = words("order", &state);
        let orders: Vec<(String, String)> = with_role(&words, "radioButton")
            .map(|word| {
                (
                    word.label.clone().expect("a label"),
                    word.value.clone().expect("a value"),
                )
            })
            .collect();
        let expected: Vec<(String, String)> = SessionOrder::ALL
            .map(|order| {
                (
                    format!(
                        "Order rows by, {}, {}",
                        order_title(order),
                        order_explanation(order)
                    ),
                    (if order == chosen { "1" } else { "0" }).to_owned(),
                )
            })
            .to_vec();
        assert_eq!(orders, expected, "{state}");
        check_blocks(&state, &words, &SessionBlock::DEFAULT_ORDER);
    }
    check_blocks(
        "blocks reversed",
        &words("order", "blocks reversed"),
        &[
            SessionBlock::Closed,
            SessionBlock::Broken,
            SessionBlock::Inactive,
            SessionBlock::Active,
        ],
    );
}

/// Each of the beacon's fields: its name, and its number in its unit with the name on hover.
#[test]
fn the_waiting_beacon_page_names_its_fields_in_their_units() {
    let words = words("waitingBeacon", "a fresh file");
    let standard = DotTiming::default();
    for field in DotTiming::fields() {
        assert!(says(&words, field.title), "{}", field.title);
        let number = field.unit.text((field.get)(&standard));
        assert!(
            with_role(&words, "staticText")
                .any(|word| word.value.as_deref() == Some(number.as_str())
                    && word.help.as_deref() == Some(field.title)),
            "{number} for {}",
            field.title
        );
    }
}

#[test]
fn the_widget_page_names_the_chosen_order() {
    for order in SessionOrder::ALL {
        let state = if order == SessionOrder::Arrival {
            "a fresh file".to_owned()
        } else {
            format!("ordered by {}", order.name())
        };
        let words = words("widget", &state);
        let link = format!("Order, {}", order_title(order));
        assert!(
            with_role(&words, "button").any(|word| word.label.as_deref() == Some(link.as_str())),
            "{state}: {link}"
        );
    }
}

#[test]
fn the_widget_page_says_the_cores_words() {
    let words = words("widget", "a fresh file");
    assert!(appears(&words, widget::SAMPLE_FOOTNOTE));
    let rows = widget::link_label(
        SettingsPage::Rows.title(),
        &widget::rows_detail(&RowLayout::standard()),
    );
    let order = widget::link_label(
        SettingsPage::Order.title(),
        order_title(SessionOrder::Arrival),
    );
    for link in [rows, order] {
        assert!(
            with_role(&words, "button").any(|word| word.label.as_deref() == Some(link.as_str())),
            "{link}"
        );
    }
}

/// The parts each recorded sample row draws: the core's sample session, drawn by the template of
/// the state it was recorded in, draws the same ones in the same order.
#[test]
fn the_sample_rows_draw_the_parts_swift_drew() {
    let standard = RowLayout::standard();
    let one_part = standard.changing(RowLayoutChange {
        parts: Some(vec![RowPart::Name, RowPart::Gap]),
        ..RowLayoutChange::default()
    });
    let with_resources = standard.changing(RowLayoutChange {
        parts: Some(
            standard
                .parts()
                .iter()
                .copied()
                .chain([RowPart::Resources])
                .collect(),
        ),
        ..RowLayoutChange::default()
    });
    let fixture = fixture();
    let samples = fixture["samples"].as_array().expect("samples");
    assert!(!samples.is_empty());
    for recorded in samples {
        let state = recorded["state"].as_str().expect("a state");
        let (layout, shows_resources) = match state {
            "one part" => (&one_part, false),
            "resource monitoring on, its part shown" => (&with_resources, true),
            _ => (&standard, false),
        };
        let rows = recorded["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{state}");
        for ((sample, _), row) in sample_pair().iter().zip(rows) {
            let drawn: Vec<&str> = drawn_parts(sample, layout, shows_resources)
                .into_iter()
                .map(RowPart::name)
                .collect();
            let swift: Vec<&str> = row["parts"]
                .as_array()
                .expect("parts")
                .iter()
                .map(|part| part.as_str().expect("a part"))
                .collect();
            assert_eq!(drawn, swift, "{} {state}", recorded["page"]);
            assert_eq!(row["label"], sample.title.as_deref().expect("a title"));
        }
    }
}

/// The words a sample row shows under `layout`, part by part as the core gives them, left to
/// right. Three are Swift's own so far: what the context and memory symbols are called, and the
/// made-up memory figure.
fn sample_words(
    sample: &agent_watch_core::session::SessionSnapshot,
    offers_dismissal: bool,
    layout: &RowLayout,
    shows_resources: bool,
) -> Vec<String> {
    let mut words = Vec::new();
    for part in drawn_parts(sample, layout, shows_resources) {
        match part {
            RowPart::Timer => words.push(compact_elapsed(SAMPLE_SHOWN_AFTER.as_secs_f64())),
            RowPart::Fault => words.extend(
                sample
                    .monitoring_fault
                    .map(|fault| monitoring_fault_summary(fault).to_owned()),
            ),
            RowPart::Counters => {
                for (kind, count) in activity_counts(sample) {
                    if layout.counter_kinds().contains(&kind) {
                        // The symbol is named for one of its kind, whatever the count.
                        words.push(activity_name(kind, 1));
                        words.extend(counter_text(kind, count));
                    }
                }
            }
            RowPart::Context => {
                words.push("Context window".to_owned());
                words.extend(widget_context_text(sample, layout.context_style()));
            }
            RowPart::Resources => words.extend(["Memory".to_owned(), "612 MB".to_owned()]),
            RowPart::Lamp | RowPart::Agent | RowPart::Gap => {}
            text => words.extend(row_part_text(text, sample, layout)),
        }
    }
    if offers_dismissal {
        words.push("×".to_owned());
    }
    words
}

#[test]
fn the_sample_rows_say_the_cores_words() {
    let standard = RowLayout::standard();
    let one_part = standard.changing(RowLayoutChange {
        parts: Some(vec![RowPart::Name, RowPart::Gap]),
        ..RowLayoutChange::default()
    });
    let with_resources = standard.changing(RowLayoutChange {
        parts: Some(
            standard
                .parts()
                .iter()
                .copied()
                .chain([RowPart::Resources])
                .collect(),
        ),
        ..RowLayoutChange::default()
    });
    for recorded in fixture()["samples"].as_array().expect("samples") {
        let state = recorded["state"].as_str().expect("a state");
        let (layout, shows_resources) = match state {
            "one part" => (&one_part, false),
            "resource monitoring on, its part shown" => (&with_resources, true),
            _ => (&standard, false),
        };
        let rows = recorded["rows"].as_array().expect("rows");
        for ((sample, offers_dismissal), row) in sample_pair().iter().zip(rows) {
            let swift: Vec<&str> = row["words"]
                .as_array()
                .expect("words")
                .iter()
                .map(|word| {
                    word["label"]
                        .as_str()
                        .or_else(|| word["value"].as_str())
                        .expect("a word")
                })
                .collect();
            assert_eq!(
                sample_words(sample, *offers_dismissal, layout, shows_resources),
                swift,
                "{} {state}",
                recorded["page"]
            );
        }
    }
}
