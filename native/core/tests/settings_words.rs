//! The words of the settings window against what Swift printed: `Fixtures/Settings/pages.json`,
//! recorded on the Mac by `SettingsWordsFixtureTests` through Accessibility — each page's words
//! in the order a screen reader walks them, and what each pop-up shows for every choice.
//!
//! Only the words the core holds are checked here, each where Swift printed it. Which module
//! the rest of each page's words belong to is in `docs/rust-core-settings.md`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use agent_watch_core::ResourceFigure;
use agent_watch_core::menu::attention_name;
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::session::{ActivityKind, SessionAttention, SessionPhase};
use agent_watch_core::settings_pages::{
    SettingsPage, appearance, general, menu_bar, order, rows, waiting_beacon, widget,
};
use agent_watch_core::settings_window::{
    SAMPLE_SHOWN_AFTER, block_explanation, block_title, counter_kinds_title, listed_parts,
    order_explanation, order_title, part_note, part_settings_name, part_variant_titles,
    sample_pair, synced_listed_parts,
};
use agent_watch_core::theme::{DotTiming, ThemeMode, WidgetTiming};
use agent_watch_core::theme_editor::corner_title;
use agent_watch_core::widget_card::{
    monitoring_fault_summary, transcript_interval_title, transcript_reading_summary,
};
use agent_watch_core::widget_row::{ResourceStyle, RowLayout, RowLayoutChange, RowPart};
use agent_watch_core::widget_row_parts::{drawn_parts, resource_texts, row_counters};
use agent_watch_core::widget_settings::{
    ClosedSessionRetention, DEFAULT_MENU_SESSIONS_BEFORE_SCROLLING, MenuBarIconStyle,
    OFFERED_CLOSED_SESSION_RETENTIONS, OFFERED_TRANSCRIPT_POLL_INTERVALS, WaitingBeaconScope,
};
use agent_watch_core::widget_text::{
    activity_name, compact_elapsed, counter_text, row_part_text, widget_context_text,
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

/// The rest of the Appearance page as Swift says it on a fresh file: the headings and labels,
/// the theme in use, both links with what each says after its title, the note under the themes,
/// the three buttons, and every size on offer named in whole percents.
#[test]
fn the_appearance_page_says_its_themes_buttons_and_sizes() {
    let words = words("appearance", "a fresh file");
    for heading in [appearance::THEME, appearance::WIDGET] {
        assert!(
            with_role(&words, "heading").any(|word| word.label.as_deref() == Some(heading)),
            "{heading}"
        );
    }
    for said in [appearance::THEME, appearance::MODE, appearance::SIZE] {
        assert!(says(&words, said), "{said}");
    }
    assert!(says(
        &words,
        &agent_watch_core::theme_editor::themes_note(None, &[])
    ));
    let standard = agent_watch_core::theme::Theme::standard();
    for link in [
        widget::link_label(SettingsPage::Theme.title(), &standard.name),
        widget::link_label(SettingsPage::Themes.title(), "0"),
    ] {
        assert!(appears(&words, &link), "{link}");
    }
    let buttons: Vec<&str> = with_role(&words, "button")
        .filter_map(|word| word.label.as_deref())
        .filter(|label| !label.contains(", "))
        .collect();
    assert_eq!(
        buttons,
        [
            appearance::IMPORT,
            appearance::EXPORT,
            appearance::NEW_THEME
        ]
    );
    let shown: Vec<&str> = with_role(&words, "popUpButton")
        .filter_map(|word| word.value.as_deref())
        .collect();
    assert_eq!(
        shown,
        [
            standard.name.as_str(),
            appearance::scale_title(1.0).as_str()
        ]
    );
    assert_eq!(
        choices("appearance", "Size"),
        agent_watch_core::widget_settings::offered_scales()
            .into_iter()
            .map(appearance::scale_title)
            .collect::<Vec<_>>()
    );
}

/// The Appearance page's sample rows: one in each phase a person meets most, under ids of their
/// own, and only the finished one offers the ×.
#[test]
fn the_appearance_pages_samples_are_waiting_working_and_done() {
    let samples = agent_watch_core::settings_window::sample_phases();
    let shown: Vec<(&str, SessionPhase, bool)> = samples
        .iter()
        .map(|(session, dismissable)| (session.id(), session.phase, *dismissable))
        .collect();
    assert_eq!(
        shown,
        [
            ("theme:waitingForUser", SessionPhase::WaitingForUser, false),
            ("theme:executing", SessionPhase::Executing, false),
            ("theme:completed", SessionPhase::Completed, true),
        ]
    );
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
            assert!(rows::GAP.starts_with(&format!("{name} — ")));
            at += words[at..]
                .iter()
                .position(|word| word.value.as_deref() == Some(rows::GAP))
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
            Some(rows::part_help(part).as_str()),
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
    let shortened: Vec<&str> = rows::shortenable_parts(&every_part_giving_way)
        .into_iter()
        .map(part_settings_name)
        .collect();
    assert_eq!(choices("rows", rows::SHORTEN), shortened);
    let all: BTreeSet<ActivityKind> = ActivityKind::ALL.into_iter().collect();
    let one: BTreeSet<ActivityKind> = ActivityKind::ALL[..1].iter().copied().collect();
    let two: BTreeSet<ActivityKind> = ActivityKind::ALL[..2].iter().copied().collect();
    assert_eq!(
        choices("rows", "Counters"),
        [&all, &one, &two].map(counter_kinds_title)
    );
}

#[test]
fn the_rows_page_says_the_cores_words() {
    let words = words("rows", "a fresh file");
    assert!(
        with_role(&words, "heading").any(|word| word.label.as_deref() == Some(rows::PARTS)),
        "the heading"
    );
    for text in [
        rows::PARTS_HINT,
        rows::GAP,
        rows::SHORTEN,
        rows::KEEP_DISMISS_COLUMN,
    ] {
        assert!(appears(&words, text), "{text}");
    }
    assert!(
        with_role(&words, "button")
            .any(|word| word.label.as_deref() == Some(rows::RESTORE_DEFAULTS)),
        "the reset"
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
        let step = WidgetTiming::default().order_example_step;
        assert!(
            appears(&words, &order::caption(chosen, step)),
            "{state}: the caption"
        );
        for text in [order::BLOCKS_HINT, order::BLOCKS_NOTE] {
            assert!(appears(&words, text), "{state}: {text}");
        }
        for heading in [order::ORDER_BY, order::BLOCKS] {
            assert!(
                with_role(&words, "heading").any(|word| word.label.as_deref() == Some(heading)),
                "{state}: {heading}"
            );
        }
        assert!(
            with_role(&words, "button")
                .any(|word| word.label.as_deref() == Some(order::RESTORE_DEFAULTS)),
            "{state}: the reset"
        );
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

/// The Menu Bar page as Swift says it: its headings, switches and footnotes, the stepper's line,
/// and the links to Resources and Waiting Beacon with what each says after its title.
#[test]
fn the_menu_bar_page_says_its_groups_and_links() {
    for state in ["a fresh file", "resource monitoring on"] {
        let words = words("menuBar", state);
        for heading in [menu_bar::ICON, menu_bar::MENU, menu_bar::MENU_DETAILS] {
            assert!(
                with_role(&words, "heading").any(|word| word.label.as_deref() == Some(heading)),
                "{heading} in {state}"
            );
        }
        for said in [
            menu_bar::STYLE,
            menu_bar::ICON_FOOTNOTE,
            menu_bar::LIST_SESSIONS,
            menu_bar::ACCOUNT_LIMITS,
            menu_bar::AGENT_RESOURCES,
            menu_bar::MACHINE_RESOURCES,
            menu_bar::MENU_FOOTNOTE.join(" ").as_str(),
            menu_bar::sessions_before_scrolling(DEFAULT_MENU_SESSIONS_BEFORE_SCROLLING).as_str(),
        ] {
            assert!(says(&words, said), "{said} in {state}");
        }
        // Each counted state twice, in the core's order: once for the icon, once for the menu.
        let names: Vec<&str> = with_role(&words, "staticText")
            .filter_map(|word| word.value.as_deref())
            .filter(|value| {
                SessionAttention::COUNTED
                    .iter()
                    .any(|attention| attention_name(*attention) == *value)
            })
            .collect();
        let once = SessionAttention::COUNTED.map(attention_name);
        assert_eq!(names, [once, once].concat(), "{state}");
        let styles: Vec<&str> = with_role(&words, "radioButton")
            .filter_map(|word| word.label.as_deref())
            .collect();
        assert_eq!(
            styles,
            MenuBarIconStyle::ALL.map(MenuBarIconStyle::title),
            "{state}"
        );
        let beacon =
            widget::link_label(SettingsPage::WaitingBeacon.title(), menu_bar::BEACON_DETAIL);
        assert!(appears(&words, &beacon), "{beacon} in {state}");
    }
    // The link to Resources stands only while resources are not watched.
    let resources = widget::link_label(SettingsPage::Resources.title(), menu_bar::RESOURCES_DETAIL);
    assert!(appears(&words("menuBar", "a fresh file"), &resources));
    assert!(!appears(
        &words("menuBar", "resource monitoring on"),
        &resources
    ));
}

/// The icon's last state cannot be switched off, as Swift greys its switch; with more than one
/// shown, every switch turns.
#[test]
fn the_last_state_the_icon_shows_stays() {
    use menu_bar::last_icon_state;
    let all = SessionAttention::COUNTED;
    assert!(
        all.iter()
            .all(|attention| !last_icon_state(&all, *attention))
    );
    let one = [SessionAttention::Working];
    assert!(last_icon_state(&one, SessionAttention::Working));
    assert!(!last_icon_state(&one, SessionAttention::Done));
    assert!(!last_icon_state(&[], SessionAttention::Working));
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
    for said in [
        waiting_beacon::SHOW_WAITING_BEACON,
        waiting_beacon::SHOW_IN,
        waiting_beacon::FOOTNOTE,
        waiting_beacon::SIZE_HINT,
        waiting_beacon::CORNER,
    ] {
        assert!(says(&words, said), "{said}");
    }
    assert!(
        with_role(&words, "heading")
            .any(|word| word.label.as_deref() == Some(waiting_beacon::SIZE_AND_POSITION))
    );
    assert_eq!(
        choices("waitingBeacon", "Show in"),
        WaitingBeaconScope::ALL.map(|scope| scope.title().to_owned())
    );
    assert_eq!(
        choices("waitingBeacon", "Corner"),
        [false, true].map(|right| corner_title(right).to_owned())
    );
    // A fresh file: the beacon off, full screen only, the standard theme's top right corner.
    let shown: Vec<&str> = with_role(&words, "popUpButton")
        .filter_map(|word| word.value.as_deref())
        .collect();
    assert_eq!(
        shown,
        [
            WaitingBeaconScope::FullScreenOnly.title(),
            corner_title(true)
        ]
    );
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
/// The figure Swift's sample rows read in their memory part (`SampleRowsPreview.sampleFigure`):
/// a session about the size of a Claude Code agent with one MCP server.
const SAMPLE_FIGURE: ResourceFigure = ResourceFigure {
    footprint: 612 << 20,
    cpu_load: Some(0.4),
};

/// The template and the memory column of each state Swift recorded the sample rows in.
fn sample_layout(state: &str) -> (RowLayout, bool) {
    let standard = RowLayout::standard();
    match state {
        "a fresh file"
        | "ordered by attention"
        | "ordered by recentActivity"
        | "ordered by blocks" => (standard, false),
        "one part" => (RowLayout::new(&[RowPart::Name]), false),
        "resource monitoring on, its part shown" => {
            let parts = standard
                .parts()
                .iter()
                .copied()
                .chain([RowPart::Resources])
                .collect();
            let change = RowLayoutChange {
                parts: Some(parts),
                ..RowLayoutChange::default()
            };
            (standard.changing(change), true)
        }
        other => panic!("{other} has no sample layout here"),
    }
}

/// One sample row as Swift recorded it, beside the core's sample session it shows.
struct RecordedSample {
    page: String,
    state: String,
    layout: RowLayout,
    shows_resources: bool,
    session: SessionSnapshot,
    offers_dismissal: bool,
    row: Value,
}

/// Every recorded sample row, two to a state: the session at work and finished.
fn recorded_samples() -> Vec<RecordedSample> {
    let fixture = fixture();
    let samples = fixture["samples"].as_array().expect("samples");
    assert!(!samples.is_empty());
    let mut recorded = Vec::new();
    for shown in samples {
        let page = shown["page"].as_str().expect("a page").to_owned();
        let state = shown["state"].as_str().expect("a state").to_owned();
        let (layout, shows_resources) = sample_layout(&state);
        let rows = shown["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{page} {state}");
        for ((session, offers_dismissal), row) in sample_pair().into_iter().zip(rows) {
            recorded.push(RecordedSample {
                page: page.clone(),
                state: state.clone(),
                layout: layout.clone(),
                shows_resources,
                session,
                offers_dismissal,
                row: row.clone(),
            });
        }
    }
    recorded
}

#[test]
fn the_sample_rows_draw_the_parts_swift_drew() {
    for sample in recorded_samples() {
        let drawn: Vec<&str> = drawn_parts(&sample.session, &sample.layout, sample.shows_resources)
            .into_iter()
            .map(RowPart::name)
            .collect();
        let swift: Vec<&str> = sample.row["parts"]
            .as_array()
            .expect("parts")
            .iter()
            .map(|part| part.as_str().expect("a part"))
            .collect();
        assert_eq!(drawn, swift, "{} {}", sample.page, sample.state);
        assert_eq!(
            sample.row["label"],
            sample.session.title.as_deref().expect("a title")
        );
    }
}

/// The words a sample row shows, part by part as the core gives them, left to right.
///
/// Four are Swift's own: what the context and memory symbols are called, the `×` of a button
/// with a bezel, and the made-up memory figure (`SAMPLE_FIGURE`), which Swift formats with its
/// own copy of `resource_texts`.
fn sample_words(sample: &RecordedSample) -> Vec<String> {
    let (session, layout) = (&sample.session, &sample.layout);
    let mut words = Vec::new();
    for part in drawn_parts(session, layout, sample.shows_resources) {
        match part {
            RowPart::Timer => words.push(compact_elapsed(SAMPLE_SHOWN_AFTER.as_secs_f64())),
            RowPart::Fault => words.extend(
                session
                    .monitoring_fault
                    .map(|fault| monitoring_fault_summary(fault).to_owned()),
            ),
            RowPart::Counters => {
                for (kind, count) in row_counters(session, layout) {
                    // The symbol is named for one of its kind, whatever the count: Swift
                    // makes it from the kind alone (`ActivityIcon.image(for:)`).
                    words.push(activity_name(kind, 1));
                    words.extend(counter_text(kind, count));
                }
            }
            RowPart::Context => {
                words.push("Context window".to_owned());
                words.extend(widget_context_text(session, layout.context_style()));
            }
            RowPart::Resources => {
                // The only style recorded: a processor or both would draw other symbols.
                assert_eq!(layout.resource_style(), ResourceStyle::Memory);
                words.push("Memory".to_owned());
                words.extend(resource_texts(layout.resource_style(), Some(SAMPLE_FIGURE)));
            }
            RowPart::Name
            | RowPart::Project
            | RowPart::Branch
            | RowPart::Model
            | RowPart::Host
            | RowPart::Thread => words.extend(row_part_text(part, session, layout)),
            RowPart::Lamp | RowPart::Agent | RowPart::Gap => {}
        }
    }
    if sample.offers_dismissal {
        words.push("×".to_owned());
    }
    words
}

#[test]
fn the_sample_rows_say_the_cores_words() {
    for sample in recorded_samples() {
        let swift: Vec<&str> = sample.row["words"]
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
            sample_words(&sample),
            swift,
            "{} {}",
            sample.page,
            sample.state
        );
    }
}
