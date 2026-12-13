//! The settings window as the Swift app asks for it over the bridge (ADR-0032): the words of its
//! pages, which never change and come back in one answer for the app to keep, and the footnote
//! under the Order page's made-up list. The rules are `settings_pages`', `settings_window`'s,
//! `theme_editor::corner_title`'s and `WaitingBeaconScope::title`'s; this module only spells them
//! for the app.
//!
//! A page travels under the name Swift's `SettingsPage` gives it. `settings_pages` keeps no
//! spelling of its own, because no file names a page; the names live here, beside the one
//! question that needs them.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::ordering::{SessionBlock, SessionOrder};
use crate::session::ActivityKind;
use crate::settings_pages::{self, SIDEBAR, SettingsPage};
use crate::settings_window::{
    activity_settings_name, block_explanation, block_title, order_explanation, order_title,
    part_appears_when, part_appears_when_briefly, part_settings_name, part_variant_titles,
};
use crate::theme_editor::corner_title;
use crate::widget_row::RowPart;
use crate::widget_settings::WaitingBeaconScope;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Every word of the window that does not depend on a setting's value.
    Words,
    /// The footnote under the made-up list for `order`, which plays one change every
    /// `stepSeconds`.
    #[serde(rename_all = "camelCase")]
    Caption { order: String, step_seconds: f64 },
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => words(),
        Rule::Caption {
            order,
            step_seconds,
        } => json!(settings_pages::order::caption(
            SessionOrder::named(&order)?,
            step_seconds
        )),
    })
}

/// Every page, in the order Swift's `SettingsPage` lists them, under its name there.
const PAGES: [(SettingsPage, &str); 15] = [
    (SettingsPage::Widget, "widget"),
    (SettingsPage::Rows, "rows"),
    (SettingsPage::Order, "order"),
    (SettingsPage::Appearance, "appearance"),
    (SettingsPage::Theme, "theme"),
    (SettingsPage::Timing, "timing"),
    (SettingsPage::Themes, "themes"),
    (SettingsPage::MenuBar, "menuBar"),
    (SettingsPage::WaitingBeacon, "waitingBeacon"),
    (SettingsPage::Resources, "resources"),
    (SettingsPage::General, "general"),
    (SettingsPage::Tooling, "tooling"),
    (SettingsPage::GitProtection, "gitProtection"),
    (SettingsPage::WorktreeDisk, "worktreeDisk"),
    (SettingsPage::Diagnostics, "diagnostics"),
];

/// A page's name on the bridge. A match, so a new page cannot be left without one.
const fn page_name(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Widget => "widget",
        SettingsPage::Rows => "rows",
        SettingsPage::Order => "order",
        SettingsPage::Appearance => "appearance",
        SettingsPage::Theme => "theme",
        SettingsPage::Timing => "timing",
        SettingsPage::Themes => "themes",
        SettingsPage::MenuBar => "menuBar",
        SettingsPage::WaitingBeacon => "waitingBeacon",
        SettingsPage::Resources => "resources",
        SettingsPage::General => "general",
        SettingsPage::Tooling => "tooling",
        SettingsPage::GitProtection => "gitProtection",
        SettingsPage::WorktreeDisk => "worktreeDisk",
        SettingsPage::Diagnostics => "diagnostics",
    }
}

/// A corner's side, as the theme editor's vocabulary keys its corners.
const fn side(on_the_right: bool) -> &'static str {
    if on_the_right { "right" } else { "left" }
}

fn words() -> Value {
    use settings_pages::rows;
    let pages: Vec<Value> = PAGES
        .iter()
        .map(|&(page, name)| {
            json!({ "name": name, "title": page.title(), "parent": page_name(page.parent()) })
        })
        .collect();
    let parts: Map<String, Value> = RowPart::ALL
        .into_iter()
        .map(|part| {
            (
                part.name().to_owned(),
                json!({
                    "settingsName": part_settings_name(part),
                    "appearsWhen": part_appears_when(part),
                    "appearsWhenBriefly": part_appears_when_briefly(part),
                    "help": rows::part_help(part),
                    "variantTitles": part_variant_titles(part),
                }),
            )
        })
        .collect();
    let kinds: Map<String, Value> = ActivityKind::ALL
        .into_iter()
        .map(|kind| (kind.name().to_owned(), json!(activity_settings_name(kind))))
        .collect();
    let orders: Map<String, Value> = SessionOrder::ALL
        .into_iter()
        .map(|order| {
            (
                order.name().to_owned(),
                json!({ "title": order_title(order), "explanation": order_explanation(order) }),
            )
        })
        .collect();
    let blocks: Map<String, Value> = SessionBlock::ALL
        .into_iter()
        .map(|block| {
            (
                block.name().to_owned(),
                json!({ "title": block_title(block), "explanation": block_explanation(block) }),
            )
        })
        .collect();
    let scopes: Map<String, Value> = WaitingBeaconScope::ALL
        .into_iter()
        .map(|scope| (scope.name().to_owned(), json!(scope.title())))
        .collect();
    let corners: Map<String, Value> = [false, true]
        .into_iter()
        .map(|right| (side(right).to_owned(), json!(corner_title(right))))
        .collect();
    let mut words = page_words();
    let Value::Object(map) = &mut words else {
        return words;
    };
    map.extend([
        ("pages".to_owned(), json!(pages)),
        ("sidebar".to_owned(), json!(SIDEBAR.map(page_name))),
        ("parts".to_owned(), json!(parts)),
        ("activityKinds".to_owned(), json!(kinds)),
        ("orders".to_owned(), json!(orders)),
        ("blocks".to_owned(), json!(blocks)),
        ("beaconScopes".to_owned(), json!(scopes)),
        ("corners".to_owned(), json!(corners)),
    ]);
    words
}

