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
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::Moment;
use crate::memory_files::{SessionRecord, clamped_moment, file_seconds, moment_at};
use crate::ordering::{SessionBlock, SessionOrder};
use crate::row_bridge::Template;
use crate::session::{ActivityKind, MonitoringFault, SessionAttention, SessionPhase};
use crate::settings_pages::{self, SIDEBAR, SettingsHistory, SettingsPage};
use crate::settings_window::{
    ORDER_DEMO_SCRIPT, OrderDemo, activity_settings_name, block_explanation, block_title,
    choosing_variant, counter_kinds_title, counting, is_last_part, order_explanation, order_title,
    part_appears_when, part_appears_when_briefly, part_note, part_settings_name,
    part_variant_titles, parts_from_listed, parts_switching, sample_session, synced_listed_parts,
    variant_index,
};
use crate::theme::{phase_explanation, phase_settings_name};
use crate::theme_editor::corner_title;
use crate::virtual_key_shortcut;
use crate::widget_card::{
    monitoring_fault_summary, transcript_interval_title, transcript_reading_summary,
};
use crate::widget_row::RowLayout;
use crate::widget_row::RowPart;
use crate::widget_settings::{
    ClosedSessionRetention, MENU_SESSIONS_BEFORE_SCROLLING, MenuBarIconStyle,
    OFFERED_CLOSED_SESSION_RETENTIONS, OFFERED_TRANSCRIPT_POLL_INTERVALS, WaitingBeaconScope,
    offered_scales,
};
use crate::widget_text::activity_name;
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Every word of the window that does not depend on a setting's value.
    Words,
    /// The footnote under the made-up list for `order`, which plays one change every
    /// `stepSeconds`.
    #[serde(rename_all = "camelCase")]
    Caption { order: String, step_seconds: f64 },
    /// The Menu Bar page's stepper line for `count` sessions.
    SessionsBeforeScrolling { count: usize },
    /// Whether the icon's switch for `attention` is greyed: the one state `shown` still holds.
    /// A state twice in `shown` is one state.
    LastIconState {
        shown: Vec<String>,
        attention: String,
    },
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
    /// The Order page's made-up list as it starts at `now`, seconds since 2001.
    OrderDemoStart { now: f64 },
    /// The made-up list one step on, the step `stepSeconds` long.
    #[serde(rename_all = "camelCase")]
    OrderDemoAdvance { demo: Demo, step_seconds: f64 },
    /// Whether the window plays the made-up list for `order`.
    OrderDemoPlays { order: String },
    /// What Restore Defaults on the Order page sets: the order and the blocks in their order.
    OrderDefaults,
    /// The session the sample rows show, in `phase`, under `id`.
    SampleSession { id: String, phase: String },
    /// The Appearance page's sample rows: each session, and whether its row offers the `×`.
    SamplePhases,
    /// The Widget and Rows pages' sample rows: the same session at work and finished.
    SamplePair,
    /// A size on offer as the Appearance page's list names it.
    ScaleTitle { scale: f64 },
    /// What happens to a closed session, as the General page's list names it; `0` keeps it.
    RetentionTitle { seconds: f64 },
    /// How often transcripts may be read, as the General page's list names it; none is never.
    TranscriptIntervalTitle {
        #[serde(default)]
        interval: Option<f64>,
    },
    /// The General page's line about whether reading is happening at all.
    #[serde(rename_all = "camelCase")]
    TranscriptSummary {
        #[serde(default)]
        interval: Option<f64>,
        is_reading: bool,
        faulted: usize,
    },
    /// A list of `count` items with the one at `from` dragged to `at`, as the items' places in
    /// the list before the drag: one rule for the Rows page and the Order page.
    Moving {
        count: usize,
        from: usize,
        at: usize,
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

/// The made-up list as the app keeps it: its sessions as the memory file writes them, its clock
/// in seconds since 2001, and how many steps it has played. `exact` holds the clock and each
/// session's moment in nanoseconds: seconds in a double, read back and written again on every
/// step, would round the list's clock a little earlier each time.
#[derive(Deserialize, Serialize)]
pub(crate) struct Demo {
    sessions: Vec<Value>,
    now: f64,
    step: usize,
    exact: Exact,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Exact {
    now: i64,
    heard: Vec<i64>,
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
        // A list in the window holds at most a part per row part or a block per block; a count
        // far past that is not one of its lists.
        Rule::Moving { count, from, at } if count <= 1_000 => {
            json!(crate::settings_window::moving(
                &(0..count).collect::<Vec<_>>(),
                from,
                at
            )?)
        }
        Rule::Moving { .. } => return None,
        Rule::OrderDemoStart { now } => demo_value(&OrderDemo::new(clamped_moment(now)?))?,
        Rule::OrderDemoAdvance { demo, step_seconds } => advanced(demo, step_seconds)?,
        Rule::OrderDemoPlays { order } => json!(OrderDemo::plays(SessionOrder::named(&order)?)),
        Rule::OrderDefaults => order_defaults()?,
        Rule::SampleSession { id, phase } => serde_json::to_value(SessionRecord::of(
            &sample_session(&id, SessionPhase::named(&phase)?),
        )?)
        .ok()?,
        Rule::SamplePhases => sample_rows(&crate::settings_window::sample_phases())?,
        Rule::SamplePair => sample_rows(&crate::settings_window::sample_pair())?,
        Rule::ScaleTitle { scale } => {
            // Swift's `Int()` stops on a size that is not a number; the core refuses it.
            if !scale.is_finite() {
                return None;
            }
            json!(settings_pages::appearance::scale_title(scale))
        }
        Rule::RetentionTitle { seconds } => {
            json!(ClosedSessionRetention::from_seconds(seconds).title())
        }
        Rule::TranscriptIntervalTitle { interval } => json!(transcript_interval_title(interval)),
        Rule::TranscriptSummary {
            interval,
            is_reading,
            faulted,
        } => json!(transcript_reading_summary(interval, is_reading, faulted)),
        Rule::Caption {
            order,
            step_seconds,
        } => json!(settings_pages::order::caption(
            SessionOrder::named(&order)?,
            step_seconds
        )),
        Rule::SessionsBeforeScrolling { count } => {
            json!(settings_pages::menu_bar::sessions_before_scrolling(count))
        }
        Rule::LastIconState { shown, attention } => {
            let mut states = Vec::new();
            for name in &shown {
                let state = SessionAttention::named(name)?;
                if !states.contains(&state) {
                    states.push(state);
                }
            }
            json!(settings_pages::menu_bar::last_icon_state(
                &states,
                SessionAttention::named(&attention)?
            ))
        }
    })
}

