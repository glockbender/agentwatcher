//! The settings file's keys as the Swift app's stores ask for them over the bridge (ADR-0032) —
//! `WidgetSettingsStore`, `ResourceSettings` and `AppUpdater`: what a fresh file is given, what
//! the file's values mean, and what one change writes; and for `PreferenceFile`, the name a file
//! that does not read is kept under. The rules are `widget_settings`'s; this
//! module only spells them for the app. The row's template has its own (`row_bridge`), and so
//! do the theme's keys.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::geometry::{Point, Size};
use crate::json::JsonValue;
use crate::ordering::{SessionBlock, SessionOrder};
use crate::session::SessionAttention;
use crate::settings_file::{read_settings, settings_file, unreadable_file_name};
use crate::widget_frame;
use crate::widget_settings::{
    self, ClosedSessionRetention, MenuBarIconStyle, SettingWrite, WaitingBeaconScope,
    WidgetSetting, key,
};
use crate::wire::AgentSource;

/// One question about the widget keys, named by its rule.
#[derive(Debug, Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// Every widget key at the value a fresh file gets. The shortcut's text is the app's: a
    /// macOS key code, or none in a development build.
    #[serde(rename_all = "camelCase")]
    Defaults { toggle_shortcut: String },
    /// The resources page's keys at the value a fresh file gets.
    ResourceDefaults,
    /// The update check's key at the value a fresh file gets: off in a build never updated.
    #[serde(rename_all = "camelCase")]
    UpdateDefaults { is_development_build: bool },
    /// What the file's keys mean. `is_development_build` is read only by the update check.
    #[serde(rename_all = "camelCase")]
    Read {
        settings: BTreeMap<String, JsonValue>,
        #[serde(default)]
        is_development_build: bool,
    },
    /// The one value a change writes into a file holding `settings`.
    Write {
        settings: BTreeMap<String, JsonValue>,
        change: Change,
    },
    /// What seeding writes for the widget's place and size (`widget_frame::default_values`).
    FrameDefaults {
        settings: BTreeMap<String, JsonValue>,
    },
    /// Where the widget was left and how large it is, no smaller than `minimum`.
    Frame {
        settings: BTreeMap<String, JsonValue>,
        minimum: SizeForm,
    },
    /// What a placement, a size chosen by hand or a reset writes into the file.
    FrameWrites { change: FrameChange },
    /// The file's text for the values it is to hold (`settings_file::settings_file`).
    FileText {
        settings: BTreeMap<String, JsonValue>,
    },
    /// The name a file that does not read is kept under (`settings_file::unreadable_file_name`):
    /// the clock and the id are the app's.
    #[serde(rename_all = "camelCase")]
    UnreadableFileName {
        file_name: String,
        at: f64,
        id: [u8; 16],
    },
    /// What the settings window says of a file kept under that name.
    #[serde(rename_all = "camelCase")]
    KeptAsideText { file_name: String },
}

/// How deep a settings file may nest, itself counted. The file is read bare, but its values come
/// back inside a question, two levels down, and a question holds 127: a deeper file would be read
/// and then never written.
const MOST_LEVELS: usize = 125;

/// The values the settings file holds, `null` for bytes that are no settings file.
pub(crate) fn read_file(bytes: &[u8]) -> Value {
    let settings = read_settings(bytes).filter(|settings| {
        settings
            .values()
            .all(|value| nests_within(value, MOST_LEVELS - 1))
    });
    json!(settings)
}

fn nests_within(value: &JsonValue, levels: usize) -> bool {
    let Some(inner) = levels.checked_sub(1) else {
        return !matches!(value, JsonValue::Array(_) | JsonValue::Object(_));
    };
    match value {
        JsonValue::Array(values) => values.iter().all(|value| nests_within(value, inner)),
        JsonValue::Object(values) => values.values().all(|value| nests_within(value, inner)),
        _ => true,
    }
}