/// The words each page says beside its settings' own titles.
fn page_words() -> Value {
    use settings_pages::{general, order, rows, waiting_beacon, widget};
    json!({
        "general": {
            "showWidget": general::SHOW_WIDGET,
            "lockPosition": general::LOCK_POSITION,
            "lockPositionHelp": general::LOCK_POSITION_HELP,
            "lockSize": general::LOCK_SIZE,
            "lockSizeHelp": general::LOCK_SIZE_HELP,
            "resetPosition": general::RESET_POSITION,
            "resetSize": general::RESET_SIZE,
            "headlessRuns": general::HEADLESS_RUNS,
            "showHeadlessRuns": general::SHOW_HEADLESS_RUNS,
            "headlessRunsFootnote": general::HEADLESS_RUNS_FOOTNOTE,
            "closedSessions": general::CLOSED_SESSIONS,
            "transcripts": general::TRANSCRIPTS,
            "readTranscripts": general::READ_TRANSCRIPTS,
        },
        "rows": {
            "parts": rows::PARTS,
            "partsHint": rows::PARTS_HINT,
            "gap": rows::GAP,
            "shorten": rows::SHORTEN,
            "keepDismissColumn": rows::KEEP_DISMISS_COLUMN,
            "restoreDefaults": rows::RESTORE_DEFAULTS,
        },
        "order": {
            "orderBy": order::ORDER_BY,
            "blocks": order::BLOCKS,
            "blocksHint": order::BLOCKS_HINT,
            "blocksNote": order::BLOCKS_NOTE,
            "restoreDefaults": order::RESTORE_DEFAULTS,
        },
        "waitingBeacon": {
            "showWaitingBeacon": waiting_beacon::SHOW_WAITING_BEACON,
            "showIn": waiting_beacon::SHOW_IN,
            "footnote": waiting_beacon::FOOTNOTE,
            "sizeAndPosition": waiting_beacon::SIZE_AND_POSITION,
            "sizeHint": waiting_beacon::SIZE_HINT,
            "corner": waiting_beacon::CORNER,
        },
        "widget": { "sampleFootnote": widget::SAMPLE_FOOTNOTE },
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_page_has_one_name_and_the_list_agrees_with_it() {
        let names: BTreeSet<&str> = PAGES.iter().map(|&(_, name)| name).collect();
        assert_eq!(names.len(), PAGES.len());
        for (page, name) in PAGES {
            assert_eq!(page_name(page), name);
        }
        for page in SIDEBAR
            .into_iter()
            .chain(PAGES.map(|(page, _)| page.parent()))
        {
            assert!(PAGES.iter().any(|&(listed, _)| listed == page));
        }
    }

    #[test]
    fn the_words_name_every_value_of_each_kind() {
        let words = words();
        assert_eq!(words["pages"].as_array().map(Vec::len), Some(15));
        assert_eq!(words["sidebar"][0], "general");
        assert_eq!(
            words["pages"][1],
            json!({ "name": "rows", "title": "Rows", "parent": "widget" })
        );
        assert_eq!(
            words["parts"].as_object().map(Map::len),
            Some(RowPart::ALL.len())
        );
        assert_eq!(words["parts"]["resources"]["settingsName"], "Memory & CPU");
        assert_eq!(
            words["activityKinds"].as_object().map(Map::len),
            Some(ActivityKind::ALL.len())
        );
        assert_eq!(words["orders"]["arrival"]["title"], "Arrival");
        assert_eq!(words["blocks"]["closed"]["title"], "Closed");
        assert_eq!(words["beaconScopes"]["allModes"], "All modes");
        assert_eq!(words["corners"]["right"], "Top right");
    }

    #[test]
    fn the_caption_drops_the_fraction_and_refuses_an_unknown_order() {
        let caption = |order: &str, step: f64| {
            answer(Rule::Caption {
                order: order.to_owned(),
                step_seconds: step,
            })
        };
        assert_eq!(
            caption("attention", 2.9),
            Some(json!(
                "A made-up list, one change every 2 seconds. Rows hold their places while the pointer is over the widget."
            ))
        );
        assert_eq!(caption("sideways", 2.0), None);
    }
}
