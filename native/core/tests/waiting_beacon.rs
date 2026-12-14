//! On which screens the waiting beacon stands, where on a screen, whether another application's
//! windows cover a screen as a full-screen space does, and what its count says.
//!
//! The cases named as in Swift are those of `FullScreenDotTests` that hold no view: the screens
//! and the frame, the six cases of `isCovered`, and the title and the label of
//! `testBeaconIsAnActionWithAnAccessibleExactCountEvenWhenTheNumberIsAbbreviated` — its click
//! is the button's, step 5.3, as are the beacon's size, its menu and its orbit. The cases after
//! them exist only here.

#![expect(
    clippy::float_cmp,
    reason = "every value here is a whole number, exact in binary"
)]

use std::cell::Cell;

use agent_watch_core::geometry::{Rect, Size};
use agent_watch_core::waiting_beacon::{
    MENU_GAP, OtherWindow, SETTINGS_ITEM, SIDE, TOOL_TIP, accessibility_label, count_title, frame,
    is_covered, target_screens,
};
use agent_watch_core::widget_settings::WaitingBeaconScope;

#[test]
fn all_modes_includes_windowed_displays_only_while_waiting() {
    let screens = ["Laptop", "External display"];
    let display = screens[1];
    let checks = Cell::new(0);
    let targets = |scope, count, enabled| {
        target_screens(count, enabled, scope, &screens, |_| {
            checks.set(checks.get() + 1);
            Vec::new()
        })
    };

    assert_eq!(targets(WaitingBeaconScope::AllModes, 2, true), screens);
    assert!(targets(WaitingBeaconScope::AllModes, 0, true).is_empty());
    assert!(targets(WaitingBeaconScope::AllModes, 2, false).is_empty());
    assert!(targets(WaitingBeaconScope::FullScreenOnly, 0, true).is_empty());
    assert_eq!(checks.get(), 0);
    assert!(targets(WaitingBeaconScope::FullScreenOnly, 1, true).is_empty());
    assert_eq!(checks.get(), 1);
    assert_eq!(
        target_screens(
            1,
            true,
            WaitingBeaconScope::FullScreenOnly,
            &screens,
            |_| vec![display]
        ),
        [display]
    );
}

#[test]
fn beacon_below_menu_has_room_for_the_whole_target_in_either_corner() {
    let display = Rect::new(-1512.0, 250.0, 1512.0, 982.0);
    let right = frame(display, 37.0, true, 12.0);
    let left = frame(display, 37.0, false, 12.0);

    assert_eq!(right.size, Size::new(44.0, 44.0));
    assert_eq!(right.max_y(), display.max_y() - 37.0 - 4.0);
    assert_eq!(right.max_x(), display.max_x() - 12.0);
    assert_eq!(left.min_x(), display.min_x() + 12.0);
    assert_eq!(left.max_y(), right.max_y());
}

#[test]
fn beacon_is_an_action_with_an_accessible_exact_count_even_when_the_number_is_abbreviated() {
    assert_eq!(count_title(126), "99+");
    assert_eq!(accessibility_label(126), "126 chats waiting for a reply");
}

const SCREEN: Rect = Rect::new(0.0, 0.0, 1728.0, 1117.0);
const PRIMARY_HEIGHT: f64 = 1117.0;

fn window(owner: u32, x: f64, y: f64, width: f64, height: f64) -> OtherWindow<u32> {
    OtherWindow {
        owner,
        bounds: Rect::new(x, y, width, height),
    }
}

fn covered(top_inset: f64, windows: &[OtherWindow<u32>]) -> bool {
    is_covered(SCREEN, top_inset, PRIMARY_HEIGHT, windows)
}

/// A full-screen window with tabs or a toolbar is two windows. Measured on macOS 15.7.7 with
/// Ghostty 1.3.1 and three tabs: the tab bar 72 points tall at the top, the terminal from 28
/// points down to the bottom. Neither covers the screen alone.
#[test]
fn a_full_screen_window_with_its_tab_bar_as_a_second_window_covers_the_screen() {
    assert!(covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(7, 0.0, 28.0, 1728.0, 1089.0),
        ]
    ));
}