/// `widgetSettingRule`: the rule's answer, or `None` when it refuses.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    match rule {
        Rule::Defaults { toggle_shortcut } => {
            Some(json!(widget_settings::default_values(&toggle_shortcut)))
        }
        Rule::ResourceDefaults => Some(json!(widget_settings::resource_default_values())),
        Rule::UpdateDefaults {
            is_development_build,
        } => Some(json!(widget_settings::update_default_values(
            is_development_build
        ))),
        Rule::Read {
            settings,
            is_development_build,
        } => Some(read(&settings, is_development_build)),
        Rule::Write { settings, change } => write(&settings, change),
        Rule::FrameDefaults { settings } => Some(json!(widget_frame::default_values(&settings))),
        Rule::Frame { settings, minimum } => {
            let size = widget_frame::size(&settings, minimum.size());
            Some(json!({
                "origin": widget_frame::saved_origin(&settings)
                    .map(|origin| json!({ "x": origin.x, "y": origin.y })),
                "size": { "width": size.width, "height": size.height },
                "sizeFollowsSessions": widget_frame::size_follows_sessions(&settings),
            }))
        }
        Rule::FrameWrites { change } => Some(change.writes()),
        Rule::FileText { settings } => {
            Some(json!(String::from_utf8(settings_file(settings)?).ok()?))
        }
        Rule::UnreadableFileName { file_name, at, id } => Some(json!(unreadable_file_name(
            &file_name,
            crate::engine_bridge::moment(at)?,
            id
        )?)),
        Rule::KeptAsideText { file_name } => Some(json!(
            crate::settings_pages::general::kept_aside(&file_name)
        )),
    }
}

/// A size as the app sends it.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct SizeForm {
    width: f64,
    height: f64,
}

impl SizeForm {
    const fn size(self) -> Size {
        Size::new(self.width, self.height)
    }
}

/// One change to where the widget stands.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum FrameChange {
    Origin { x: f64, y: f64 },
    Size { size: SizeForm, minimum: SizeForm },
    Reset,
}

impl FrameChange {
    /// Every key the change writes, by name.
    fn writes(self) -> Value {
        let writes = match self {
            Self::Origin { x, y } => widget_frame::save_origin(Point::new(x, y)).to_vec(),
            Self::Size { size, minimum } => {
                widget_frame::save_size(size.size(), minimum.size()).to_vec()
            }
            Self::Reset => widget_frame::reset_size().to_vec(),
        };
        let writes: BTreeMap<&str, JsonValue> = writes
            .into_iter()
            .map(|write| (write.key, write.value))
            .collect();
        json!(writes)
    }
}

/// One change a person or the app makes to a widget setting, spelled as the app sends it.
#[derive(Debug, Deserialize)]
#[serde(tag = "setting", rename_all = "camelCase")]
pub(crate) enum Change {
    Scale {
        scale: f64,
    },
    /// One of the switches, named by its key in the settings file.
    #[serde(rename_all = "camelCase")]
    Flag {
        key: String,
        is_on: bool,
    },
    #[serde(rename_all = "camelCase")]
    MenuBarIconShows {
        attention: String,
        is_shown: bool,
    },
    #[serde(rename_all = "camelCase")]
    MenuLists {
        attention: String,
        is_listed: bool,
    },
    MenuSessionsBeforeScrolling {
        count: usize,
    },
    SessionBlockOrder {
        blocks: Vec<String>,
    },
    TranscriptPollInterval {
        interval: Option<f64>,
    },
    ClosedSessionRetention {
        seconds: f64,
    },
    ToggleShortcut {
        text: Option<String>,
    },
    MenuBarIconStyle {
        style: String,
    },
    WaitingBeaconScope {
        scope: String,
    },
    SessionOrder {
        order: String,
    },
    ExtraFolders {
        source: String,
        paths: Vec<String>,
    },
    /// The `stored` of an option of `agentPrograms`.
    AgentProgram {
        source: String,
        stored: String,
    },
    /// The update check at launch, which a build never updated does not write.
    #[serde(rename_all = "camelCase")]
    ChecksForUpdatesOnLaunch {
        is_on: bool,
        is_development_build: bool,
    },
}

