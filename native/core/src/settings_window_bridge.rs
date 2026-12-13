//! The settings window as the Swift app asks for it over the bridge (ADR-0032): the words of its
//! pages, which never change and come back in one answer for the app to keep, and the footnote
//! under the Order page's made-up list. The rules are `settings_pages`', `settings_window`'s,
//! `theme_editor::corner_title`'s and `WaitingBeaconScope::title`'s; this module only spells them
//! for the app.
//!
//! A page travels under the name Swift's `SettingsPage` gives it. `settings_pages` keeps no
//! spelling of its own, because no file names a page; the names live here, beside the one
//! question that needs them.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ordering::{SessionBlock, SessionOrder};
use crate::row_bridge::Template;
use crate::session::ActivityKind;
use crate::settings_pages::{self, SIDEBAR, SettingsHistory, SettingsPage};
use crate::settings_window::{
    activity_settings_name, block_explanation, block_title, choosing_variant, counter_kinds_title,
    counting, is_last_part, order_explanation, order_title, part_appears_when,
    part_appears_when_briefly, part_note, part_settings_name, part_variant_titles,
    parts_from_listed, parts_switching, synced_listed_parts, variant_index,
};
use crate::theme_editor::corner_title;
use crate::widget_row::RowLayout;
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
    /// What the Rows page decides for `template`: each part's switch, its note while resources
    /// are watched and while they are not, the chosen variants, the counter menu's title, the
    /// parts that may shorten, the Widget link's count.
    RowsPage { template: Template },
    /// The page's list kept, or read again from the row when the two disagree.
    SyncedList {
        template: Template,
        listed: Vec<String>,
    },
    /// The row's parts in the list's order, with `part` switched `on` when it is named.
    RowParts {
        template: Template,
        listed: Vec<String>,
        #[serde(default)]
        switching: Option<Switch>,
    },
    /// The template with `kind` counted or not.
    Counting {
        template: Template,
        kind: String,
        counted: bool,
    },
    /// The template with the `index`th variant of `part` chosen; below 0 is the first.
    ChoosingVariant {
        template: Template,
        part: String,
        index: i64,
    },
    /// Where the window goes: `go` to a page, or `back` or `forward` one step.
    History {
        history: History,
        step: String,
        #[serde(default)]
        to: Option<String>,
    },
}

#[derive(Deserialize)]
pub(crate) struct Switch {
    part: String,
    on: bool,
}

/// A window's history as the app keeps it, by page name; back and forward each nearest last.
#[derive(Deserialize, Serialize)]
pub(crate) struct History {
    page: String,
    back: Vec<String>,
    forward: Vec<String>,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => words(),
        Rule::RowsPage { template } => rows_page(&template.layout()?),
        Rule::SyncedList { template, listed } => names(&synced_listed_parts(
            &parts_named(&listed)?,
            &template.layout()?,
        )),
        Rule::RowParts {
            template,
            listed,
            switching,
        } => {
            let layout = template.layout()?;
            let listed = parts_named(&listed)?;
            names(&match switching {
                Some(Switch { part, on }) => {
                    parts_switching(&listed, &layout, RowPart::named(&part)?, on)
                }
                None => parts_from_listed(&listed, &layout),
            })
        }
        Rule::Counting {
            template,
            kind,
            counted,
        } => json!(Template::of(&counting(
            &template.layout()?,
            ActivityKind::named(&kind)?,
            counted
        ))),
        Rule::ChoosingVariant {
            template,
            part,
            index,
        } => json!(Template::of(&choosing_variant(
            &template.layout()?,
            usize::try_from(index.max(0)).unwrap_or(usize::MAX),
            RowPart::named(&part)?
        ))),
        Rule::History { history, step, to } => walked(&history, &step, to.as_deref())?,
        Rule::Caption {
            order,
            step_seconds,
        } => json!(settings_pages::order::caption(
            SessionOrder::named(&order)?,
            step_seconds
        )),
    })
}

fn parts_named(names: &[String]) -> Option<Vec<RowPart>> {
    names.iter().map(|name| RowPart::named(name)).collect()
}

fn names(parts: &[RowPart]) -> Value {
    json!(parts.iter().map(|part| part.name()).collect::<Vec<_>>())
}

fn rows_page(layout: &RowLayout) -> Value {
    let parts: Map<String, Value> = RowPart::ALL
        .into_iter()
        .map(|part| {
            (
                part.name().to_owned(),
                json!({
                    "isLast": is_last_part(part, layout),
                    "note": part_note(part, layout, true),
                    "noteUnwatched": part_note(part, layout, false),
                    "variantIndex": variant_index(part, layout),
                }),
            )
        })
        .collect();
    json!({
        "parts": parts,
        "counterKindsTitle": counter_kinds_title(layout.counter_kinds()),
        "shortenable": names(&settings_pages::rows::shortenable_parts(layout)),
        "rowsDetail": settings_pages::widget::rows_detail(layout),
    })
}

fn page_named(name: &str) -> Option<SettingsPage> {
    PAGES
        .iter()
        .find(|&&(_, listed)| listed == name)
        .map(|&(page, _)| page)
}

fn pages_named(names: &[String]) -> Option<Vec<SettingsPage>> {
    names.iter().map(|name| page_named(name)).collect()
}