/// What the Order page's reset writes, by setting.
fn order_defaults() -> Option<Value> {
    let [order, blocks] = crate::settings_window::restore_order_defaults();
    Some(json!({
        "order": serde_json::to_value(&order.value).ok()?,
        "blocks": serde_json::to_value(&blocks.value).ok()?,
    }))
}

/// A page's sample rows, each with whether its row offers the `×`.
fn sample_rows(rows: &[(crate::SessionSnapshot, bool)]) -> Option<Value> {
    let mut samples = Vec::new();
    for (session, offers_dismiss) in rows {
        samples.push(json!({
            "session": serde_json::to_value(SessionRecord::of(session)?).ok()?,
            "offersDismiss": offers_dismiss,
        }));
    }
    Some(json!(samples))
}

/// The made-up list one step on, `step_seconds` long; `None` for a list the core did not count.
fn advanced(demo: Demo, step_seconds: f64) -> Option<Value> {
    // A list the script cannot play, or an exact count that does not belong to it, is
    // refused: the shell then leaves its list as it stands.
    let plays_every_step = ORDER_DEMO_SCRIPT
        .iter()
        .all(|(index, _)| *index < demo.sessions.len());
    if demo.exact.heard.len() != demo.sessions.len()
        || !plays_every_step
        || !near(moment_at(demo.now)?, demo.exact.now)
    {
        return None;
    }
    let sessions = demo
        .sessions
        .into_iter()
        .zip(demo.exact.heard)
        .map(|(session, heard)| {
            let mut snapshot = serde_json::from_value::<SessionRecord>(session)
                .ok()?
                .snapshot()?;
            if !near(snapshot.last_observed_at, heard) {
                return None;
            }
            snapshot.last_observed_at = Moment::from_unix_nanoseconds(heard);
            Some(snapshot)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut demo = OrderDemo::resumed(
        sessions,
        Moment::from_unix_nanoseconds(demo.exact.now),
        demo.step,
    );
    demo.advance(Duration::try_from_secs_f64(step_seconds).ok()?);
    demo_value(&demo)
}

/// Whether a moment read from seconds in a double is the one counted in nanoseconds: within a
/// microsecond, far wider than a double's step today and far narrower than any step of the list.
fn near(read: Moment, counted: i64) -> bool {
    (i128::from(read.unix_nanoseconds()) - i128::from(counted)).abs() <= 1_000
}

fn demo_value(demo: &OrderDemo) -> Option<Value> {
    let sessions = demo
        .sessions()
        .iter()
        .map(|session| serde_json::to_value(SessionRecord::of(session)?).ok())
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_value(Demo {
        sessions,
        now: file_seconds(demo.now())?,
        step: demo.step(),
        exact: Exact {
            now: demo.now().unix_nanoseconds(),
            heard: demo
                .sessions()
                .iter()
                .map(|session| session.last_observed_at.unix_nanoseconds())
                .collect(),
        },
    })
    .ok()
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
        ("phases".to_owned(), phases()),
        ("faults".to_owned(), faults()),
        ("activities".to_owned(), activities()),
        ("agents".to_owned(), agents()),
        ("iconStyles".to_owned(), icon_styles()),
        ("choices".to_owned(), choices()),
    ]);
    words
}