/// The switches a `Flag` change may turn: a key the app names must be one of these, so that a
/// change can never write a key this module does not own.
const FLAGS: [&str; 11] = [
    key::LOCKS_POSITION,
    key::LOCKS_SIZE,
    key::SHOWS_WIDGET,
    key::SHOWS_FULL_SCREEN_DOT,
    key::SHOWS_HEADLESS_RUNS,
    key::SHOWS_USAGE_LIMITS_IN_MENU,
    key::SHOWS_MACHINE_RESOURCES_IN_MENU,
    key::LISTS_SESSIONS_IN_MENU,
    key::RESOURCES_ENABLED,
    key::RESOURCES_IN_MENU,
    key::RESOURCES_IN_CARD,
];

/// What the file's widget keys mean, every one read the way the app draws it. Never refused: a
/// value that cannot be read is the default.
fn read(settings: &BTreeMap<String, JsonValue>, is_development_build: bool) -> Value {
    let attentions = |attentions: Vec<SessionAttention>| -> Vec<&str> {
        attentions.into_iter().map(SessionAttention::name).collect()
    };
    json!({
        "locksPosition": widget_settings::locks_position(settings),
        "locksSize": widget_settings::locks_size(settings),
        "closedSessionRetention": widget_settings::closed_session_retention(settings).seconds(),
        "transcriptPollInterval": widget_settings::transcript_poll_interval(settings),
        "scale": widget_settings::scale(settings),
        "toggleShortcut": widget_settings::toggle_shortcut_text(settings),
        "menuBarIconStyle": widget_settings::menu_bar_icon_style(settings).name(),
        "showsWidget": widget_settings::shows_widget(settings),
        "showsFullScreenDot": widget_settings::shows_full_screen_dot(settings),
        "waitingBeaconScope": widget_settings::waiting_beacon_scope(settings).name(),
        "showsHeadlessRuns": widget_settings::shows_headless_runs(settings),
        "menuBarIconAttentions": attentions(widget_settings::menu_bar_icon_attentions(settings)),
        "showsUsageLimitsInMenu": widget_settings::shows_usage_limits_in_menu(settings),
        "showsMachineResourcesInMenu": widget_settings::shows_machine_resources_in_menu(settings),
        "listsSessionsInMenu": widget_settings::lists_sessions_in_menu(settings),
        "menuSessionAttentions": attentions(widget_settings::menu_session_attentions(settings)),
        "menuSessionsBeforeScrolling": widget_settings::menu_sessions_before_scrolling(settings),
        "sessionOrder": widget_settings::session_order(settings).name(),
        "sessionBlockOrder": widget_settings::session_block_order(settings)
            .into_iter()
            .map(SessionBlock::name)
            .collect::<Vec<_>>(),
        "claudeFolders": widget_settings::extra_agent_folders(settings, AgentSource::Claude),
        "codexFolders": widget_settings::extra_agent_folders(settings, AgentSource::Codex),
        "claudeProgram": widget_settings::agent_program(settings, AgentSource::Claude),
        "codexProgram": widget_settings::agent_program(settings, AgentSource::Codex),
        "watchesResources": widget_settings::watches_resources(settings),
        "showsResourcesInMenu": widget_settings::shows_resources_in_menu(settings),
        "showsResourcesInCard": widget_settings::shows_resources_in_card(settings),
        "checksForUpdatesOnLaunch":
            widget_settings::checks_for_updates_on_launch(settings, is_development_build),
    })
}

