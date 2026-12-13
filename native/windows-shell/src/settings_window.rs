//! The settings window's words and choices, as the core gives them, put into the window; and what
//! each of its controls writes into the settings file. The window itself is `ui/settings.slint`;
//! opening it, writing and applying a write are `main.rs`'s, which holds the app.

use agent_watch_core::JsonValue;
use agent_watch_core::settings_pages::{SIDEBAR, SettingsHistory, SettingsPage, general, widget};
use agent_watch_core::settings_window::order_title;
use agent_watch_core::widget_card::{transcript_interval_title, transcript_reading_summary};
use agent_watch_core::widget_frame::{key as frame_key, reset_size};
use agent_watch_core::widget_settings::{
    OFFERED_CLOSED_SESSION_RETENTIONS, OFFERED_TRANSCRIPT_POLL_INTERVALS, SettingWrite, key,
    set_closed_session_retention, set_flag, set_transcript_poll_interval,
};
use slint::{ModelRc, SharedString, VecModel};

use crate::settings::Settings;
use crate::ui::{SettingsWindow, SidebarEntry};

/// The pages Windows draws so far; the others stand greyed in the sidebar, and a link to one
/// is greyed too.
const DRAWN: [SettingsPage; 2] = [SettingsPage::General, SettingsPage::Widget];

/// Whether Windows draws `page`.
pub fn is_drawn(page: SettingsPage) -> bool {
    DRAWN.contains(&page)
}

/// The page a link of the Widget page opens: 0 Rows, 1 Order.
pub const fn link_target(index: i32) -> Option<SettingsPage> {
    match index {
        0 => Some(SettingsPage::Rows),
        1 => Some(SettingsPage::Order),
        _ => None,
    }
}

/// Which page the window's right side shows, as `ui/settings.slint` numbers them.
const fn page_shown(page: SettingsPage) -> i32 {
    match page {
        SettingsPage::Widget => 1,
        _ => 0,
    }
}

/// A switch of the General page, as the window numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    ShowsWidget,
    LocksPosition,
    LocksSize,
    ShowsHeadlessRuns,
}

impl Switch {
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::ShowsWidget),
            1 => Some(Self::LocksPosition),
            2 => Some(Self::LocksSize),
            3 => Some(Self::ShowsHeadlessRuns),
            _ => None,
        }
    }

    /// What turning it writes. The widget's own switch is `main.rs`'s: it shows or hides the
    /// widget as the icon's menu does, which writes the same key.
    pub fn write(self, is_on: bool) -> SettingWrite {
        let key = match self {
            Self::ShowsWidget => key::SHOWS_WIDGET,
            Self::LocksPosition => key::LOCKS_POSITION,
            Self::LocksSize => key::LOCKS_SIZE,
            Self::ShowsHeadlessRuns => key::SHOWS_HEADLESS_RUNS,
        };
        set_flag(key, is_on)
    }
}

/// The retention chosen at `index` of the offered ones.
pub fn retention_write(index: i32) -> Option<SettingWrite> {
    let retention = OFFERED_CLOSED_SESSION_RETENTIONS.get(usize::try_from(index).ok()?)?;
    Some(set_closed_session_retention(*retention))
}

/// The interval chosen at `index` of the offered ones.
pub fn transcript_write(index: i32) -> Option<SettingWrite> {
    let interval = OFFERED_TRANSCRIPT_POLL_INTERVALS.get(usize::try_from(index).ok()?)?;
    Some(set_transcript_poll_interval(*interval))
}

/// `Reset Size`: the core's return to following the sessions, at the width a fresh widget has on
/// Windows rather than the core's 340: the reset gives the widget a fresh install had.
pub fn reset_size_writes() -> [SettingWrite; 3] {
    reset_size().map(|write| {
        if write.key == frame_key::WIDTH {
            SettingWrite {
                key: frame_key::WIDTH,
                value: JsonValue::Number(crate::edges::STANDARD_WIDTH),
            }
        } else {
            write
        }
    })
}