/// Each phase as a place that sets it up names it, and when it happens.
fn phases() -> Value {
    let phases: Map<String, Value> = SessionPhase::ALL
        .into_iter()
        .map(|phase| {
            (
                phase.name().to_owned(),
                json!({ "title": phase_settings_name(phase), "explanation": phase_explanation(phase) }),
            )
        })
        .collect();
    json!(phases)
}

/// Each monitoring fault in three words.
fn faults() -> Value {
    let faults: Map<String, Value> = MonitoringFault::ALL
        .into_iter()
        .map(|fault| {
            (
                fault.name().to_owned(),
                json!(monitoring_fault_summary(fault)),
            )
        })
        .collect();
    json!(faults)
}

/// One of each kind of work, for the symbol that stands for it.
fn activities() -> Value {
    let activities: Map<String, Value> = ActivityKind::ALL
        .into_iter()
        .map(|kind| (kind.name().to_owned(), json!(activity_name(kind, 1))))
        .collect();
    json!(activities)
}

/// Each agent's full name, and its name in one word.
fn agents() -> Value {
    let agents: Map<String, Value> = AgentSource::ALL
        .into_iter()
        .map(|source| {
            (
                source.name().to_owned(),
                json!({ "name": source.shown_name(), "short": source.short_name() }),
            )
        })
        .collect();
    json!(agents)
}

/// The menu bar icon's styles, in the order they are offered.
fn icon_styles() -> Value {
    json!(
        MenuBarIconStyle::ALL
            .into_iter()
            .map(|style| json!({ "name": style.name(), "title": style.title() }))
            .collect::<Vec<_>>()
    )
}

/// The values the settings offer, in the order their lists show them.
fn choices() -> Value {
    json!({
        "retentions": OFFERED_CLOSED_SESSION_RETENTIONS.map(ClosedSessionRetention::seconds),
        "transcriptIntervals": OFFERED_TRANSCRIPT_POLL_INTERVALS,
        "scales": offered_scales(),
        "menuSessionsFrom": MENU_SESSIONS_BEFORE_SCROLLING.start(),
        "menuSessionsThrough": MENU_SESSIONS_BEFORE_SCROLLING.end(),
    })
}