/// The one value a change puts into the file, with the setting it announces, or `null` when it
/// writes nothing — a scale already at that size, the icon left counting no state. A change
/// naming something this core does not know is refused.
fn write(settings: &BTreeMap<String, JsonValue>, change: Change) -> Option<Value> {
    let written = match change {
        Change::Scale { scale } => widget_settings::set_scale(settings, scale),
        Change::Flag { key, is_on } => {
            let key = FLAGS.into_iter().find(|flag| *flag == key)?;
            Some(widget_settings::set_flag(key, is_on))
        }
        Change::MenuBarIconShows {
            attention,
            is_shown,
        } => widget_settings::set_menu_bar_icon_shows(
            settings,
            SessionAttention::named(&attention)?,
            is_shown,
        ),
        Change::MenuLists {
            attention,
            is_listed,
        } => Some(widget_settings::set_menu_lists(
            settings,
            SessionAttention::named(&attention)?,
            is_listed,
        )),
        Change::MenuSessionsBeforeScrolling { count } => {
            Some(widget_settings::set_menu_sessions_before_scrolling(count))
        }
        Change::SessionBlockOrder { blocks } => {
            let names: Vec<&str> = blocks.iter().map(String::as_str).collect();
            Some(widget_settings::set_session_block_order(
                &SessionBlock::normalized(&names),
            ))
        }
        Change::TranscriptPollInterval { interval } => {
            Some(widget_settings::set_transcript_poll_interval(interval))
        }
        Change::ClosedSessionRetention { seconds } => {
            Some(widget_settings::set_closed_session_retention(
                ClosedSessionRetention::from_seconds(seconds),
            ))
        }
        Change::ToggleShortcut { text } => {
            Some(widget_settings::set_toggle_shortcut(text.as_deref()))
        }
        Change::MenuBarIconStyle { style } => Some(widget_settings::set_menu_bar_icon_style(
            MenuBarIconStyle::named(&style)?,
        )),
        Change::WaitingBeaconScope { scope } => Some(widget_settings::set_waiting_beacon_scope(
            WaitingBeaconScope::named(&scope)?,
        )),
        Change::SessionOrder { order } => Some(widget_settings::set_session_order(
            SessionOrder::named(&order)?,
        )),
        Change::ExtraFolders { source, paths } => {
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            Some(widget_settings::set_extra_folders(
                AgentSource::named(&source)?,
                &paths,
            ))
        }
        Change::AgentProgram { source, stored } => Some(widget_settings::set_agent_program(
            AgentSource::named(&source)?,
            &stored,
        )),
        Change::ChecksForUpdatesOnLaunch {
            is_on,
            is_development_build,
        } => widget_settings::set_checks_for_updates_on_launch(is_on, is_development_build),
    };
    Some(written.map_or(Value::Null, |write| written_json(&write)))
}

pub(crate) fn written_json(write: &SettingWrite) -> Value {
    json!({
        "key": write.key,
        "value": write.value,
        "announces": widget_settings::announced_setting(write.key).map(setting_name),
    })
}