/// The sidebar's page at `index`, when Windows draws it.
pub fn page_at(index: i32) -> Option<SettingsPage> {
    let page = *SIDEBAR.get(usize::try_from(index).ok()?)?;
    is_drawn(page).then_some(page)
}

/// Where a choice stands among the offered ones, or -1 for a value a hand wrote that is not
/// among them: the list then shows none, as a picker on macOS does.
fn index_of<T: PartialEq>(offered: &[T], value: &T) -> i32 {
    offered
        .iter()
        .position(|candidate| candidate == value)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

fn strings(texts: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        texts
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The words that never change, said once when the window is made.
pub fn label(window: &SettingsWindow) {
    window.set_pages(ModelRc::new(VecModel::from(
        SIDEBAR
            .iter()
            .map(|page| SidebarEntry {
                title: page.title().into(),
                enabled: DRAWN.contains(page),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_widget_heading("Widget".into());
    window.set_show_widget_text(general::SHOW_WIDGET.into());
    window.set_lock_position_text(general::LOCK_POSITION.into());
    window.set_lock_position_help(general::LOCK_POSITION_HELP.into());
    window.set_lock_size_text(general::LOCK_SIZE.into());
    window.set_lock_size_help(general::LOCK_SIZE_HELP.into());
    window.set_reset_position_text(general::RESET_POSITION.into());
    window.set_reset_size_text(general::RESET_SIZE.into());
    window.set_headless_heading(general::HEADLESS_RUNS.into());
    window.set_show_headless_text(general::SHOW_HEADLESS_RUNS.into());
    window.set_headless_footnote(general::HEADLESS_RUNS_FOOTNOTE.into());
    window.set_closed_heading(general::CLOSED_SESSIONS.into());
    window.set_retention_titles(strings(
        OFFERED_CLOSED_SESSION_RETENTIONS
            .iter()
            .map(|retention| retention.title()),
    ));
    window.set_transcripts_heading(general::TRANSCRIPTS.into());
    window.set_read_transcripts_text(general::READ_TRANSCRIPTS.into());
    window.set_transcript_titles(strings(
        OFFERED_TRANSCRIPT_POLL_INTERVALS
            .iter()
            .map(|interval| transcript_interval_title(*interval)),
    ));
    window.set_sample_footnote(widget::SAMPLE_FOOTNOTE.into());
    window.set_rows_title(SettingsPage::Rows.title().into());
    window.set_order_title(SettingsPage::Order.title().into());
    window.set_rows_enabled(is_drawn(SettingsPage::Rows));
    window.set_order_enabled(is_drawn(SettingsPage::Order));
}

/// What the window shows of the app as it now is: the page, and every control as the settings
/// file says, so a write that failed puts its control back.
pub struct Shown<'a> {
    pub history: &'a SettingsHistory,
    pub settings: &'a Settings,
    /// Whether the widget is on: not hidden from the icon's menu or this window. An empty
    /// widget that is on stays away until a session comes, so this is not "on the screen".
    pub widget_on: bool,
    pub is_reading: bool,
    pub faulted_sessions: usize,
}

pub fn fill(window: &SettingsWindow, shown: &Shown<'_>) {
    let page = shown.history.page();
    window.set_selected(index_of(&SIDEBAR, &page.parent()));
    window.set_page_title(page.title().into());
    window.set_page_shown(page_shown(page));
    window.set_can_go_back(shown.history.can_go_back());
    window.set_can_go_forward(shown.history.can_go_forward());
    let settings = shown.settings;
    window.set_shows_widget(shown.widget_on);
    window.set_locks_position(settings.locks_position);
    window.set_locks_size(settings.locks_size);
    window.set_shows_headless_runs(settings.shows_headless_runs());
    window.set_retention_index(index_of(
        &OFFERED_CLOSED_SESSION_RETENTIONS,
        &settings.retention,
    ));
    let seconds = settings.transcript_poll.map(|poll| poll.as_secs_f64());
    window.set_transcript_index(index_of(&OFFERED_TRANSCRIPT_POLL_INTERVALS, &seconds));
    window.set_transcript_summary(
        transcript_reading_summary(seconds, shown.is_reading, shown.faulted_sessions).into(),
    );
    let rows = widget::rows_detail(&settings.layout);
    window.set_rows_label(widget::link_label(SettingsPage::Rows.title(), &rows).into());
    window.set_rows_detail(rows.into());
    let order = order_title(settings.order);
    window.set_order_label(widget::link_label(SettingsPage::Order.title(), order).into());
    window.set_order_detail(order.into());
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use agent_watch_core::widget_settings::ClosedSessionRetention;

    use super::*;

    #[test]
    fn each_switch_writes_its_own_key() {
        let keys: Vec<&str> = (0..4)
            .filter_map(Switch::from_index)
            .map(|switch| switch.write(true).key)
            .collect();
        assert_eq!(
            keys,
            [
                key::SHOWS_WIDGET,
                key::LOCKS_POSITION,
                key::LOCKS_SIZE,
                key::SHOWS_HEADLESS_RUNS
            ]
        );
        assert_eq!(Switch::from_index(4), None);
        assert_eq!(Switch::LocksSize.write(false).value, JsonValue::Bool(false));
    }

    #[test]
    fn a_choice_writes_the_offered_value_and_nothing_out_of_range() {
        assert_eq!(
            retention_write(2).map(|write| write.value),
            Some(JsonValue::Number(0.0))
        );
        assert_eq!(
            transcript_write(3).map(|write| write.value),
            Some(JsonValue::Number(0.0))
        );
        assert_eq!(
            transcript_write(0).map(|write| write.value),
            Some(JsonValue::Number(3.0))
        );
        assert_eq!(retention_write(-1), None);
        assert_eq!(transcript_write(4), None);
    }

    #[test]
    fn reset_size_returns_the_width_of_a_fresh_widget_and_follows_the_sessions() {
        let settings = Settings::from_values_for_test(
            reset_size_writes()
                .into_iter()
                .map(|write| (write.key.to_owned(), write.value))
                .collect(),
        );
        let (size, follows) =
            settings.widget_size(crate::edges::STANDARD_WIDTH, crate::edges::MINIMUM);
        assert!((size.width - crate::edges::STANDARD_WIDTH).abs() < f64::EPSILON);
        assert!(follows);
    }

    #[test]
    fn only_a_drawn_page_is_opened_from_the_sidebar() {
        assert_eq!(page_at(0), Some(SettingsPage::General));
        assert_eq!(page_at(1), None);
        assert_eq!(page_at(7), Some(SettingsPage::Widget));
        assert_eq!(page_at(-1), None);
        assert_eq!(page_at(99), None);
    }

    #[test]
    fn the_widget_pages_links_open_rows_and_order_and_the_page_shows_on_the_right() {
        assert_eq!(link_target(0), Some(SettingsPage::Rows));
        assert_eq!(link_target(1), Some(SettingsPage::Order));
        assert_eq!(link_target(2), None);
        assert_eq!(page_shown(SettingsPage::General), 0);
        assert_eq!(page_shown(SettingsPage::Widget), 1);
    }

    #[test]
    fn a_value_written_by_hand_is_not_among_the_offered_ones() {
        let offered = Settings::from_values_for_test(BTreeMap::from([(
            key::CLOSED_SESSION_RETENTION.to_owned(),
            JsonValue::Number(600.0),
        )]));
        assert_eq!(
            index_of(&OFFERED_CLOSED_SESSION_RETENTIONS, &offered.retention),
            1
        );
        assert_eq!(
            index_of(
                &OFFERED_CLOSED_SESSION_RETENTIONS,
                &ClosedSessionRetention::After(300.0)
            ),
            -1
        );
    }
}