#[test]
fn one_window_edge_to_edge_covers_the_screen() {
    assert!(covered(0.0, &[window(7, 0.0, 0.0, 1728.0, 1117.0)]));
}

/// Measured on macOS 26.5: under a notch a full-screen window starts below the 33-point band.
#[test]
fn under_a_notch_the_window_may_start_below_it() {
    assert!(covered(33.0, &[window(7, 0.0, 33.0, 1728.0, 1084.0)]));
}

/// A zoomed window stops at the menu bar, which is on screen: no reason for the beacon.
#[test]
fn a_window_zoomed_under_the_menu_bar_does_not_cover_the_screen() {
    assert!(!covered(0.0, &[window(7, 0.0, 25.0, 1728.0, 1092.0)]));
}

#[test]
fn two_applications_do_not_add_up_to_a_full_screen_window() {
    assert!(!covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(8, 0.0, 28.0, 1728.0, 1089.0),
        ]
    ));
}

#[test]
fn a_gap_between_the_windows_is_no_cover() {
    assert!(!covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(7, 0.0, 100.0, 1728.0, 1017.0),
        ]
    ));
}

// Only here.

/// The exact frame, `y` growing upward: the top of the target four points under the menu bar.
#[test]
fn the_beacon_stands_exactly_under_the_menu_bar() {
    let display = Rect::new(-1512.0, 250.0, 1512.0, 982.0);

    assert_eq!(
        frame(display, 37.0, true, 12.0),
        Rect::new(-56.0, 1147.0, SIDE, SIDE)
    );
    assert_eq!(
        frame(display, 37.0, false, 12.0),
        Rect::new(-1500.0, 1147.0, SIDE, SIDE)
    );
    assert_eq!(MENU_GAP, 4.0);
}

/// Each edge may be off by less than a point, either way; a whole point is another window.
#[test]
fn each_edge_of_a_covering_window_may_be_off_by_less_than_a_point() {
    assert!(covered(0.0, &[window(7, 0.5, 0.0, 1728.0, 1117.0)]));
    assert!(covered(0.0, &[window(7, -0.5, 0.0, 1728.0, 1117.0)]));
    assert!(!covered(0.0, &[window(7, 1.0, 0.0, 1728.0, 1117.0)]));
    assert!(!covered(0.0, &[window(7, -1.0, 0.0, 1728.0, 1117.0)]));
    assert!(covered(0.0, &[window(7, 0.0, 0.0, 1728.5, 1117.0)]));
    assert!(covered(0.0, &[window(7, 0.0, 0.0, 1727.5, 1117.0)]));
    assert!(!covered(0.0, &[window(7, 0.0, 0.0, 1729.0, 1117.0)]));
    assert!(!covered(0.0, &[window(7, 0.0, 0.0, 1727.0, 1117.0)]));
}

/// A window may start up to a point above the screen and end up to a point below it; past that
/// it belongs to another screen.
#[test]
fn a_covering_window_may_overhang_the_screen_by_a_point() {
    assert!(covered(0.0, &[window(7, 0.0, -1.0, 1728.0, 1118.0)]));
    assert!(!covered(0.0, &[window(7, 0.0, -1.5, 1728.0, 1118.5)]));
    assert!(covered(0.0, &[window(7, 0.0, 0.0, 1728.0, 1118.0)]));
    assert!(!covered(0.0, &[window(7, 0.0, 0.0, 1728.0, 1118.5)]));
}

/// The cover may stop short of the bottom, or leave a gap between two windows, by a point.
#[test]
fn the_cover_may_fall_short_by_a_point() {
    assert!(covered(0.0, &[window(7, 0.0, 0.0, 1728.0, 1116.0)]));
    assert!(!covered(0.0, &[window(7, 0.0, 0.0, 1728.0, 1115.5)]));
    assert!(covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(7, 0.0, 73.0, 1728.0, 1044.0),
        ]
    ));
    assert!(!covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(7, 0.0, 73.5, 1728.0, 1043.5),
        ]
    ));
    assert!(covered(33.0, &[window(7, 0.0, 34.0, 1728.0, 1083.0)]));
    assert!(!covered(33.0, &[window(7, 0.0, 34.5, 1728.0, 1082.5)]));
}

