//! The settings file and the themes, read when the app starts and again after each write of the
//! settings window: `settings.json` and the `Themes` folder in the support folder, as Swift's
//! `PreferenceFile` and `ThemeStore` keep them. Every reading is the core's (`widget_settings`,
//! `widget_row`, `theme_store`); this module only reads the bytes, and `settings_file` of
//! `windows-app` writes them. A file that does not read as settings is read as no settings and
//! left as it is.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use agent_watch_core::geometry::Size;
use agent_watch_core::session::SessionAttention;
use agent_watch_core::settings_file::read_settings;
use agent_watch_core::settings_window::row_layout_writes;
use agent_watch_core::theme::{Look, Theme, ThemeMode};
use agent_watch_core::theme_store::{self, ThemeShelf};
use agent_watch_core::virtual_key_shortcut::{self, VirtualKeyShortcut};
use agent_watch_core::widget_frame::{key as frame_key, saved_origin, size, size_follows_sessions};
use agent_watch_core::widget_row::{RowLayout, row_layout_from_settings};
use agent_watch_core::widget_settings::{
    self, ClosedSessionRetention, WaitingBeaconScope, closed_session_retention,
    lists_sessions_in_menu, locks_position, locks_size, menu_bar_icon_attentions,
    menu_session_attentions, scale, session_block_order, session_order, shows_full_screen_dot,
    shows_headless_runs, shows_widget, transcript_poll_interval, waiting_beacon_scope,
};
use agent_watch_core::{JsonValue, SessionBlock, SessionOrder};

use crate::style::WidgetStyle;

/// What the app goes by, as the settings file and the theme in use say it.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub layout: RowLayout,
    pub order: SessionOrder,
    pub blocks: Vec<SessionBlock>,
    pub retention: ClosedSessionRetention,
    pub shows_widget: bool,
    /// How often a working session's transcript is read, or `None` when it is not read at all.
    pub transcript_poll: Option<Duration>,
    pub icon_attentions: Vec<SessionAttention>,
    pub menu_attentions: Vec<SessionAttention>,
    pub theme: Theme,
    /// `lockWidgetSize`: no edge lights up or resizes.
    pub locks_size: bool,
    /// `lockWidgetPosition`: a drag does not move the widget.
    pub locks_position: bool,
    /// Where the waiting beacon shows (`waitingBeaconScope`), or `None` while
    /// `showsFullScreenDot` is off.
    pub beacon: Option<WaitingBeaconScope>,
    /// The themes on offer and the files that are not themes, as the folder held them when this
    /// was read: what the Appearance page lists.
    pub shelf: ThemeShelf,
    /// The widget's shortcut (`toggleWidgetVirtualKeyShortcut`): the file's, or `Ctrl+Alt+W`
    /// when it holds none — none in a debug build, as Swift's development build has none, so
    /// that a copy under test never takes the installed copy's combination.
    pub toggle_shortcut: Option<VirtualKeyShortcut>,
    values: BTreeMap<String, JsonValue>,
}

/// What the settings file is given for every key it does not have, as Swift's `PreferenceDefaults`
/// gather it. The shortcut under the key Windows keeps it, and none in a debug build. The size is
/// left out: on Windows a size in the file is one a hand chose, and without it the width follows
/// the scale (`widget_size`); the place is written when the widget is first placed.
pub fn default_values(debug: bool) -> BTreeMap<String, JsonValue> {
    let shortcut = (!debug)
        .then(|| VirtualKeyShortcut::from_stored(virtual_key_shortcut::DEFAULT_TEXT))
        .flatten();
    let mut values = widget_settings::default_values("");
    values.remove(widget_settings::key::TOGGLE_SHORTCUT);
    values.extend(theme_store::default_values());
    values.extend(widget_settings::resource_default_values());
    values.extend(widget_settings::update_default_values(debug));
    values.extend(
        row_layout_writes(&RowLayout::standard())
            .into_iter()
            .chain([virtual_key_shortcut::set_shortcut(shortcut)])
            .map(|write| (write.key.to_owned(), write.value)),
    );
    values
}

impl Settings {
    /// The settings of the support folder `folder`; any file missing or unreadable counts as
    /// none, so the app starts as a fresh install would.
    pub fn load(folder: &Path) -> Self {
        let (values, shelf) = Self::read(folder);
        Self::from_values(values.unwrap_or_default(), &shelf)
    }