fn general_words() -> Value {
    use settings_pages::general;
    json!({
        "startAtLogin": general::START_AT_LOGIN,
        "widget": general::WIDGET,
        "showWidget": general::SHOW_WIDGET,
        "lockPosition": general::LOCK_POSITION,
        "lockPositionHelp": general::LOCK_POSITION_HELP,
        "lockSize": general::LOCK_SIZE,
        "lockSizeHelp": general::LOCK_SIZE_HELP,
        "resetPosition": general::RESET_POSITION,
        "resetSize": general::RESET_SIZE,
        "notSaved": general::NOT_SAVED,
        "headlessRuns": general::HEADLESS_RUNS,
        "showHeadlessRuns": general::SHOW_HEADLESS_RUNS,
        "headlessRunsFootnote": general::HEADLESS_RUNS_FOOTNOTE,
        "closedSessions": general::CLOSED_SESSIONS,
        "transcripts": general::TRANSCRIPTS,
        "readTranscripts": general::READ_TRANSCRIPTS,
        "updates": general::UPDATES,
        "version": general::VERSION,
        "developmentBuild": general::DEVELOPMENT_BUILD,
        "checkNow": general::CHECK_NOW,
        "checkAutomatically": general::CHECK_AUTOMATICALLY,
    })
}

/// The words each page says beside its settings' own titles.
fn page_words() -> Value {
    use settings_pages::{
        IconHome, appearance, menu_bar, order, rows, themes, timing, waiting_beacon, widget,
    };
    json!({
        "general": general_words(),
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
        "appearance": {
            "theme": appearance::THEME,
            "mode": appearance::MODE,
            "import": appearance::IMPORT,
            "export": appearance::EXPORT,
            "newTheme": appearance::NEW_THEME,
            "widget": appearance::WIDGET,
            "size": appearance::SIZE,
        },
        "menuBar": {
            "icon": menu_bar::ICON,
            "style": menu_bar::STYLE,
            "iconFootnote": menu_bar::ICON_FOOTNOTE,
            "menu": menu_bar::MENU,
            "listSessions": menu_bar::LIST_SESSIONS,
            // The Mac menu scrolls and its arrow keys pass over the list: it says all three.
            "menuFootnote": menu_bar::MENU_FOOTNOTE.join(" "),
            "menuDetails": menu_bar::MENU_DETAILS,
            "accountLimits": menu_bar::ACCOUNT_LIMITS,
            "agentResources": menu_bar::AGENT_RESOURCES,
            "machineResources": menu_bar::MACHINE_RESOURCES,
            "resourcesDetail": menu_bar::RESOURCES_DETAIL,
            "beaconDetail": menu_bar::BEACON_DETAIL,
        },
        "yourThemes": {
            "title": themes::YOUR_THEMES,
            "noneYet": themes::NONE_YET,
            "inUse": themes::IN_USE,
            "edit": themes::EDIT,
            "duplicate": themes::DUPLICATE,
            "export": themes::EXPORT,
            "delete": themes::DELETE,
            "import": themes::IMPORT,
            "newTheme": themes::NEW_THEME,
            "showFolder": themes::SHOW_FOLDER,
        },
        // What a shortcut may be made of, and how it stands, is each system's own to say.
        "shortcut": {
            "title": virtual_key_shortcut::SECTION_TITLE,
            "row": virtual_key_shortcut::ROW_TITLE,
            "clear": virtual_key_shortcut::CLEAR_TITLE,
            "empty": virtual_key_shortcut::EMPTY_RECORDER,
            "recording": virtual_key_shortcut::RECORDING_RECORDER,
        },
        // Its widget draws the outline the timing hint names.
        "theme": theme_words(),
        "timing": {
            "widget": timing::WIDGET,
            "restore": timing::RESTORE,
            "widgetHint": timing::widget_hint(true),
            "iconHeading": timing::icon_heading(IconHome::MenuBar),
            "iconHint": timing::ICON_HINT,
        },
    })
}

