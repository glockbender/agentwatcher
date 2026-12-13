//! The settings of the widget, the menu, the icon, the resources and the update check, asked of
//! a table of values rather than of a file on disk.
//!
//! The cases named as in Swift are `WidgetSettingsStoreTests` and the first case of
//! `ResourceMonitorTests`. Swift's store writes into the file and calls `onChange`; here a
//! setter answers with the value it writes, the test puts it into the table, and
//! `announced_setting` names what a write of that key announces. A fresh store in Swift reads
//! an empty file, as an empty table does here. The case that a fresh install toggles the
//! widget with `⌥⌘W` stays in Swift: what the stored text means is a macOS key code. The cases
//! after them exist only here.

#![expect(
    clippy::float_cmp,
    reason = "a setting must come back exactly as written: a size a hair off is a write on every \
              frame of a drag"
)]

use std::collections::BTreeMap;

use agent_watch_core::settings_file::{number, seed, strings};
use agent_watch_core::widget_settings::{
    ClosedSessionRetention, DEFAULT_CLOSED_SESSION_RETENTION, DEFAULT_TRANSCRIPT_POLL_INTERVAL,
    MAXIMUM_SCALE, MENU_SESSIONS_BEFORE_SCROLLING, MINIMUM_SCALE, MenuBarIconStyle,
    NO_TOGGLE_SHORTCUT, OFFERED_CLOSED_SESSION_RETENTIONS, SettingWrite, WaitingBeaconScope,
    WidgetSetting, announced_setting, checks_for_updates_on_launch, closed_session_retention,
    default_values, extra_agent_folders, key, lists_sessions_in_menu, locks_position, locks_size,
    menu_bar_icon_attentions, menu_bar_icon_style, menu_session_attentions,
    menu_sessions_before_scrolling, offered_scales, points, resource_default_values, scale,
    session_block_order, session_order, set_checks_for_updates_on_launch,
    set_closed_session_retention, set_extra_folders, set_flag, set_menu_bar_icon_shows,
    set_menu_bar_icon_style, set_menu_lists, set_menu_sessions_before_scrolling, set_scale,
    set_session_block_order, set_session_order, set_toggle_shortcut, set_transcript_poll_interval,
    set_waiting_beacon_scope, shows_full_screen_dot, shows_headless_runs,
    shows_machine_resources_in_menu, shows_resources_in_card, shows_resources_in_menu,
    shows_usage_limits_in_menu, shows_widget, toggle_shortcut_text, transcript_poll_interval,
    update_default_values, waiting_beacon_scope, watches_resources,
};
use agent_watch_core::{AgentSource, JsonValue, SessionAttention, SessionBlock, SessionOrder};

type Settings = BTreeMap<String, JsonValue>;

use SessionAttention::{Done, NeedsPerson, Quiet, Working};

/// The settings file and what its writes announced, as Swift's store and its `onChange` see
/// them.
#[derive(Default)]
struct Store {
    settings: Settings,
    announced: Vec<WidgetSetting>,
}

impl Store {
    fn write(&mut self, write: SettingWrite) {
        if let Some(setting) = announced_setting(write.key) {
            self.announced.push(setting);
        }
        self.settings.insert(write.key.to_owned(), write.value);
    }

    /// A setter that may write nothing.
    fn write_if(&mut self, write: Option<SettingWrite>) {
        if let Some(write) = write {
            self.write(write);
        }
    }

    /// What `preferences.set` does when a test edits the file by hand.
    fn put(&mut self, key: &str, value: JsonValue) {
        self.settings.insert(key.to_owned(), value);
    }

    fn announced(&self, setting: WidgetSetting) -> usize {
        self.announced
            .iter()
            .filter(|announced| **announced == setting)
            .count()
    }

    /// The table as the next launch finds it: written as JSON text and read back.
    fn reopened(&self) -> Settings {
        let text = serde_json::to_vec(&JsonValue::Object(self.settings.clone()))
            .expect("a table of values");
        agent_watch_core::settings_file::read_settings(&text).expect("a settings file")
    }
}

fn words(values: &[&str]) -> JsonValue {
    JsonValue::Array(
        values
            .iter()
            .map(|value| JsonValue::string(value))
            .collect(),
    )
}