    /// These settings read again from `folder`. A settings file that is missing or unreadable now
    /// leaves the values as they are, as on macOS: it says nothing about what the person chose.
    pub fn reloaded(&self, folder: &Path) -> Self {
        let (values, themes) = Self::read(folder);
        Self::from_values(values.unwrap_or_else(|| self.values.clone()), &themes)
    }

    /// The settings file's values, or `None` when it is missing or unreadable, and the themes on
    /// offer, as the support folder `folder` holds them now.
    pub fn read(folder: &Path) -> (Option<BTreeMap<String, JsonValue>>, ThemeShelf) {
        let values = std::fs::read(folder.join("settings.json"))
            .ok()
            .and_then(|bytes| read_settings(&bytes));
        let themes: Vec<(String, Vec<u8>)> = std::fs::read_dir(folder.join("Themes"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        let name = entry.file_name().into_string().ok()?;
                        let bytes = std::fs::read(entry.path()).ok()?;
                        Some((name, bytes))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let shelf = ThemeShelf::load(
            themes
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        );
        (values, shelf)
    }

    /// A fresh install's: no file and only the built-in theme.
    pub fn standard() -> Self {
        Self::from_values(BTreeMap::new(), &ThemeShelf::default())
    }

    /// The settings these values name, with only the built-in theme.
    #[cfg(test)]
    pub fn from_values_for_test(values: BTreeMap<String, JsonValue>) -> Self {
        Self::from_values(values, &ThemeShelf::default())
    }

    fn from_values(values: BTreeMap<String, JsonValue>, shelf: &ThemeShelf) -> Self {
        Self {
            layout: row_layout_from_settings(&values),
            order: session_order(&values),
            blocks: session_block_order(&values),
            retention: closed_session_retention(&values),
            shows_widget: shows_widget(&values),
            transcript_poll: transcript_poll_interval(&values)
                .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()),
            icon_attentions: menu_bar_icon_attentions(&values),
            menu_attentions: menu_session_attentions(&values),
            theme: shelf.theme(&values),
            locks_size: locks_size(&values),
            locks_position: locks_position(&values),
            beacon: shows_full_screen_dot(&values).then(|| waiting_beacon_scope(&values)),
            shelf: shelf.clone(),
            toggle_shortcut: virtual_key_shortcut::shortcut(&values, !cfg!(debug_assertions)),
            values,
        }
    }

    /// The file's values as they were read: what a write that changes a list starts from, as the
    /// core's setters take it.
    pub const fn values(&self) -> &BTreeMap<String, JsonValue> {
        &self.values
    }

    /// `checksForUpdatesOnLaunch`: the app looks for an update by itself; never in a copy that is
    /// never updated, one Velopack did not install.
    pub fn checks_for_updates(&self, never_updated: bool) -> bool {
        agent_watch_core::widget_settings::checks_for_updates_on_launch(&self.values, never_updated)
    }

    /// `listsSessionsInMenu`: the icon's menu lists sessions at all.
    pub fn lists_sessions(&self) -> bool {
        lists_sessions_in_menu(&self.values)
    }

    /// `showsHeadlessRuns`: headless runs have rows, lines and counts (ADR-0021).
    pub fn shows_headless_runs(&self) -> bool {
        shows_headless_runs(&self.values)
    }

    /// `resources.enabled`: the app reads what the agents use.
    pub fn watches_resources(&self) -> bool {
        agent_watch_core::widget_settings::watches_resources(&self.values)
    }

    /// `resources.showsInMenu`: the agents' figure beside the menu's summary, while watching.
    pub fn shows_resources_in_menu(&self) -> bool {
        agent_watch_core::widget_settings::shows_resources_in_menu(&self.values)
    }

    /// `resources.showsInCard`: the session's figures in its hover card, while watching.
    pub fn shows_resources_in_card(&self) -> bool {
        agent_watch_core::widget_settings::shows_resources_in_card(&self.values)
    }

    /// `showsUsageLimitsInMenu`: the accounts' limits as a line of the icon's menu, off until
    /// asked for.
    pub fn shows_usage_limits_in_menu(&self) -> bool {
        agent_watch_core::widget_settings::shows_usage_limits_in_menu(&self.values)
    }

    /// `showsMachineResourcesInMenu`: the PC's memory and CPU as a line of the icon's menu,
    /// while watching.
    pub fn shows_machine_resources_in_menu(&self) -> bool {
        agent_watch_core::widget_settings::shows_machine_resources_in_menu(&self.values)
    }

    /// Where the widget was left, as the file keeps it: the window's top-left corner in physical
    /// pixels (`place`).
    pub fn saved_place(&self) -> Option<(f64, f64)> {
        saved_origin(&self.values).map(|at| (at.x, at.y))
    }

    /// The widget's size in logical pixels, and whether its height follows the sessions
    /// (`size_follows_sessions`). A size in the file is the one a hand chose, no smaller than
    /// `minimum`; without one the widget is `standard_width` wide. Logical pixels, unlike the
    /// place: a size means the same on a screen of any scale.
    pub fn widget_size(&self, style: WidgetStyle) -> (Size, bool) {
        let minimum = style.minimum();
        let stored = [frame_key::WIDTH, frame_key::HEIGHT]
            .iter()
            .all(|key| matches!(self.values.get(*key), Some(JsonValue::Number(_))));
        let chosen = if stored {
            size(&self.values, minimum)
        } else {
            Size::new(style.standard_width(), minimum.height)
        };
        (chosen, size_follows_sessions(&self.values))
    }

    /// The widget's measures at the size the file names (`scale`), the nearest on offer.
    pub fn style(&self) -> WidgetStyle {
        WidgetStyle::new(scale(&self.values))
    }

    /// The theme's look for the mode the file names; in `auto`, the taskbar's.
    pub fn look(&self, system_is_dark: bool) -> &Look {
        self.theme.look(self.is_dark(system_is_dark))
    }

    pub fn is_dark(&self, system_is_dark: bool) -> bool {
        theme_store::is_dark(self.mode(), system_is_dark)
    }

    /// `themeMode`: light, dark, or the taskbar's.
    pub fn mode(&self) -> ThemeMode {
        theme_store::mode(&self.values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the system's temporary folder, removed when the test ends.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "agent-watch-settings-{name}-{}",
                std::process::id()
            ));
            std::fs::create_dir_all(folder.join("Themes")).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn no_file_is_a_fresh_install() {
        let scratch = Scratch::new("none");
        let settings = Settings::load(&scratch.0);
        assert_eq!(settings.layout, RowLayout::standard());
        assert_eq!(settings.order, SessionOrder::Arrival);
        assert!(settings.shows_widget);
        assert_eq!(settings.transcript_poll, Some(Duration::from_secs(5)));
        assert_eq!(settings.icon_attentions, SessionAttention::COUNTED.to_vec());
        assert_eq!(settings.theme, Theme::standard());
        assert!(settings.is_dark(true));
        assert!(!settings.is_dark(false));
    }

    #[test]
    fn the_file_and_a_theme_in_the_folder_are_read() {
        let scratch = Scratch::new("read");
        std::fs::write(
            scratch.0.join("Themes").join("night.json"),
            br##"{"name": "Night", "dark": {"background": "#102030"}}"##,
        )
        .unwrap();
        std::fs::write(
            scratch.0.join("settings.json"),
            br#"{"theme":"Night","themeMode":"dark","showsWidget":false,"closedSessionRetentionSeconds":0,"transcriptPollIntervalSeconds":0,"menuBarIconAttentions":["needsPerson","working"]}"#,
        )
        .unwrap();
        let settings = Settings::load(&scratch.0);
        assert_eq!(settings.theme.name, "Night");
        assert_eq!(settings.look(false).background, "#102030");
        assert!(!settings.shows_widget);
        assert_eq!(settings.retention, ClosedSessionRetention::Manual);
        assert_eq!(settings.transcript_poll, None, "0 turns reading off");
        assert_eq!(
            settings.icon_attentions,
            vec![SessionAttention::NeedsPerson, SessionAttention::Working]
        );
        assert_eq!(settings.mode(), ThemeMode::Dark);
        let names: Vec<&str> = settings
            .shelf
            .themes()
            .iter()
            .map(|theme| theme.name.as_str())
            .collect();
        assert_eq!(names, ["Default", "Night"]);
        assert!(settings.shelf.problems().is_empty());
    }

    /// A file in the themes folder that is not a theme is kept on the shelf as a problem, for the
    /// Appearance page to name; the theme in use is not touched by it.
    #[test]
    fn a_file_that_is_not_a_theme_is_kept_as_a_problem() {
        let scratch = Scratch::new("problem");
        std::fs::write(scratch.0.join("Themes").join("broken.json"), b"{not json").unwrap();
        let settings = Settings::load(&scratch.0);
        let problems: Vec<&str> = settings
            .shelf
            .problems()
            .iter()
            .map(|(file, _)| file.as_str())
            .collect();
        assert_eq!(problems, ["broken.json"]);
        assert_eq!(settings.theme, Theme::standard());
    }

    #[test]
    fn a_size_in_the_file_is_kept_and_without_one_the_widget_is_standard() {
        let fresh = Settings::standard();
        assert_eq!(fresh.style(), WidgetStyle::STANDARD);
        assert_eq!(
            fresh.widget_size(fresh.style()),
            (Size::new(380.0, 66.0), true)
        );
        assert!(!fresh.locks_size && !fresh.locks_position);
        assert_eq!(fresh.beacon, None);
        assert!(!fresh.shows_headless_runs(), "hidden until asked for");
        let values: BTreeMap<String, JsonValue> = values_of(&[
            ("widgetWidth", JsonValue::Number(520.0)),
            ("widgetHeight", JsonValue::Number(30.0)),
            ("lockWidgetSize", JsonValue::Bool(true)),
            ("showsFullScreenDot", JsonValue::Bool(true)),
            ("waitingBeaconScope", JsonValue::string("allModes")),
            ("showsHeadlessRuns", JsonValue::Bool(true)),
        ]);
        let chosen = Settings::from_values_for_test(values);
        // No key for following, and a size: the file of a version where a size meant for good.
        assert_eq!(
            chosen.widget_size(chosen.style()),
            (Size::new(520.0, 66.0), false)
        );
        assert!(chosen.locks_size && !chosen.locks_position);
        assert_eq!(chosen.beacon, Some(WaitingBeaconScope::AllModes));
        assert!(chosen.shows_headless_runs());
    }

    /// At twice the size a hand-chosen size under the new floor is drawn at the floor, and the
    /// width without a hand's choice widens to it; the file is not touched, so the size comes
    /// back as it was chosen at the standard size.
    #[test]
    fn a_larger_size_raises_the_floor_without_writing_it() {
        let values: BTreeMap<String, JsonValue> = values_of(&[
            ("widgetScale", JsonValue::Number(2.0)),
            ("widgetWidth", JsonValue::Number(300.0)),
            ("widgetHeight", JsonValue::Number(80.0)),
            ("widgetSizeFollowsSessions", JsonValue::Bool(false)),
        ]);
        let chosen = Settings::from_values_for_test(values);
        assert_eq!(chosen.style(), WidgetStyle::new(2.0));
        assert_eq!(
            chosen.widget_size(chosen.style()),
            (Size::new(400.0, 123.0), false)
        );
        let fresh =
            Settings::from_values_for_test(values_of(&[("widgetScale", JsonValue::Number(2.0))]));
        assert_eq!(
            fresh.widget_size(fresh.style()),
            (Size::new(400.0, 123.0), true)
        );
        let at = WidgetStyle::STANDARD;
        assert_eq!(chosen.widget_size(at).0, Size::new(300.0, 80.0));
    }

    fn values_of(pairs: &[(&str, JsonValue)]) -> BTreeMap<String, JsonValue> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn an_unreadable_file_is_no_settings_and_stays() {
        let scratch = Scratch::new("unreadable");
        let file = scratch.0.join("settings.json");
        std::fs::write(&file, b"not json").unwrap();
        let settings = Settings::load(&scratch.0);
        assert!(settings.shows_widget);
        assert_eq!(std::fs::read(&file).unwrap(), b"not json");
    }

    #[test]
    fn a_file_that_stops_reading_leaves_the_settings_as_they_are() {
        let scratch = Scratch::new("reloaded");
        let file = scratch.0.join("settings.json");
        std::fs::write(&file, br#"{"showsWidget": false, "fromALaterVersion": 7}"#).unwrap();
        let settings = Settings::load(&scratch.0);
        std::fs::write(&file, b"not json").unwrap();
        let broken = settings.reloaded(&scratch.0);
        assert!(!broken.shows_widget);
        assert_eq!(broken.values(), settings.values());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(settings.reloaded(&scratch.0).values(), settings.values());
        // A good edit is taken whole: a key it leaves out is the default again.
        std::fs::write(&file, b"{}").unwrap();
        assert!(settings.reloaded(&scratch.0).shows_widget);
    }
}