/// The windows are taken top to bottom whatever order the system lists them in.
#[test]
fn the_windows_cover_the_screen_in_any_order() {
    assert!(covered(
        0.0,
        &[
            window(7, 0.0, 28.0, 1728.0, 1089.0),
            window(7, 0.0, 0.0, 1728.0, 72.0),
        ]
    ));
}

/// A toolbar inside a window that already reaches the bottom takes nothing away from the cover.
#[test]
fn a_window_inside_another_does_not_shorten_the_cover() {
    assert!(covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 1117.0),
            window(7, 0.0, 28.0, 1728.0, 44.0),
        ]
    ));
}

/// One application covering the screen is enough, whatever else is on it.
#[test]
fn one_application_covering_the_screen_is_enough() {
    assert!(covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(8, 0.0, 0.0, 1728.0, 1117.0),
        ]
    ));
}

/// A window on another screen, or narrower than this one, is no part of its cover.
#[test]
fn only_windows_spanning_this_screen_count() {
    assert!(!covered(
        0.0,
        &[
            window(7, 0.0, 0.0, 1728.0, 72.0),
            window(7, 0.0, 28.0, 864.0, 1089.0),
        ]
    ));
    assert!(!covered(0.0, &[window(7, 1728.0, 0.0, 1728.0, 1117.0)]));
}

/// A screen under the primary one: its frame counts upward from the primary's bottom, its
/// windows downward from the primary's top.
#[test]
fn a_screen_below_the_primary_is_found_where_its_windows_are() {
    let below = Rect::new(0.0, -1080.0, 1920.0, 1080.0);

    assert!(is_covered(
        below,
        0.0,
        PRIMARY_HEIGHT,
        &[window(7, 0.0, 1117.0, 1920.0, 1080.0)]
    ));
    assert!(!is_covered(
        below,
        0.0,
        PRIMARY_HEIGHT,
        &[window(7, 0.0, 0.0, 1920.0, 1080.0)]
    ));
}

/// A caller whose screens count downward, as Windows does, hands the frame in with `y` negated
/// and a primary height of zero, and the windows as the system lists them.
#[test]
fn a_caller_counting_downward_negates_the_frame_and_passes_no_primary_height() {
    let screen_counted_down = Rect::new(0.0, 100.0, 1728.0, 1117.0);
    let negated = Rect::new(
        screen_counted_down.min_x(),
        -screen_counted_down.max_y(),
        screen_counted_down.width(),
        screen_counted_down.height(),
    );

    assert!(is_covered(
        negated,
        0.0,
        0.0,
        &[window(7, 0.0, 100.0, 1728.0, 1117.0)]
    ));
    assert!(!is_covered(
        negated,
        0.0,
        0.0,
        &[window(7, 0.0, 125.0, 1728.0, 1092.0)]
    ));
}

#[test]
fn no_windows_is_no_cover() {
    assert!(!covered(0.0, &[]));
}

#[test]
fn the_count_is_shortened_past_ninety_nine_only() {
    assert_eq!(count_title(0), "0");
    assert_eq!(count_title(1), "1");
    assert_eq!(count_title(99), "99");
    assert_eq!(count_title(100), "99+");
}

#[test]
fn the_label_says_one_chat_in_the_singular() {
    assert_eq!(accessibility_label(1), "1 chat waiting for a reply");
    assert_eq!(accessibility_label(0), "0 chats waiting for a reply");
    assert_eq!(accessibility_label(2), "2 chats waiting for a reply");
}

#[test]
fn the_beacon_says_what_a_click_and_a_right_click_do() {
    assert_eq!(
        TOOL_TIP,
        "Click to open waiting chats. Right-click for beacon settings."
    );
    assert_eq!(SETTINGS_ITEM, "Waiting Beacon Settings…");
}