#[test]
fn nothing_is_locked_until_it_is_asked_for() {
    let store = Store::default();

    assert!(!locks_position(&store.settings));
    assert!(!locks_size(&store.settings));
}

#[test]
fn both_locks_are_persisted_independently() {
    let mut store = Store::default();

    store.write(set_flag(key::LOCKS_POSITION, true));

    assert!(locks_position(&store.settings));
    assert!(
        !locks_size(&store.settings),
        "locking the position must not also freeze the size"
    );

    store.write(set_flag(key::LOCKS_SIZE, true));
    store.write(set_flag(key::LOCKS_POSITION, false));

    assert!(!locks_position(&store.settings));
    assert!(locks_size(&store.settings));
}

#[test]
fn closed_sessions_are_retired_after_two_minutes_by_default() {
    assert_eq!(
        closed_session_retention(&Settings::new()),
        ClosedSessionRetention::After(DEFAULT_CLOSED_SESSION_RETENTION)
    );
}

#[test]
fn a_zero_retention_means_keep_until_dismissed() {
    let mut store = Store::default();

    store.write(set_closed_session_retention(ClosedSessionRetention::Manual));

    assert_eq!(
        closed_session_retention(&store.settings),
        ClosedSessionRetention::Manual
    );
    assert_eq!(closed_session_retention(&store.settings).seconds(), 0.0);
}

#[test]
fn a_chosen_retention_survives() {
    let mut store = Store::default();

    store.write(set_closed_session_retention(ClosedSessionRetention::After(
        600.0,
    )));

    assert_eq!(
        closed_session_retention(&store.reopened()),
        ClosedSessionRetention::After(600.0)
    );
}

#[test]
fn transcripts_are_read_every_five_seconds_until_asked_otherwise() {
    let mut store = Store::default();

    assert_eq!(
        transcript_poll_interval(&store.settings),
        Some(DEFAULT_TRANSCRIPT_POLL_INTERVAL)
    );

    store.write(set_transcript_poll_interval(Some(10.0)));
    assert_eq!(transcript_poll_interval(&store.settings), Some(10.0));
}

#[test]
fn reading_can_be_turned_off_entirely() {
    let mut store = Store::default();

    store.write(set_transcript_poll_interval(None));

    assert_eq!(transcript_poll_interval(&store.settings), None);
}

/// The only way a value out of range gets stored is an edited file. Reading a growing file ten
/// times a second because a number was mistyped is worse than not reading it.
#[test]
fn an_impossible_interval_is_treated_as_off_rather_than_clamped() {
    let mut store = Store::default();

    store.write(set_transcript_poll_interval(Some(0.1)));
    assert_eq!(transcript_poll_interval(&store.settings), None);

    store.write(set_transcript_poll_interval(Some(86_400.0)));
    assert_eq!(transcript_poll_interval(&store.settings), None);
}

#[test]
fn the_widget_is_drawn_at_its_tuned_size_until_asked_otherwise() {
    let mut store = Store::default();
    assert_eq!(scale(&store.settings), 1.0);

    store.write_if(set_scale(&store.settings, 1.5));

    assert_eq!(scale(&store.settings), 1.5);
}

/// Clamped rather than refused: a scale out of range still means larger or smaller.
#[test]
fn a_size_out_of_range_is_brought_back_into_it() {
    let mut store = Store::default();

    store.write_if(set_scale(&store.settings, 10.0));
    assert_eq!(scale(&store.settings), MAXIMUM_SCALE);

    store.write_if(set_scale(&store.settings, 0.1));
    assert_eq!(scale(&store.settings), MINIMUM_SCALE);
}

/// The slider is not the only writer: a stored size between two stops would draw a widget the
/// settings window then reports as a size it is not at.
#[test]
fn a_size_between_two_stops_is_moved_to_the_nearer_one() {
    let mut store = Store::default();

    store.write_if(set_scale(&store.settings, 1.07));
    assert!((scale(&store.settings) - 1.05).abs() < 0.0001);

    store.write_if(set_scale(&store.settings, 1.08));
    assert!((scale(&store.settings) - 1.1).abs() < 0.0001);
}

