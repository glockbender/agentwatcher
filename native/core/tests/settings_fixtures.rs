//! The settings file against what Swift wrote and read: `Fixtures/Settings/`, recorded by
//! `SettingsFileFixtureTests` on the Mac. A first launch's file, the file after each control,
//! files written by hand with what Swift read from each, and the order `.sortedKeys` writes keys
//! in.

use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_watch_core::geometry::{Point, Size};
use agent_watch_core::json::JsonValue;
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::session::SessionAttention;
use agent_watch_core::settings_file::{read_settings, replace, seed};
use agent_watch_core::theme_store;
use agent_watch_core::widget_frame;
use agent_watch_core::widget_settings::{
    ClosedSessionRetention, MenuBarIconStyle, SettingWrite, WaitingBeaconScope,
    checks_for_updates_on_launch, closed_session_retention, default_values, extra_agent_folders,
    key, lists_sessions_in_menu, locks_position, locks_size, menu_bar_icon_attentions,
    menu_bar_icon_style, menu_session_attentions, menu_sessions_before_scrolling,
    resource_default_values, scale, session_block_order, session_order,
    set_checks_for_updates_on_launch, set_closed_session_retention, set_extra_folders, set_flag,
    set_menu_bar_icon_shows, set_menu_bar_icon_style, set_menu_lists,
    set_menu_sessions_before_scrolling, set_scale, set_session_block_order, set_session_order,
    set_toggle_shortcut, set_transcript_poll_interval, set_waiting_beacon_scope,
    shows_full_screen_dot, shows_headless_runs, shows_machine_resources_in_menu,
    shows_resources_in_card, shows_resources_in_menu, shows_usage_limits_in_menu, shows_widget,
    toggle_shortcut_text, transcript_poll_interval, update_default_values, waiting_beacon_scope,
    watches_resources,
};
use agent_watch_core::wire::AgentSource;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/Settings")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn json(text: &str) -> JsonValue {
    serde_json::from_str(text).expect("JSON")
}

/// The keys of a pretty-printed object's top level, in the order they are written.
fn written_keys(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("  \""))
        .filter_map(|rest| rest.split_once("\" :").map(|(key, _)| key.to_owned()))
        .collect()
}

/// This process, like the one that recorded the files, is not a development build.
const SHORTCUT: &str = "opt+cmd+13";

/// Every default a launch seeds into `file`, from every owner the core has; the row's template
/// has no table of defaults here. Whether the size follows the sessions is read from the file
/// before it is seeded.
fn every_default(file: &BTreeMap<String, JsonValue>) -> BTreeMap<String, JsonValue> {
    let mut defaults = default_values(SHORTCUT);
    defaults.extend(resource_default_values());
    defaults.extend(update_default_values(false));
    defaults.extend(widget_frame::default_values(file));
    defaults.extend(theme_store::default_values());
    defaults
}

#[test]
fn a_first_launch_writes_what_swift_wrote() {
    let text = fixture("seeded.json");
    let file = read_settings(text.as_bytes()).expect("a settings file");
    let defaults = every_default(&BTreeMap::new());
    for (key, value) in &defaults {
        assert_eq!(file.get(key), Some(value), "{key}");
    }
    for key in file.keys().filter(|key| !defaults.contains_key(*key)) {
        assert!(key.starts_with("rowLayout."), "{key} is nobody's here");
    }
    assert_eq!(
        written_keys(&text),
        file.keys().cloned().collect::<Vec<_>>(),
        "the file's keys are in the table's order"
    );
}

/// The keys of the probe, which differ by case, by a number inside, by an accent, by punctuation
/// and by planes, in the order `.sortedKeys` wrote them: by Unicode scalar — byte order in
/// UTF-8, not UTF-16 — which is the order a `BTreeMap` of `String` keeps.
#[test]
fn keys_are_in_the_order_swift_wrote_them() {
    let probe = json(&fixture("key-order.json"));
    let words = |name: &str| -> Vec<String> {
        let JsonValue::Object(fields) = &probe else {
            panic!("an object")
        };
        let Some(JsonValue::Array(words)) = fields.get(name) else {
            panic!("{name}")
        };
        words
            .iter()
            .map(|word| word.as_str().expect("a word").to_owned())
            .collect()
    };
    let mut keys = words("keys");
    keys.sort();
    assert_eq!(keys, words("written"));
}