/// The Edit Theme page's words. The bridge serves the Mac: its icon lives in the menu bar.
fn theme_words() -> Value {
    use crate::settings_pages::{IconHome, theme};
    json!({
        "name": theme::NAME,
        "changesGoInto": theme::CHANGES_GO_INTO,
        "timingDetail": theme::timing_detail(IconHome::MenuBar),
        "timingNote": theme::TIMING_NOTE,
        "widget": theme::WIDGET,
        "background": theme::BACKGROUND,
        "material": theme::MATERIAL,
        "opacity": theme::OPACITY,
        "lamps": theme::LAMPS,
        "lampsHint": theme::LAMPS_HINT,
        "lampColumns": theme::LAMP_COLUMNS,
        "lampsNote": theme::LAMPS_NOTE,
        "restoreLamps": theme::RESTORE_LAMPS,
        "fadeToHelp": theme::FADE_TO_HELP,
        "cycleHelp": theme::CYCLE_HELP,
        "statesHint": theme::states_hint(IconHome::MenuBar),
        "followsLamps": theme::follows_lamps_title(IconHome::MenuBar),
        "stateColumns": theme::STATE_COLUMNS,
        "motionColumns": theme::MOTION_COLUMNS,
        "ownColour": theme::OWN_COLOUR,
        "mostSessions": theme::MOST_SESSIONS,
        "oneLamp": theme::ONE_LAMP,
        "sourceHelp": theme::SOURCE_HELP,
        "statesNote": theme::states_note(IconHome::MenuBar),
        "otherColours": theme::OTHER_COLOURS,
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
        let phases = words["phases"].as_object();
        assert_eq!(phases.map(Map::len), Some(SessionPhase::ALL.len()));
        let faults = words["faults"].as_object();
        assert_eq!(faults.map(Map::len), Some(MonitoringFault::ALL.len()));
        assert_eq!(
            words["agents"],
            json!({ "claude": { "name": "Claude Code", "short": "Claude" },
                "codex": { "name": "Codex", "short": "Codex" } })
        );
        assert_eq!(
            words["iconStyles"],
            json!([{ "name": "sphere", "title": "Sphere" }, { "name": "counts", "title": "Counts" }])
        );
    }

    #[test]
    fn the_choices_are_the_settings_files_and_each_has_a_name() {
        let choices = choices();
        assert_eq!(choices["retentions"], json!([120.0, 600.0, 0.0]));
        assert_eq!(
            choices["transcriptIntervals"],
            json!([3.0, 5.0, 10.0, null])
        );
        assert_eq!(choices["scales"][0], 0.5);
        assert_eq!(choices["scales"][30], 2.0);
        assert_eq!(choices["menuSessionsFrom"], 3);
        assert_eq!(choices["menuSessionsThrough"], 20);
        let title_of = |seconds| answer(Rule::RetentionTitle { seconds });
        let titles: BTreeSet<String> = [120.0, 600.0, 0.0]
            .into_iter()
            .filter_map(|seconds| title_of(seconds)?.as_str().map(str::to_owned))
            .collect();
        assert_eq!(titles.len(), 3);
        assert_eq!(
            answer(Rule::TranscriptSummary {
                interval: None,
                is_reading: false,
                faulted: 0
            }),
            Some(json!(transcript_reading_summary(None, false, 0)))
        );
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
    fn the_made_up_list_played_over_the_bridge_is_the_one_played_in_the_core() {
        let start = 123.0;
        let mut kept = answer(Rule::OrderDemoStart { now: start }).unwrap_or_default();
        let mut direct = OrderDemo::new(moment_at(start).unwrap_or(Moment::from_unix_seconds(0)));
        for (index, step) in [2.0, 1.5, 6.0, 1.0, 1.1, 2.3]
            .iter()
            .cycle()
            .take(600)
            .enumerate()
        {
            let demo: Demo = serde_json::from_value(kept).unwrap_or(Demo {
                sessions: vec![],
                now: 0.0,
                step: 0,
                exact: Exact {
                    now: 0,
                    heard: vec![],
                },
            });
            kept = answer(Rule::OrderDemoAdvance {
                demo,
                step_seconds: *step,
            })
            .unwrap_or_default();
            direct.advance(Duration::from_secs_f64(*step));
            assert_eq!(
                kept,
                demo_value(&direct).unwrap_or_default(),
                "step {index}"
            );
        }
        assert_eq!(kept["step"], 600);
        assert_eq!(
            answer(Rule::OrderDemoPlays {
                order: "attention".to_owned()
            }),
            Some(json!(true))
        );
        assert_eq!(
            answer(Rule::OrderDemoPlays {
                order: "arrival".to_owned()
            }),
            Some(json!(false))
        );
        assert!(answer(Rule::OrderDemoStart { now: f64::NAN }).is_none());
    }

    #[test]
    fn a_list_the_core_did_not_count_is_refused() {
        let start = || -> Demo {
            serde_json::from_value(answer(Rule::OrderDemoStart { now: 0.0 }).unwrap_or_default())
                .unwrap_or(Demo {
                    sessions: vec![],
                    now: 0.0,
                    step: 0,
                    exact: Exact {
                        now: 0,
                        heard: vec![],
                    },
                })
        };
        let advance =
            |demo: Demo, step_seconds: f64| answer(Rule::OrderDemoAdvance { demo, step_seconds });
        assert!(advance(start(), 2.0).is_some());
        for step in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(advance(start(), step).is_none(), "{step}");
        }
        let mut short = start();
        short.exact.heard.pop();
        assert!(
            advance(short, 2.0).is_none(),
            "one moment fewer than sessions"
        );
        let mut few = start();
        few.sessions.truncate(4);
        few.exact.heard.truncate(4);
        assert!(
            advance(few, 2.0).is_none(),
            "the script changes the fifth session"
        );
        let mut moved = start();
        moved.now += 1.0;
        assert!(
            advance(moved, 2.0).is_none(),
            "the clock moved without its count"
        );
        let mut heard = start();
        heard.exact.heard[0] += 5_000;
        assert!(
            advance(heard, 2.0).is_none(),
            "a moment moved without its count"
        );
        let mut unreadable = start();
        unreadable.sessions[0] = json!({ "id": "x" });
        assert!(advance(unreadable, 2.0).is_none());
    }

    #[test]
    fn the_sample_and_the_order_defaults_come_as_the_app_writes_them() {
        let sample = answer(Rule::SampleSession {
            id: "codex:sample".to_owned(),
            phase: "completed".to_owned(),
        })
        .unwrap_or_default();
        assert_eq!(sample["id"], "codex:sample");
        assert_eq!(sample["phase"], "completed");
        assert_eq!(sample["lastObservedAt"], 0.0);
        assert!(
            answer(Rule::SampleSession {
                id: "x".to_owned(),
                phase: "sideways".to_owned()
            })
            .is_none()
        );
        let defaults = answer(Rule::OrderDefaults).unwrap_or_default();
        assert_eq!(
            defaults,
            json!({ "order": "arrival", "blocks": ["active", "inactive", "broken", "closed"] })
        );
    }

    #[test]
    fn a_drag_answers_the_places_before_it() {
        assert_eq!(
            answer(Rule::Moving {
                count: 4,
                from: 3,
                at: 0
            }),
            Some(json!([3, 0, 1, 2]))
        );
        assert_eq!(
            answer(Rule::Moving {
                count: 4,
                from: 0,
                at: 9
            }),
            Some(json!([1, 2, 3, 0]))
        );
        assert!(
            answer(Rule::Moving {
                count: 4,
                from: 4,
                at: 0
            })
            .is_none()
        );
        assert!(
            answer(Rule::Moving {
                count: 1_001,
                from: 0,
                at: 1
            })
            .is_none()
        );
    }

    /// The window writes a template with what `rowLayoutValues` answers; that is every key
    /// `row_layout_writes` writes, with the same value.
    #[test]
    fn the_template_the_window_writes_is_the_one_write() {
        for parts in [
            vec![RowPart::Lamp],
            vec![RowPart::Timer, RowPart::Name, RowPart::Context],
        ] {
            let layout = RowLayout::standard().changing(crate::widget_row::RowLayoutChange {
                parts: Some(parts),
                ..Default::default()
            });
            let asked = crate::row_bridge::values(&Template::of(&layout)).unwrap_or_default();
            let writes: Map<String, Value> = crate::settings_window::row_layout_writes(&layout)
                .into_iter()
                .map(|write| {
                    let value = serde_json::to_value(&write.value).unwrap_or_default();
                    (write.key.to_owned(), value)
                })
                .collect();
            assert_eq!(asked, Value::Object(writes));
        }
    }

    #[test]
    fn the_pair_is_one_session_at_work_and_finished() {
        let rows = answer(Rule::SamplePair).unwrap();
        let shown: Vec<_> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["session"]["id"].clone(), row["offersDismiss"].clone()))
            .collect();
        assert_eq!(
            shown,
            [
                (json!("codex:sample"), json!(false)),
                (json!("codex:sample-finished"), json!(true)),
            ]
        );
    }

    #[test]
    fn the_appearance_samples_offer_the_cross_only_when_done_and_sizes_are_whole_percents() {
        let samples = answer(Rule::SamplePhases).unwrap_or_default();
        let phases: Vec<_> = samples
            .as_array()
            .into_iter()
            .flatten()
            .map(|sample| {
                (
                    sample["session"]["id"].clone(),
                    sample["offersDismiss"].clone(),
                )
            })
            .collect();
        assert_eq!(
            phases,
            [
                (json!("theme:waitingForUser"), json!(false)),
                (json!("theme:executing"), json!(false)),
                (json!("theme:completed"), json!(true)),
            ]
        );
        let title = |scale: f64| answer(Rule::ScaleTitle { scale });
        assert_eq!(title(1.25), Some(json!("125%")));
        assert_eq!(title(0.875), Some(json!("88%")));
        assert_eq!(title(f64::NAN), None);
        assert_eq!(words()["appearance"]["newTheme"], "New Theme");
    }

    #[test]
    fn the_menu_bar_greys_the_last_state_and_counts_one_state_once() {
        let last = |shown: &[&str], attention: &str| {
            answer(Rule::LastIconState {
                shown: shown.iter().map(|&name| name.to_owned()).collect(),
                attention: attention.to_owned(),
            })
        };
        assert_eq!(last(&["done"], "done"), Some(json!(true)));
        assert_eq!(last(&["done", "done"], "done"), Some(json!(true)));
        assert_eq!(last(&["done", "working"], "done"), Some(json!(false)));
        assert_eq!(last(&["working"], "done"), Some(json!(false)));
        assert_eq!(last(&["sideways"], "done"), None);
        assert_eq!(
            answer(Rule::SessionsBeforeScrolling { count: 7 }),
            Some(json!("Sessions before scrolling: 7"))
        );
        assert_eq!(
            words()["menuBar"]["menuFootnote"],
            "Listed sessions appear under the summary line; clicking one brings its window forward. \
             Past the number above, the list scrolls. Arrow keys skip the list, so a session is \
             chosen with the pointer."
        );
        // The Mac's icon lives in the menu bar, and its widget draws the outline.
        assert_eq!(
            words()["theme"]["timingDetail"],
            "Widget, menu bar, waiting beacon"
        );
        assert_eq!(words()["timing"]["iconHeading"], "Menu bar");
        // The states' group speaks of the menu bar, its note of a light menu bar.
        assert_eq!(
            words()["theme"]["followsLamps"],
            "Match the menu bar and the menu to the lamps"
        );
        assert!(
            words()["theme"]["statesNote"]
                .as_str()
                .is_some_and(|note| note.ends_with("on a light menu bar too."))
        );
        assert_eq!(
            words()["timing"]["widgetHint"],
            "The outline, the row card, the rows' moves, the lamps' dimming."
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