/// Every stop has to survive being stored and read back as itself, exactly: otherwise the
/// widget rebuilds on every frame of a drag that is standing still.
#[test]
fn every_size_on_offer_is_stored_as_itself() {
    let mut store = Store::default();

    for offered in offered_scales() {
        store.write_if(set_scale(&store.settings, offered));
        assert_eq!(
            scale(&store.reopened()),
            offered,
            "{offered} did not survive being written and read back"
        );
    }
}

/// A drag that stays on one tick mark must cost nothing.
#[test]
fn setting_the_size_it_already_has_tells_nobody() {
    let mut store = Store::default();

    for size in [1.5, 1.5, 1.51, 1.49, 9.0, MAXIMUM_SCALE] {
        store.write_if(set_scale(&store.settings, size));
    }

    assert_eq!(
        store.announced(WidgetSetting::Scale),
        2,
        "one for each size the widget actually changed to"
    );
}

#[test]
fn a_chosen_shortcut_survives() {
    let mut store = Store::default();

    store.write(set_toggle_shortcut(Some("ctrl+shift+96")));

    assert_eq!(
        toggle_shortcut_text(&store.reopened()),
        Some("ctrl+shift+96")
    );
}

/// Clearing has to be a state the file can hold, not the absence of a key: an absent key is how
/// a fresh install looks, and that one gets the default back.
#[test]
fn a_cleared_shortcut_stays_cleared() {
    let mut store = Store::default();
    assert_eq!(toggle_shortcut_text(&store.settings), None);

    store.write(set_toggle_shortcut(None));

    assert_eq!(
        toggle_shortcut_text(&store.reopened()),
        Some(NO_TOGGLE_SHORTCUT)
    );
}

#[test]
fn changing_the_shortcut_is_announced_so_it_can_be_registered_again() {
    let mut store = Store::default();

    store.write(set_toggle_shortcut(Some("ctrl+96")));
    store.write(set_toggle_shortcut(None));

    assert_eq!(store.announced(WidgetSetting::ToggleShortcut), 2);
}

/// Off until asked, and announced, because three places draw from the same answer.
#[test]
fn headless_runs_are_hidden_until_asked_and_the_change_is_announced() {
    let mut store = Store::default();

    assert!(!shows_headless_runs(&store.settings));
    store.write(set_flag(key::SHOWS_HEADLESS_RUNS, true));

    assert!(shows_headless_runs(&store.settings));
    assert_eq!(store.announced(WidgetSetting::HeadlessRuns), 1);
}

/// On, and for the two states where a person has a next move.
#[test]
fn the_menu_lists_sessions_that_need_you_or_are_done_until_asked_otherwise() {
    let settings = Settings::new();

    assert!(lists_sessions_in_menu(&settings));
    assert_eq!(menu_session_attentions(&settings), [NeedsPerson, Done]);
}

#[test]
fn menu_details_start_off_and_are_saved_independently() {
    let mut store = Store::default();
    assert!(!shows_usage_limits_in_menu(&store.settings));
    assert!(!shows_machine_resources_in_menu(&store.settings));

    store.write(set_flag(key::SHOWS_USAGE_LIMITS_IN_MENU, true));
    assert!(shows_usage_limits_in_menu(&store.reopened()));
    assert!(!shows_machine_resources_in_menu(&store.reopened()));

    store.write(set_flag(key::SHOWS_MACHINE_RESOURCES_IN_MENU, true));
    store.write(set_flag(key::SHOWS_USAGE_LIMITS_IN_MENU, false));
    let reopened = store.reopened();
    assert!(!shows_usage_limits_in_menu(&reopened));
    assert!(shows_machine_resources_in_menu(&reopened));
}

/// Two keys, so switching the list off keeps the states chosen for it.
#[test]
fn turning_the_list_off_keeps_the_states_chosen_for_it() {
    let mut store = Store::default();

    store.write(set_menu_lists(&store.settings, Working, true));
    store.write(set_menu_lists(&store.settings, Done, false));
    store.write(set_flag(key::LISTS_SESSIONS_IN_MENU, false));

    let reopened = store.reopened();
    assert!(!lists_sessions_in_menu(&reopened));
    assert_eq!(menu_session_attentions(&reopened), [NeedsPerson, Working]);
}