/// The setting's name as the app's `WidgetSetting` spells it.
const fn setting_name(setting: WidgetSetting) -> &'static str {
    match setting {
        WidgetSetting::InteractionLocks => "interactionLocks",
        WidgetSetting::ClosedSessionRetention => "closedSessionRetention",
        WidgetSetting::TranscriptPollInterval => "transcriptPollInterval",
        WidgetSetting::Theme => "theme",
        WidgetSetting::Scale => "scale",
        WidgetSetting::ToggleShortcut => "toggleShortcut",
        WidgetSetting::RowLayout => "rowLayout",
        WidgetSetting::MenuBarIcon => "menuBarIcon",
        WidgetSetting::MenuSessions => "menuSessions",
        WidgetSetting::SessionOrder => "sessionOrder",
        WidgetSetting::HeadlessRuns => "headlessRuns",
        WidgetSetting::AgentFolders => "agentFolders",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;

    fn ask(question: &Value) -> Option<Value> {
        let answer = query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    fn write(settings: &Value, change: &Value) -> Option<Value> {
        ask(&json!({ "op": "widgetSettingRule",
            "rule": { "rule": "write", "settings": settings, "change": change } }))
    }

    #[test]
    fn a_file_that_is_read_can_be_written_however_deep() {
        let file = |levels: usize| {
            format!(
                "{{\"a\":{}{}}}",
                "[".repeat(levels - 1),
                "]".repeat(levels - 1)
            )
        };
        let read = |text: &str| {
            let answer =
                crate::engine_bridge::query_about(br#"{"op":"readSettingsFile"}"#, text.as_bytes());
            serde_json::from_slice::<Value>(&answer.unwrap()).unwrap()["result"].clone()
        };
        let settings = read(&file(super::MOST_LEVELS));
        assert!(settings.is_object());
        for rule in ["fileText", "defaults", "read"] {
            let question = json!({ "op": "widgetSettingRule", "rule": {
                "rule": rule, "settings": settings, "toggleShortcut": "", "isDevelopmentBuild": false } });
            assert!(ask(&question).is_some(), "{rule}");
        }
        assert!(read(&file(super::MOST_LEVELS + 1)).is_null());
    }

    #[test]
    fn the_file_is_read_and_written_whole() {
        let read = |bytes: &[u8]| {
            let answer = crate::engine_bridge::query_about(br#"{"op":"readSettingsFile"}"#, bytes);
            serde_json::from_slice::<Value>(&answer.unwrap()).unwrap()["result"].clone()
        };
        let text = ask(&json!({ "op": "widgetSettingRule", "rule": {
            "rule": "fileText", "settings": { "widgetScale": 1.25, "lockWidgetSize": true } } }))
        .unwrap();
        assert_eq!(
            read(text.as_str().unwrap().as_bytes()),
            json!({ "widgetScale": 1.25, "lockWidgetSize": true })
        );
        assert_eq!(read(b"{}"), json!({}));
        assert_eq!(read(b"{"), Value::Null);
    }

    #[test]
    fn a_kept_file_is_named_from_the_apps_clock_and_id() {
        // 2026-12-07T02:27:29.9Z, in seconds since 2001 as the app's encoder writes a date.
        let name = ask(&json!({ "op": "widgetSettingRule", "rule": {
            "rule": "unreadableFileName", "fileName": "settings.json", "at": 818_303_249.9,
            "id": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xab, 0xcd, 0xef, 0x0d, 0x0e, 0xff] } }));
        assert_eq!(
            name,
            Some(json!(
                "settings.json.unreadable-2026-12-07T02-27-29Z-00010203-0405-0607-0809-ABCDEF0D0EFF"
            ))
        );
    }

    #[test]
    fn the_window_names_the_file_that_was_kept_aside() {
        let text = ask(&json!({ "op": "widgetSettingRule",
            "rule": { "rule": "keptAsideText", "fileName": "settings.json.unreadable-1" } }));
        assert_eq!(
            text,
            Some(json!(
                "The settings file could not be read, so Agent Watch kept it as “settings.json.unreadable-1” and started a new one."
            ))
        );
    }

    #[test]
    fn a_fresh_file_reads_as_the_defaults_it_is_seeded_with() {
        let defaults = ask(&json!({ "op": "widgetSettingRule",
            "rule": { "rule": "defaults", "toggleShortcut": "opt+cmd+13" } }))
        .unwrap();
        assert_eq!(defaults["toggleWidgetShortcut"], "opt+cmd+13");
        let fresh =
            ask(&json!({ "op": "widgetSettingRule", "rule": { "rule": "read", "settings": {} } }))
                .unwrap();
        let seeded = ask(
            &json!({ "op": "widgetSettingRule", "rule": { "rule": "read", "settings": defaults } }),
        )
        .unwrap();
        // The file's own shortcut is the one thing a missing key and the seeded key say apart.
        assert_eq!(fresh["toggleShortcut"], Value::Null);
        assert_eq!(seeded["toggleShortcut"], "opt+cmd+13");
        let without_shortcut = |mut values: Value| {
            values.as_object_mut().unwrap().remove("toggleShortcut");
            values
        };
        assert_eq!(without_shortcut(fresh.clone()), without_shortcut(seeded));
        assert_eq!(fresh["closedSessionRetention"], 120.0);
        assert_eq!(
            fresh["menuSessionAttentions"],
            json!(["needsPerson", "done"])
        );
        assert_eq!(fresh["sessionBlockOrder"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn a_change_writes_one_key_and_announces_its_setting() {
        let written = write(
            &json!({}),
            &json!({ "setting": "flag", "key": "lockWidgetSize", "isOn": true }),
        );
        assert_eq!(
            written,
            Some(
                json!({ "key": "lockWidgetSize", "value": true, "announces": "interactionLocks" })
            )
        );
        let program = write(
            &json!({}),
            &json!({ "setting": "agentProgram", "source": "codex", "stored": "desktop" }),
        );
        assert_eq!(
            program,
            Some(json!({ "key": "codexProgram", "value": "desktop", "announces": null }))
        );
        // A value read only when next needed announces nothing.
        let shown = write(
            &json!({}),
            &json!({ "setting": "flag", "key": "showsWidget", "isOn": false }),
        );
        assert_eq!(shown.unwrap()["announces"], Value::Null);
        let folders = write(
            &json!({}),
            &json!({ "setting": "extraFolders", "source": "codex", "paths": ["/a", "/b"] }),
        );
        assert_eq!(
            folders,
            Some(
                json!({ "key": "codexFolders", "value": ["/a", "/b"], "announces": "agentFolders" })
            )
        );
    }

    #[test]
    fn the_widgets_frame_is_read_and_written_by_its_keys() {
        let rule = |rule: Value| ask(&json!({ "op": "widgetSettingRule", "rule": rule })).unwrap();
        let minimum = json!({ "width": 100.0, "height": 42.0 });
        let read = |settings: &Value| {
            rule(json!({ "rule": "frame", "settings": settings, "minimum": minimum }))
        };
        assert_eq!(
            read(&json!({})),
            json!({ "origin": null, "size": { "width": 340.0, "height": 84.0 },
                "sizeFollowsSessions": true })
        );
        let small = json!({ "width": 150.0, "height": 10.0 });
        let mut file = rule(json!({ "rule": "frameWrites",
            "change": { "kind": "size", "size": small, "minimum": minimum } }));
        let placed = rule(json!({ "rule": "frameWrites",
            "change": { "kind": "origin", "x": 5.0, "y": 6.0 } }));
        let keys = file.as_object_mut().unwrap();
        keys.extend(placed.as_object().unwrap().clone());
        assert_eq!(keys.len(), 5);
        assert_eq!(
            read(&file),
            json!({ "origin": { "x": 5.0, "y": 6.0 },
                "size": { "width": 150.0, "height": 42.0 }, "sizeFollowsSessions": false })
        );
        let reset = rule(json!({ "rule": "frameWrites", "change": { "kind": "reset" } }));
        assert_eq!(
            reset,
            rule(json!({ "rule": "frameDefaults", "settings": {} }))
        );
    }

    #[test]
    fn a_build_never_updated_neither_checks_nor_writes_the_check() {
        let read = |development: bool| {
            ask(&json!({ "op": "widgetSettingRule", "rule": { "rule": "read",
                "settings": { "checkForUpdatesOnLaunch": true }, "isDevelopmentBuild": development } }))
            .unwrap()["checksForUpdatesOnLaunch"]
                .clone()
        };
        assert_eq!(read(false), true);
        assert_eq!(read(true), false);
        let change = |development: bool| {
            json!({ "setting": "checksForUpdatesOnLaunch", "isOn": false,
                "isDevelopmentBuild": development })
        };
        assert_eq!(write(&json!({}), &change(true)), Some(Value::Null));
        assert_eq!(
            write(&json!({}), &change(false)),
            Some(json!({ "key": "checkForUpdatesOnLaunch", "value": false, "announces": null }))
        );
    }

    #[test]
    fn a_change_that_moves_nothing_writes_nothing() {
        let at_double = json!({ "widgetScale": 2.0 });
        assert_eq!(
            write(&at_double, &json!({ "setting": "scale", "scale": 2.4 })),
            Some(Value::Null)
        );
        let one_state = json!({ "menuBarIconAttentions": ["done"] });
        let last = json!({ "setting": "menuBarIconShows", "attention": "done", "isShown": false });
        assert_eq!(write(&one_state, &last), Some(Value::Null));
    }

    #[test]
    fn a_change_naming_what_the_core_does_not_own_is_refused() {
        for change in [
            json!({ "setting": "flag", "key": "theme", "isOn": true }),
            json!({ "setting": "sessionOrder", "order": "byMood" }),
            json!({ "setting": "menuLists", "attention": "asleep", "isListed": true }),
            json!({ "setting": "extraFolders", "source": "gemini", "paths": [] }),
        ] {
            assert_eq!(write(&json!({}), &change), None, "{change}");
        }
    }
}