/// What each control writes, as the settings window and the widget write it.
fn writes(id: &str, settings: &BTreeMap<String, JsonValue>) -> Vec<SettingWrite> {
    let minimum = widget_frame::MINIMUM_SIZE;
    let one = |write: SettingWrite| vec![write];
    match id {
        "saveSize 500x300" => widget_frame::save_size(Size::new(500.0, 300.0), minimum).into(),
        "saveSize 100x50" => widget_frame::save_size(Size::new(100.0, 50.0), minimum).into(),
        "saveSize 640x480" => widget_frame::save_size(Size::new(640.0, 480.0), minimum).into(),
        "resetSize" => widget_frame::reset_size().into(),
        "saveOrigin 12.5,-40" => widget_frame::save_origin(Point::new(12.5, -40.0)).into(),
        "scale 1.37" => set_scale(settings, 1.37).into_iter().collect(),
        "scale 1.36" => set_scale(settings, 1.36).into_iter().collect(),
        "scale 3" => set_scale(settings, 3.0).into_iter().collect(),
        "scale 0.1" => set_scale(settings, 0.1).into_iter().collect(),
        "iconShows needsPerson off" => icon(settings, SessionAttention::NeedsPerson, false),
        "iconShows working off" => icon(settings, SessionAttention::Working, false),
        "iconShows done off" => icon(settings, SessionAttention::Done, false),
        "iconShows quiet off" => icon(settings, SessionAttention::Quiet, false),
        "iconShows needsPerson on" => icon(settings, SessionAttention::NeedsPerson, true),
        "menuLists working on" => one(set_menu_lists(settings, SessionAttention::Working, true)),
        "menuLists needsPerson off" => one(set_menu_lists(
            settings,
            SessionAttention::NeedsPerson,
            false,
        )),
        "menuLists closed on" => one(set_menu_lists(settings, SessionAttention::Closed, true)),
        "menuSessionsBeforeScrolling 25" => one(set_menu_sessions_before_scrolling(25)),
        "menuSessionsBeforeScrolling 1" => one(set_menu_sessions_before_scrolling(1)),
        "blockOrder broken,active,broken" => one(set_session_block_order(&[
            SessionBlock::Broken,
            SessionBlock::Active,
            SessionBlock::Broken,
        ])),
        "transcriptPollInterval off" => one(set_transcript_poll_interval(None)),
        "transcriptPollInterval 10" => one(set_transcript_poll_interval(Some(10.0))),
        "closedSessionRetention manual" => {
            one(set_closed_session_retention(ClosedSessionRetention::Manual))
        }
        "closedSessionRetention 600" => one(set_closed_session_retention(
            ClosedSessionRetention::After(600.0),
        )),
        "toggleShortcut none" => one(set_toggle_shortcut(None)),
        "menuBarIconStyle counts" => one(set_menu_bar_icon_style(MenuBarIconStyle::Counts)),
        "waitingBeaconScope allModes" => {
            one(set_waiting_beacon_scope(WaitingBeaconScope::AllModes))
        }
        "sessionOrder attention" => one(set_session_order(SessionOrder::Attention)),
        "locksPosition on" => one(set_flag(key::LOCKS_POSITION, true)),
        "locksSize on" => one(set_flag(key::LOCKS_SIZE, true)),
        "showsWidget off" => one(set_flag(key::SHOWS_WIDGET, false)),
        "showsFullScreenDot on" => one(set_flag(key::SHOWS_FULL_SCREEN_DOT, true)),
        "showsHeadlessRuns on" => one(set_flag(key::SHOWS_HEADLESS_RUNS, true)),
        "listsSessionsInMenu off" => one(set_flag(key::LISTS_SESSIONS_IN_MENU, false)),
        "showsUsageLimitsInMenu on" => one(set_flag(key::SHOWS_USAGE_LIMITS_IN_MENU, true)),
        "showsMachineResourcesInMenu on" => {
            one(set_flag(key::SHOWS_MACHINE_RESOURCES_IN_MENU, true))
        }
        "extraFolders claude" => one(set_extra_folders(AgentSource::Claude, &["/work/a", "~/b"])),
        "extraFolders codex none" => one(set_extra_folders(AgentSource::Codex, &[])),
        "resources enabled" => one(set_flag(key::RESOURCES_ENABLED, true)),
        "resources showsInMenu off" => one(set_flag(key::RESOURCES_IN_MENU, false)),
        "resources showsInCard off" => one(set_flag(key::RESOURCES_IN_CARD, false)),
        "checksOnLaunch off" => set_checks_for_updates_on_launch(false, false)
            .into_iter()
            .collect(),
        other => panic!("no control is called {other}"),
    }
}