/// Stored in the order the icon reads them, so the file does not reorder itself with every
/// click.
#[test]
fn the_states_are_stored_by_name_in_reading_order() {
    let mut store = Store::default();

    store.write(set_menu_lists(&store.settings, Quiet, true));
    store.write(set_menu_lists(&store.settings, Working, true));

    assert_eq!(
        strings(&store.settings, key::MENU_SESSION_ATTENTIONS),
        Some(vec!["needsPerson", "working", "done", "quiet"])
    );
}

/// A name this version does not know is skipped rather than failing the whole list, and a
/// closed session is never listed (ADR-0002).
#[test]
fn a_name_this_version_cannot_list_is_left_out() {
    let mut store = Store::default();
    store.put(
        key::MENU_SESSION_ATTENTIONS,
        words(&["done", "sleeping", "closed"]),
    );

    assert_eq!(menu_session_attentions(&store.settings), [Done]);
}

#[test]
fn the_menu_shows_eight_sessions_before_its_list_scrolls() {
    let mut store = Store::default();
    assert_eq!(menu_sessions_before_scrolling(&store.settings), 8);

    store.write(set_menu_sessions_before_scrolling(12));

    assert_eq!(menu_sessions_before_scrolling(&store.reopened()), 12);
}

/// Out of range is still "more" or "fewer", so it is clamped rather than refused — from the
/// stepper and from an edited file alike, including a number no integer can hold.
#[test]
fn the_number_of_sessions_before_scrolling_stays_in_range() {
    let mut store = Store::default();
    let (lowest, highest) = (
        *MENU_SESSIONS_BEFORE_SCROLLING.start(),
        *MENU_SESSIONS_BEFORE_SCROLLING.end(),
    );

    store.write(set_menu_sessions_before_scrolling(1));
    assert_eq!(menu_sessions_before_scrolling(&store.settings), lowest);
    store.write(set_menu_sessions_before_scrolling(500));
    assert_eq!(menu_sessions_before_scrolling(&store.settings), highest);

    for (stored, read) in [(1e300, highest), (-4.0, lowest), (6.4, 6)] {
        store.put(
            key::MENU_SESSIONS_BEFORE_SCROLLING,
            JsonValue::Number(stored),
        );
        assert_eq!(
            menu_sessions_before_scrolling(&store.settings),
            read,
            "{stored}"
        );
    }
}

#[test]
fn changing_the_list_is_announced() {
    let mut store = Store::default();

    store.write(set_flag(key::LISTS_SESSIONS_IN_MENU, false));
    store.write(set_menu_lists(&store.settings, Quiet, true));
    store.write(set_menu_sessions_before_scrolling(10));

    assert_eq!(store.announced(WidgetSetting::MenuSessions), 3);
}

/// The sphere, counting every state, until a person picks otherwise.
#[test]
fn the_icon_is_a_sphere_of_every_state_until_asked_otherwise() {
    let settings = Settings::new();

    assert_eq!(menu_bar_icon_style(&settings), MenuBarIconStyle::Sphere);
    assert_eq!(
        menu_bar_icon_attentions(&settings),
        SessionAttention::COUNTED
    );
}

#[test]
fn the_icons_style_and_states_are_kept() {
    let mut store = Store::default();

    store.write(set_menu_bar_icon_style(MenuBarIconStyle::Counts));
    store.write_if(set_menu_bar_icon_shows(&store.settings, Quiet, false));
    store.write_if(set_menu_bar_icon_shows(&store.settings, Done, false));

    let reopened = store.reopened();
    assert_eq!(menu_bar_icon_style(&reopened), MenuBarIconStyle::Counts);
    assert_eq!(menu_bar_icon_attentions(&reopened), [NeedsPerson, Working]);
    assert_eq!(
        strings(&store.settings, key::MENU_BAR_ICON_ATTENTIONS),
        Some(vec!["needsPerson", "working"])
    );
}

/// Choosing what the icon counts must not change what the menu lists, or the other way round.
#[test]
fn the_icons_states_are_not_the_menus_states() {
    let mut store = Store::default();

    store.write_if(set_menu_bar_icon_shows(&store.settings, NeedsPerson, false));
    store.write(set_menu_lists(&store.settings, Quiet, true));

    assert_eq!(
        menu_session_attentions(&store.settings),
        [NeedsPerson, Done, Quiet]
    );
    assert_eq!(
        menu_bar_icon_attentions(&store.settings),
        [Working, Done, Quiet]
    );
}

