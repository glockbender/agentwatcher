//! The settings file and the themes, read once when the app starts: `settings.json` and the
//! `Themes` folder in the support folder, as Swift's `PreferenceFile` and `ThemeStore` keep them.
//! Every reading is the core's (`widget_settings`, `widget_row`, `theme_store`); this module only
//! reads the bytes. Nothing is written: until the settings window comes, a person changes the
//! file by hand and starts the app again. A file that does not read as settings is read as no
//! settings and left as it is.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use agent_watch_core::session::SessionAttention;
use agent_watch_core::settings_file::read_settings;
use agent_watch_core::theme::{Look, Theme};
use agent_watch_core::theme_store::{self, ThemeShelf};
use agent_watch_core::widget_frame::saved_origin;
use agent_watch_core::widget_row::{RowLayout, row_layout_from_settings};
use agent_watch_core::widget_settings::{
    ClosedSessionRetention, closed_session_retention, menu_bar_icon_attentions,
    menu_session_attentions, session_block_order, session_order, shows_widget,
    transcript_poll_interval,
};
use agent_watch_core::{JsonValue, SessionBlock, SessionOrder};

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
    values: BTreeMap<String, JsonValue>,
}

impl Settings {
    /// The settings of the support folder `folder`; any file missing or unreadable counts as
    /// none, so the app starts as a fresh install would.
    pub fn load(folder: &Path) -> Self {
        let values = std::fs::read(folder.join("settings.json"))
            .ok()
            .and_then(|bytes| read_settings(&bytes))
            .unwrap_or_default();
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
        Self::from_values(values, &shelf)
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
            values,
        }
    }

    /// Where the widget was left, as the file keeps it: the window's top-left corner in physical
    /// pixels (`place`).
    pub fn saved_place(&self) -> Option<(f64, f64)> {
        saved_origin(&self.values).map(|at| (at.x, at.y))
    }

    /// The theme's look for the mode the file names; in `auto`, the taskbar's.
    pub fn look(&self, system_is_dark: bool) -> &Look {
        self.theme.look(self.is_dark(system_is_dark))
    }

    pub fn is_dark(&self, system_is_dark: bool) -> bool {
        theme_store::is_dark(theme_store::mode(&self.values), system_is_dark)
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
}