/// The history after one step, by page name.
fn walked(history: &History, step: &str, to: Option<&str>) -> Option<Value> {
    let mut walked = SettingsHistory::resumed(
        page_named(&history.page)?,
        pages_named(&history.back)?,
        pages_named(&history.forward)?,
    );
    match step {
        "go" => walked.go(page_named(to?)?),
        "back" => walked.go_back(),
        "forward" => walked.go_forward(),
        _ => return None,
    }
    let spelled = |pages: &[SettingsPage]| {
        pages
            .iter()
            .map(|page| page_name(*page).to_owned())
            .collect()
    };
    serde_json::to_value(History {
        page: page_name(walked.page()).to_owned(),
        back: spelled(walked.back_pages()),
        forward: spelled(walked.forward_pages()),
    })
    .ok()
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

    fn template(layout: &RowLayout) -> Template {
        Template::of(layout)
    }

    #[test]
    fn the_rows_page_decides_for_the_template_it_is_sent() {
        let lone = RowLayout::new(&[RowPart::Name, RowPart::Gap]);
        let page = answer(Rule::RowsPage {
            template: template(&lone),
        })
        .unwrap_or_default();
        assert_eq!(page["parts"]["name"]["isLast"], true);
        assert_eq!(
            page["parts"]["name"]["note"],
            "stays: a row has to draw something"
        );
        assert_eq!(page["parts"]["resources"]["note"], "while its process runs");
        assert_eq!(
            page["parts"]["resources"]["noteUnwatched"],
            "off: turn on watching in Resources"
        );
        assert_eq!(page["parts"]["branch"]["note"], "only in a git repo");
        assert_eq!(page["counterKindsTitle"], "All kinds");
        assert_eq!(page["rowsDetail"], "1 parts");
        assert_eq!(page["shortenable"], json!(["name"]));
    }

    #[test]
    fn a_switch_and_a_variant_change_only_what_they_name() {
        let standard = RowLayout::standard();
        let listed: Vec<String> = crate::settings_window::listed_parts(&standard)
            .iter()
            .map(|part| part.name().to_owned())
            .collect();
        let switched = answer(Rule::RowParts {
            template: template(&standard),
            listed: listed.clone(),
            switching: Some(Switch {
                part: "branch".to_owned(),
                on: true,
            }),
        });
        assert!(switched.is_some_and(|parts| {
            parts
                .as_array()
                .is_some_and(|parts| parts.contains(&json!("branch")))
        }));
        let first = answer(Rule::ChoosingVariant {
            template: template(&standard),
            part: "context".to_owned(),
            index: -3,
        });
        assert_eq!(
            first.map(|template| template["contextStyle"].clone()),
            Some(json!("percent"))
        );
        let last = answer(Rule::ChoosingVariant {
            template: template(&standard),
            part: "context".to_owned(),
            index: 99,
        });
        assert_eq!(
            last.map(|template| template["contextStyle"].clone()),
            Some(json!("both"))
        );
        assert!(
            answer(Rule::SyncedList {
                template: template(&standard),
                listed: vec!["sideways".to_owned()]
            })
            .is_none()
        );
    }

    #[test]
    fn a_name_this_core_does_not_know_is_refused() {
        let standard = RowLayout::standard();
        let counting = Rule::Counting {
            template: template(&standard),
            kind: "sideways".to_owned(),
            counted: true,
        };
        assert!(answer(counting).is_none());
        let choosing = Rule::ChoosingVariant {
            template: template(&standard),
            part: "sideways".to_owned(),
            index: 0,
        };
        assert!(answer(choosing).is_none());
        let switching = Rule::RowParts {
            template: template(&standard),
            listed: vec!["name".to_owned()],
            switching: Some(Switch {
                part: "sideways".to_owned(),
                on: true,
            }),
        };
        assert!(answer(switching).is_none());
        let walk = |page: &str, back: &str, step: &str, to: Option<&str>| {
            answer(Rule::History {
                history: History {
                    page: page.to_owned(),
                    back: vec![back.to_owned()],
                    forward: vec![],
                },
                step: step.to_owned(),
                to: to.map(str::to_owned),
            })
        };
        assert!(walk("sideways", "general", "back", None).is_none());
        assert!(walk("rows", "sideways", "back", None).is_none());
        assert!(walk("rows", "general", "go", None).is_none());
        assert!(walk("rows", "general", "go", Some("sideways")).is_none());
    }

    #[test]
    fn the_history_walks_as_settings_pages_walks_it() {
        let start = History {
            page: "general".to_owned(),
            back: vec![],
            forward: vec![],
        };
        let went = answer(Rule::History {
            history: start,
            step: "go".to_owned(),
            to: Some("rows".to_owned()),
        });
        assert_eq!(
            went,
            Some(json!({ "page": "rows", "back": ["general"], "forward": [] }))
        );
        let back = answer(Rule::History {
            history: History {
                page: "rows".to_owned(),
                back: vec!["general".to_owned()],
                forward: vec![],
            },
            step: "back".to_owned(),
            to: None,
        });
        assert_eq!(
            back,
            Some(json!({ "page": "general", "back": [], "forward": ["rows"] }))
        );
        let nowhere = History {
            page: "general".to_owned(),
            back: vec![],
            forward: vec![],
        };
        assert!(
            answer(Rule::History {
                history: nowhere,
                step: "sideways".to_owned(),
                to: None
            })
            .is_none()
        );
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