/// The menu greys the last state, but the menu is not the only writer: the store refuses the
/// write too, and says nothing changed.
#[test]
fn the_last_state_cannot_be_taken_out_of_the_icon() {
    let mut store = Store::default();

    for attention in [Working, Done, Quiet, NeedsPerson] {
        store.write_if(set_menu_bar_icon_shows(&store.settings, attention, false));
    }

    assert_eq!(menu_bar_icon_attentions(&store.settings), [NeedsPerson]);
    assert_eq!(
        store.announced(WidgetSetting::MenuBarIcon),
        3,
        "a refused write was announced"
    );
}

/// An empty list or a name this version does not know may not leave the icon blank. The names
/// are the two styles taken out before any release.
#[test]
fn an_icon_file_this_version_cannot_read_still_draws_something() {
    let mut store = Store::default();
    for retired in ["pie", "appIcon"] {
        store.put(key::MENU_BAR_ICON_STYLE, JsonValue::string(retired));
        assert_eq!(
            menu_bar_icon_style(&store.settings),
            MenuBarIconStyle::Sphere,
            "{retired}"
        );
    }
    store.put(key::MENU_BAR_ICON_ATTENTIONS, words(&[]));
    assert_eq!(
        menu_bar_icon_attentions(&store.settings),
        SessionAttention::COUNTED
    );

    store.put(
        key::MENU_BAR_ICON_ATTENTIONS,
        words(&["done", "sleeping", "closed"]),
    );
    assert_eq!(menu_bar_icon_attentions(&store.settings), [Done]);
}

#[test]
fn the_widget_is_shown_on_a_fresh_install_and_then_as_it_was_left() {
    let mut store = Store::default();
    assert!(shows_widget(&store.settings));

    store.write(set_flag(key::SHOWS_WIDGET, false));

    assert!(!shows_widget(&store.reopened()));
}

#[test]
fn beacon_starts_off_and_keeps_the_previous_full_screen_dot_preference() {
    let mut store = Store::default();
    assert!(!shows_full_screen_dot(&store.settings));
    store.put(key::SHOWS_FULL_SCREEN_DOT, JsonValue::Bool(true));
    assert!(shows_full_screen_dot(&store.settings));
    store.write(set_flag(key::SHOWS_FULL_SCREEN_DOT, false));
    assert!(!shows_full_screen_dot(&store.settings));
}

#[test]
fn waiting_beacon_scope_survives_disabling_and_falls_back_for_old_preferences() {
    let mut store = Store::default();
    store.put(key::SHOWS_FULL_SCREEN_DOT, JsonValue::Bool(true));
    assert_eq!(
        waiting_beacon_scope(&store.settings),
        WaitingBeaconScope::FullScreenOnly
    );
    store.write(set_waiting_beacon_scope(WaitingBeaconScope::AllModes));
    store.write(set_flag(key::SHOWS_FULL_SCREEN_DOT, false));
    assert_eq!(
        waiting_beacon_scope(&store.reopened()),
        WaitingBeaconScope::AllModes
    );
    store.put(key::WAITING_BEACON_SCOPE, JsonValue::string("unknown"));
    assert_eq!(
        waiting_beacon_scope(&store.settings),
        WaitingBeaconScope::FullScreenOnly
    );
}

/// From `ResourceMonitorTests`: watching what the agents cost is off until a person turns it
/// on, and once it is, the menu shows the figure until told not to.
#[test]
fn it_is_off_until_a_person_turns_it_on() {
    let mut store = Store::default();

    assert!(!watches_resources(&store.settings));
    assert_eq!(
        resource_default_values().get(key::RESOURCES_ENABLED),
        Some(&JsonValue::Bool(false))
    );
    assert!(
        shows_resources_in_menu(&store.settings),
        "once it is on, the menu shows the figure until told not to"
    );

    store.write(set_flag(key::RESOURCES_ENABLED, true));
    store.write(set_flag(key::RESOURCES_IN_MENU, false));

    assert!(watches_resources(&store.settings));
    assert!(!shows_resources_in_menu(&store.settings));
}

// MARK: - Only here