fn icon(
    settings: &BTreeMap<String, JsonValue>,
    attention: SessionAttention,
    is_shown: bool,
) -> Vec<SettingWrite> {
    set_menu_bar_icon_shows(settings, attention, is_shown)
        .into_iter()
        .collect()
}

#[test]
fn each_control_writes_what_swift_wrote() {
    let mut settings = read_settings(fixture("seeded.json").as_bytes()).expect("a settings file");
    let JsonValue::Array(steps) = json(&fixture("written.json")) else {
        panic!("a list of steps")
    };
    assert_eq!(steps.len(), 42);
    for step in &steps {
        let step = step.as_object().expect("a step");
        let id = step["id"].as_str().expect("an id");
        let writes = writes(id, &settings);
        assert_eq!(
            JsonValue::Bool(!writes.is_empty()),
            step["wrote"],
            "{id}: whether it wrote"
        );
        let values: BTreeMap<String, JsonValue> = writes
            .into_iter()
            .map(|write| (write.key.to_owned(), write.value))
            .collect();
        let before = settings.clone();
        replace(&mut settings, &values);
        assert_eq!(
            JsonValue::Bool(settings != before),
            step["changed"],
            "{id}: whether the file changed"
        );
        assert_eq!(
            &JsonValue::Object(settings.clone()),
            &step["file"],
            "{id}: the file after it"
        );
    }
}

fn names(attentions: Vec<SessionAttention>) -> JsonValue {
    JsonValue::Array(
        attentions
            .into_iter()
            .map(|attention| JsonValue::string(attention.name()))
            .collect(),
    )
}

/// What Swift read about the menu and the icon, under the names the fixture gives it.
fn menu_reading(settings: &BTreeMap<String, JsonValue>) -> Vec<(&'static str, JsonValue)> {
    #[expect(clippy::cast_precision_loss, reason = "a count clamped to 3...20")]
    let menu_rows = menu_sessions_before_scrolling(settings) as f64;
    vec![
        (
            "menuBarIconStyle",
            JsonValue::string(menu_bar_icon_style(settings).name()),
        ),
        (
            "menuBarIconAttentions",
            names(menu_bar_icon_attentions(settings)),
        ),
        (
            "showsUsageLimitsInMenu",
            JsonValue::Bool(shows_usage_limits_in_menu(settings)),
        ),
        (
            "showsMachineResourcesInMenu",
            JsonValue::Bool(shows_machine_resources_in_menu(settings)),
        ),
        (
            "listsSessionsInMenu",
            JsonValue::Bool(lists_sessions_in_menu(settings)),
        ),
        (
            "menuSessionAttentions",
            names(menu_session_attentions(settings)),
        ),
        ("menuSessionsBeforeScrolling", JsonValue::Number(menu_rows)),
        (
            "resourcesShowsInMenu",
            JsonValue::Bool(shows_resources_in_menu(settings)),
        ),
        (
            "checksOnLaunch",
            JsonValue::Bool(checks_for_updates_on_launch(settings, false)),
        ),
    ]
}

