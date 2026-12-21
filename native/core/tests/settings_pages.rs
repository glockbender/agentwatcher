//! The settings window's sidebar and its walk back and forward: the cases of Swift's
//! `SettingsWindowTests` and `SettingsModelHistoryTests` that pin them, under their names.

use agent_watch_core::settings_pages::{IconHome, SIDEBAR, SettingsHistory, SettingsPage};

#[test]
fn the_sidebar_lists_the_pages_in_the_chosen_order() {
    let titles: Vec<&str> = SIDEBAR.iter().map(|page| page.title()).collect();
    assert_eq!(
        titles,
        [
            "General",
            "Tooling",
            "Git Protection",
            "Working Copies",
            "Appearance",
            "Menu Bar",
            "Waiting Beacon",
            "Widget",
            "Resources",
            "Diagnostics",
        ]
    );
}

/// Where the icon lives in the tray, its page is `Tray Icon`; every other title is the same, and
/// the menu bar's are Swift's. Windows' only: Swift has no tray.
#[test]
fn the_icons_page_is_named_after_where_the_icon_lives() {
    assert_eq!(SettingsPage::MenuBar.title_for(IconHome::Tray), "Tray Icon");
    assert_eq!(
        SettingsPage::MenuBar.title_for(IconHome::MenuBar),
        "Menu Bar"
    );
    for page in SIDEBAR
        .iter()
        .filter(|page| **page != SettingsPage::MenuBar)
    {
        assert_eq!(page.title_for(IconHome::Tray), page.title());
    }
    for page in SIDEBAR {
        assert_eq!(page.title_for(IconHome::MenuBar), page.title());
    }
}

/// The machine is a Mac in the menu bar, as Swift's menu line and switch say, and a PC in the
/// tray. Windows' only: Swift has no tray.
#[test]
fn the_machine_is_named_after_where_the_icon_lives() {
    use agent_watch_core::settings_pages::menu_bar::{MACHINE_RESOURCES, machine_resources};
    assert_eq!(IconHome::MenuBar.machine_name(), "Mac");
    assert_eq!(IconHome::Tray.machine_name(), "PC");
    assert_eq!(machine_resources(IconHome::MenuBar), MACHINE_RESOURCES);
    assert_eq!(machine_resources(IconHome::Tray), "PC memory and CPU");
}

#[test]
fn the_timing_words_follow_where_the_icon_lives_and_what_the_widget_draws() {
    use agent_watch_core::settings_pages::{theme, timing};
    assert_eq!(
        theme::timing_detail(IconHome::MenuBar),
        "Widget, menu bar, waiting beacon"
    );
    assert_eq!(
        theme::timing_detail(IconHome::Tray),
        "Widget, tray icon, waiting beacon"
    );
    assert_eq!(timing::icon_heading(IconHome::MenuBar), "Menu bar");
    assert_eq!(timing::icon_heading(IconHome::Tray), "Tray icon");
    assert_eq!(
        timing::widget_hint(true),
        "The outline, the row card, the rows' moves, the lamps' dimming."
    );
    assert_eq!(
        timing::widget_hint(false),
        "The row card, the rows' moves, the lamps' dimming."
    );
    // A widget with no material to choose says what its opacity does instead.
    assert!(theme::PLAIN_PANEL_NOTE.contains("desktop shows through"));
    assert!(!theme::PLAIN_PANEL_NOTE.contains(theme::MATERIAL));
}

#[test]
fn the_states_words_name_where_the_icon_lives_and_what_its_menu_draws() {
    use agent_watch_core::settings_pages::theme;
    assert_eq!(
        theme::follows_lamps_title(IconHome::MenuBar),
        "Match the menu bar and the menu to the lamps"
    );
    // Windows' menu draws no marks, and its icon is a sphere that stands still.
    assert_eq!(
        theme::follows_lamps_title(IconHome::Tray),
        "Match the tray icon to the lamps"
    );
    assert!(theme::states_hint(IconHome::MenuBar).contains("Motion"));
    assert!(!theme::states_hint(IconHome::Tray).contains("Motion"));
    assert!(theme::states_note(IconHome::MenuBar).ends_with("on a light menu bar too."));
    assert!(theme::states_note(IconHome::Tray).ends_with("on a light taskbar too."));
}

#[test]
fn a_sub_page_highlights_the_entry_it_sits_under() {
    assert_eq!(SettingsPage::Rows.parent(), SettingsPage::Widget);
    assert_eq!(SettingsPage::Order.parent(), SettingsPage::Widget);
    for page in [
        SettingsPage::Theme,
        SettingsPage::Timing,
        SettingsPage::Themes,
    ] {
        assert_eq!(page.parent(), SettingsPage::Appearance);
    }
    for page in SIDEBAR {
        assert_eq!(page.parent(), page);
    }
}

#[test]
fn a_fresh_window_opens_on_general_with_no_history() {
    let history = SettingsHistory::new();
    assert_eq!(history.page(), SettingsPage::General);
    assert_eq!(history.page(), SIDEBAR[0]);
    assert!(!history.can_go_back());
    assert!(!history.can_go_forward());
}

#[test]
fn back_and_forward_walk_the_pages_in_the_order_they_were_opened() {
    let mut history = SettingsHistory::new();
    history.go(SettingsPage::Appearance);
    history.go(SettingsPage::MenuBar);
    history.go_back();
    assert_eq!(history.page(), SettingsPage::Appearance);
    history.go_back();
    assert_eq!(history.page(), SettingsPage::General);
    assert!(!history.can_go_back());

    history.go_forward();
    assert_eq!(history.page(), SettingsPage::Appearance);
    history.go_forward();
    assert_eq!(history.page(), SettingsPage::MenuBar);
    assert!(!history.can_go_forward());
}

#[test]
fn opening_a_page_after_going_back_drops_what_was_ahead() {
    let mut history = SettingsHistory::new();
    history.go(SettingsPage::Appearance);
    history.go(SettingsPage::MenuBar);
    history.go_back();
    history.go(SettingsPage::General);

    assert_eq!(history.page(), SettingsPage::General);
    assert!(!history.can_go_forward());
    history.go_back();
    assert_eq!(history.page(), SettingsPage::Appearance);
}

#[test]
fn going_to_the_page_already_shown_is_not_remembered() {
    let mut history = SettingsHistory::new();
    history.go(SettingsPage::General);
    assert!(!history.can_go_back());
}

#[test]
fn back_and_forward_with_nothing_there_change_nothing() {
    let mut history = SettingsHistory::new();
    history.go_back();
    history.go_forward();
    assert_eq!(history.page(), SettingsPage::General);
}

/// The footnote counts the step in whole seconds, the fraction dropped as Swift's `Int()` drops
/// it: a theme's step of 2.5 seconds is "every 2 seconds".
#[test]
fn the_order_caption_counts_whole_seconds() {
    use agent_watch_core::ordering::SessionOrder;
    use agent_watch_core::settings_pages::order::caption;
    assert!(caption(SessionOrder::Attention, 2.5).contains("one change every 2 seconds."));
    assert!(caption(SessionOrder::RecentActivity, 6.0).contains("every 6 seconds."));
    assert!(!caption(SessionOrder::Arrival, 2.0).contains("seconds"));
    assert!(caption(SessionOrder::Blocks, 2.0).starts_with("A made-up list, grouped by"));
}