/// The file a fresh install is given says what the app would have done without it: every key
/// written out reads as the fallback of a missing key.
#[test]
fn a_fresh_install_is_given_every_key_and_reads_as_it_would_without_them() {
    let empty = Settings::new();
    let mut seeded = Settings::new();
    seed(&mut seeded, &default_values("opt+cmd+13"));
    seed(&mut seeded, &resource_default_values());
    seed(&mut seeded, &update_default_values(false));
    let seeded = Store {
        settings: seeded,
        announced: Vec::new(),
    }
    .reopened();

    assert_eq!(seeded.len(), 25, "every key, once");
    for settings in [&empty, &seeded] {
        assert!(!locks_position(settings) && !locks_size(settings));
        assert_eq!(
            closed_session_retention(settings),
            ClosedSessionRetention::After(120.0)
        );
        assert_eq!(transcript_poll_interval(settings), Some(5.0));
        assert_eq!(scale(settings), 1.0);
        assert_eq!(menu_bar_icon_style(settings), MenuBarIconStyle::Sphere);
        assert_eq!(
            menu_bar_icon_attentions(settings),
            SessionAttention::COUNTED
        );
        assert!(lists_sessions_in_menu(settings));
        assert!(!shows_usage_limits_in_menu(settings));
        assert!(!shows_machine_resources_in_menu(settings));
        assert_eq!(menu_session_attentions(settings), [NeedsPerson, Done]);
        assert_eq!(menu_sessions_before_scrolling(settings), 8);
        assert_eq!(session_order(settings), SessionOrder::Arrival);
        assert_eq!(session_block_order(settings), SessionBlock::DEFAULT_ORDER);
        assert!(shows_widget(settings));
        assert!(!shows_full_screen_dot(settings));
        assert_eq!(
            waiting_beacon_scope(settings),
            WaitingBeaconScope::FullScreenOnly
        );
        assert!(!shows_headless_runs(settings));
        for source in AgentSource::ALL {
            assert_eq!(extra_agent_folders(settings, source), Vec::<String>::new());
        }
        assert!(!watches_resources(settings));
        assert!(shows_resources_in_menu(settings) && shows_resources_in_card(settings));
        assert!(checks_for_updates_on_launch(settings, false));
    }
    assert_eq!(toggle_shortcut_text(&seeded), Some("opt+cmd+13"));
}

/// The shortcut's default is the caller's to give: the Swift app's development build has none,
/// and its release build names a macOS key code.
#[test]
fn the_shortcut_written_for_a_fresh_install_is_the_callers() {
    assert_eq!(
        default_values(NO_TOGGLE_SHORTCUT).get(key::TOGGLE_SHORTCUT),
        Some(&JsonValue::string(""))
    );
}

/// A build that is never updated never looks for an update, whatever the file says, and a
/// switch there writes nothing.
#[test]
fn a_development_build_never_checks_for_updates() {
    let mut store = Store::default();
    assert_eq!(
        update_default_values(true).get(key::CHECKS_FOR_UPDATES_ON_LAUNCH),
        Some(&JsonValue::Bool(false))
    );

    store.write_if(set_checks_for_updates_on_launch(false, false));
    assert!(!checks_for_updates_on_launch(&store.settings, false));
    store.write_if(set_checks_for_updates_on_launch(true, true));
    assert!(!checks_for_updates_on_launch(&store.settings, false));

    store.put(key::CHECKS_FOR_UPDATES_ON_LAUNCH, JsonValue::Bool(true));
    assert!(!checks_for_updates_on_launch(&store.settings, true));
    assert!(checks_for_updates_on_launch(&store.settings, false));
}