/// Everything Swift read from a file, under the names the fixture gives it.
fn reading(settings: &BTreeMap<String, JsonValue>) -> JsonValue {
    let paths = |source| {
        JsonValue::Array(
            extra_agent_folders(settings, source)
                .iter()
                .map(|path| JsonValue::string(path))
                .collect(),
        )
    };
    let size = widget_frame::size(settings, widget_frame::MINIMUM_SIZE);
    let widget = [
        ("locksPosition", JsonValue::Bool(locks_position(settings))),
        ("locksSize", JsonValue::Bool(locks_size(settings))),
        (
            "closedSessionRetentionSeconds",
            JsonValue::Number(closed_session_retention(settings).seconds()),
        ),
        ("scale", JsonValue::Number(scale(settings))),
        ("showsWidget", JsonValue::Bool(shows_widget(settings))),
        (
            "showsFullScreenDot",
            JsonValue::Bool(shows_full_screen_dot(settings)),
        ),
        (
            "waitingBeaconScope",
            JsonValue::string(waiting_beacon_scope(settings).name()),
        ),
        (
            "showsHeadlessRuns",
            JsonValue::Bool(shows_headless_runs(settings)),
        ),
        (
            "sessionOrder",
            JsonValue::string(session_order(settings).name()),
        ),
        (
            "sessionBlockOrder",
            JsonValue::Array(
                session_block_order(settings)
                    .into_iter()
                    .map(|block| JsonValue::string(block.name()))
                    .collect(),
            ),
        ),
        ("claudeFolders", paths(AgentSource::Claude)),
        ("codexFolders", paths(AgentSource::Codex)),
        (
            "resourcesEnabled",
            JsonValue::Bool(watches_resources(settings)),
        ),
        (
            "resourcesShowsInCard",
            JsonValue::Bool(shows_resources_in_card(settings)),
        ),
        (
            "widgetSize",
            JsonValue::object([
                ("width", JsonValue::Number(size.width)),
                ("height", JsonValue::Number(size.height)),
            ]),
        ),
        (
            "widgetSizeFollowsSessions",
            JsonValue::Bool(widget_frame::size_follows_sessions(settings)),
        ),
    ];
    let mut fields: BTreeMap<String, JsonValue> = widget
        .into_iter()
        .chain(menu_reading(settings))
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    // Swift's encoder leaves out what is not there.
    if let Some(text) = toggle_shortcut_text(settings) {
        fields.insert("toggleShortcutText".to_owned(), JsonValue::string(text));
    }
    if let Some(interval) = transcript_poll_interval(settings) {
        fields.insert(
            "transcriptPollInterval".to_owned(),
            JsonValue::Number(interval),
        );
    }
    if let Some(origin) = widget_frame::saved_origin(settings) {
        fields.insert(
            "widgetOrigin".to_owned(),
            JsonValue::object([
                ("x", JsonValue::Number(origin.x)),
                ("y", JsonValue::Number(origin.y)),
            ]),
        );
    }
    JsonValue::Object(fields)
}

/// Each file as Swift read it, and as it read it once a launch had seeded it: a file that did
/// not read is kept aside, and the launch seeds a fresh one.
#[test]
fn files_written_by_hand_read_as_swift_read_them() {
    let JsonValue::Array(reads) = json(&fixture("reads.json")) else {
        panic!("a list of files")
    };
    assert_eq!(reads.len(), 61);
    for read in &reads {
        let read = read.as_object().expect("a file");
        let name = read["name"].as_str().expect("a name");
        let text = read["text"].as_str().expect("the file");
        let settings = read_settings(text.as_bytes());
        match read.get("read") {
            None => assert!(settings.is_none(), "{name}: Swift did not read it"),
            Some(swift) => assert_eq!(
                &reading(
                    settings
                        .as_ref()
                        .unwrap_or_else(|| panic!("{name}: Swift read it"))
                ),
                swift,
                "{name}"
            ),
        }
        let mut seeded = settings.unwrap_or_default();
        let defaults = every_default(&seeded);
        seed(&mut seeded, &defaults);
        assert_eq!(&reading(&seeded), &read["seeded"], "{name}, seeded");
    }
}