/// What each key's write announces: one vocabulary, so the shell has one place that knows the
/// follow-up for every setting. A switch read only when next needed announces nothing.
#[test]
fn every_written_key_names_the_setting_it_changes() {
    for (written, setting) in [
        (key::LOCKS_POSITION, Some(WidgetSetting::InteractionLocks)),
        (key::LOCKS_SIZE, Some(WidgetSetting::InteractionLocks)),
        (
            key::CLOSED_SESSION_RETENTION,
            Some(WidgetSetting::ClosedSessionRetention),
        ),
        (
            key::TRANSCRIPT_POLL_INTERVAL,
            Some(WidgetSetting::TranscriptPollInterval),
        ),
        (key::SCALE, Some(WidgetSetting::Scale)),
        (key::TOGGLE_SHORTCUT, Some(WidgetSetting::ToggleShortcut)),
        (key::MENU_BAR_ICON_STYLE, Some(WidgetSetting::MenuBarIcon)),
        (
            key::MENU_BAR_ICON_ATTENTIONS,
            Some(WidgetSetting::MenuBarIcon),
        ),
        (key::SHOWS_FULL_SCREEN_DOT, Some(WidgetSetting::MenuBarIcon)),
        (key::WAITING_BEACON_SCOPE, Some(WidgetSetting::MenuBarIcon)),
        (
            key::LISTS_SESSIONS_IN_MENU,
            Some(WidgetSetting::MenuSessions),
        ),
        (
            key::MENU_SESSION_ATTENTIONS,
            Some(WidgetSetting::MenuSessions),
        ),
        (
            key::MENU_SESSIONS_BEFORE_SCROLLING,
            Some(WidgetSetting::MenuSessions),
        ),
        (key::SESSION_ORDER, Some(WidgetSetting::SessionOrder)),
        (key::SESSION_BLOCK_ORDER, Some(WidgetSetting::SessionOrder)),
        (key::SHOWS_HEADLESS_RUNS, Some(WidgetSetting::HeadlessRuns)),
        (key::CLAUDE_FOLDERS, Some(WidgetSetting::AgentFolders)),
        (key::CODEX_FOLDERS, Some(WidgetSetting::AgentFolders)),
        ("rowLayout.parts", Some(WidgetSetting::RowLayout)),
        ("theme", Some(WidgetSetting::Theme)),
        ("themeMode", Some(WidgetSetting::Theme)),
        (key::SHOWS_WIDGET, None),
        (key::SHOWS_USAGE_LIMITS_IN_MENU, None),
        (key::SHOWS_MACHINE_RESOURCES_IN_MENU, None),
        (key::RESOURCES_ENABLED, None),
        (key::CHECKS_FOR_UPDATES_ON_LAUNCH, None),
        ("rowLayout", None),
    ] {
        assert_eq!(announced_setting(written), setting, "{written}");
    }
}

/// The order and the blocks are announced and read back; the blocks are every block once,
/// whatever the caller hands in.
#[test]
fn the_session_order_and_its_blocks_survive() {
    let mut store = Store::default();
    let reversed: Vec<SessionBlock> = SessionBlock::DEFAULT_ORDER.into_iter().rev().collect();
    let first = *reversed.first().expect("blocks");

    store.write(set_session_order(SessionOrder::Blocks));
    store.write(set_session_block_order(&[first, first]));

    let mut stored = vec![first.name()];
    stored.extend(
        SessionBlock::DEFAULT_ORDER
            .iter()
            .filter(|block| **block != first)
            .map(|block| block.name()),
    );
    assert_eq!(
        strings(&store.settings, key::SESSION_BLOCK_ORDER),
        Some(stored),
        "the file holds every block once, not what was handed in"
    );
    let reopened = store.reopened();
    assert_eq!(session_order(&reopened), SessionOrder::Blocks);
    assert_eq!(session_block_order(&reopened).first(), Some(&first));
    assert_eq!(
        session_block_order(&reopened).len(),
        SessionBlock::DEFAULT_ORDER.len()
    );
    assert_eq!(store.announced(WidgetSetting::SessionOrder), 2);

    store.put(key::SESSION_ORDER, JsonValue::string("alphabetical"));
    assert_eq!(session_order(&store.settings), SessionOrder::Arrival);
}

/// Each agent keeps its own list of folders, in the order they were added.
#[test]
fn each_agents_extra_folders_are_kept_apart() {
    let mut store = Store::default();

    store.write(set_extra_folders(AgentSource::Codex, &["/b", "/a"]));

    assert_eq!(
        strings(&store.settings, "codexFolders"),
        Some(vec!["/b", "/a"])
    );
    assert_eq!(strings(&store.settings, "claudeFolders"), None);
    let reopened = store.reopened();
    assert_eq!(
        extra_agent_folders(&reopened, AgentSource::Codex),
        ["/b", "/a"]
    );
    assert_eq!(
        extra_agent_folders(&reopened, AgentSource::Claude),
        Vec::<String>::new()
    );
    assert_eq!(store.announced(WidgetSetting::AgentFolders), 1);
}

/// What a person chooses from: seconds below two minutes, minutes from there.
#[test]
fn each_retention_on_offer_has_a_name() {
    let titles: Vec<String> = OFFERED_CLOSED_SESSION_RETENTIONS
        .into_iter()
        .map(ClosedSessionRetention::title)
        .collect();

    assert_eq!(
        titles,
        [
            "Remove after 2 minutes",
            "Remove after 10 minutes",
            "Keep until dismissed"
        ]
    );
    assert_eq!(
        ClosedSessionRetention::After(90.0).title(),
        "Remove after 90 seconds"
    );
    assert_eq!(
        ClosedSessionRetention::from_seconds(-1.0),
        ClosedSessionRetention::Manual
    );
    assert_eq!(
        [
            MenuBarIconStyle::Sphere.title(),
            MenuBarIconStyle::Counts.title()
        ],
        ["Sphere", "Counts"]
    );
}

/// The slider is not the only writer: a size edited into the file between two stops, or past
/// either end, is read as the nearest size on offer.
#[test]
fn a_size_edited_into_the_file_reads_as_the_nearest_on_offer() {
    let mut store = Store::default();

    for (stored, read) in [(1.07, 1.05), (10.0, MAXIMUM_SCALE), (0.0, MINIMUM_SCALE)] {
        store.put(key::SCALE, JsonValue::Number(stored));
        assert!((scale(&store.settings) - read).abs() < 0.0001, "{stored}");
    }
}

/// Every stop from half to twice the tuned size, five percent apart, both ends included.
#[test]
fn the_sizes_on_offer_run_from_half_to_twice_in_five_percent_steps() {
    let offered = offered_scales();

    assert_eq!(offered.len(), 31);
    assert_eq!(offered.first(), Some(&MINIMUM_SCALE));
    assert_eq!(offered.last(), Some(&MAXIMUM_SCALE));
    assert_eq!(offered.get(1), Some(&0.55));
}

/// Unlike the icon, the menu may list nothing, and an empty list stays empty. The count is
/// stored in range, and read to the nearest whole number.
#[test]
fn the_menus_list_may_be_empty_and_its_count_is_stored_in_range() {
    let mut store = Store::default();

    store.write(set_menu_lists(&store.settings, NeedsPerson, false));
    store.write(set_menu_lists(&store.settings, Done, false));
    assert_eq!(
        menu_session_attentions(&store.reopened()),
        Vec::<SessionAttention>::new()
    );

    store.write(set_menu_sessions_before_scrolling(1));
    assert_eq!(
        number(&store.settings, key::MENU_SESSIONS_BEFORE_SCROLLING),
        Some(3.0)
    );
    store.put(key::MENU_SESSIONS_BEFORE_SCROLLING, JsonValue::Number(6.6));
    assert_eq!(menu_sessions_before_scrolling(&store.settings), 7);
}

/// A state outside the counted ones turned on writes nothing new: a closed session is listed
/// nowhere and counted nowhere.
#[test]
fn a_closed_session_is_never_stored_as_listed_or_counted() {
    let mut store = Store::default();

    store.write(set_menu_lists(
        &store.settings,
        SessionAttention::Closed,
        true,
    ));
    store.write_if(set_menu_bar_icon_shows(
        &store.settings,
        SessionAttention::Closed,
        true,
    ));

    assert_eq!(
        strings(&store.settings, key::MENU_SESSION_ATTENTIONS),
        Some(vec!["needsPerson", "done"])
    );
    assert_eq!(
        strings(&store.settings, key::MENU_BAR_ICON_ATTENTIONS),
        Some(vec!["needsPerson", "working", "done", "quiet"])
    );
}

/// A length at a size on offer is a whole point, rounded half away from zero as Swift's
/// `rounded()`: at 125% a 19-point row is 24, not 23.75, and at 50% an odd 9 is 5.
#[test]
fn a_length_at_a_size_is_a_whole_point() {
    assert_eq!(points(19.0, 1.25), 24.0);
    assert_eq!(points(9.0, 0.5), 5.0);
    assert_eq!(points(26.0, 1.0), 26.0);
    for scale in offered_scales() {
        let row = points(26.0, scale);
        assert_eq!(row.fract(), 0.0, "{scale}");
    }
}
