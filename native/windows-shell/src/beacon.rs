//! The waiting beacon: a dot with the number of chats waiting for a reply, on every screen where
//! another application's window covers the whole screen, or on every screen with `allModes`, as
//! Swift's `FullScreenDot`. Which screens, where on them and what the count says are the core's
//! (`waiting_beacon`); this module lists the screens and the windows in the core's terms and
//! keeps one window per screen. Windows has no spaces: a full-screen window buried under others
//! is not in front, so only the application whose ordinary window is uppermost on a screen can
//! cover it.

use agent_watch_core::SessionSnapshot;
use agent_watch_core::geometry::Rect;
use agent_watch_core::theme::DotTiming;
use agent_watch_core::waiting_beacon::{
    OtherWindow, SIDE, accessibility_label, count_title, frame, is_covered, target_screens,
};
use agent_watch_core::waiting_chats::WaitingChats;
use agent_watch_core::widget_settings::WaitingBeaconScope;
use slint::ComponentHandle;

use crate::settings::Settings;
use crate::system;
use crate::ui::Beacon;

/// The chats waiting for a reply, as the core lists them, and the beacon's window on each screen
/// it stands on.
#[derive(Default)]
pub struct Beacons {
    waiting: WaitingChats,
    /// Each window, whether it was kept from taking focus yet (Windows makes the window at its
    /// first show, and until then there is nothing to restyle), and how many passes in a row its
    /// size was asked for without taking.
    windows: Vec<(Beacon, bool, u8)>,
}

impl Beacons {
    /// Puts the beacon where the core says for `sessions`: on no screen, every screen, or the
    /// screens an application covers, asked of Windows only then. `make` builds a new window and
    /// `again` is asked once more shortly while a window is not restyled or sized yet.
    pub fn show(
        &mut self,
        sessions: &[SessionSnapshot],
        settings: &Settings,
        make: impl Fn() -> Option<Beacon>,
        again: fn(),
    ) {
        self.waiting.update(sessions);
        let count = self.waiting.rows().len();
        let screens = system::screens();
        let targets = target_screens(
            count,
            settings.beacon.is_some(),
            settings
                .beacon
                .unwrap_or(WaitingBeaconScope::FullScreenOnly),
            &screens,
            full_screen,
        );
        while self.windows.len() > targets.len() {
            if let Some((window, _, _)) = self.windows.pop() {
                let _ = window.hide();
            }
        }
        let scale = f64::from(system::system_scale().max(1.0));
        let rotating = !system::reduces_motion();
        let dot = &settings.theme.timing.dot;
        for (index, screen) in targets.iter().enumerate() {
            if index == self.windows.len() {
                let Some(window) = make() else {
                    return;
                };
                self.windows.push((window, false, 0));
            }
            let (window, styled, asked) = &mut self.windows[index];
            window.set_count(count_title(count).into());
            window.set_spoken(accessibility_label(count).into());
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a diameter of a few dozen logical pixels"
            )]
            window.set_diameter(dot.ring_diameter as f32);
            window.set_rotating(rotating);
            let ((left, top), side) = place(screen.bounds, dot, scale);
            window
                .window()
                .set_position(slint::PhysicalPosition::new(left, top));
            if !window.window().is_visible() {
                let _ = window.show();
            }
            if !*styled {
                *styled = system::never_activate(window.window());
            }
            // The size is read back on every pass, not taken on trust once asked for: once in
            // nine runs Windows kept the window at its least tracking width after the request.
            let sized = fixed_size(window.window(), side);
            *asked = if sized { 0 } else { asked.saturating_add(1) };
            if (!*styled || !sized) && *asked < SIZE_ATTEMPTS {
                slint::Timer::single_shot(std::time::Duration::from_millis(20), again);
            }
        }
    }
}

/// Makes the window one whose size no hand changes, `side` pixels square. winit makes every
/// window resizable, and Windows holds a resizable window to its least tracking width: the beacon
/// came out 136 pixels wide, 64 of them off the screen and the middle of its frame out of reach of
/// a click. Equal least and most sizes in the markup did not change that; it stayed so once made
/// fixed until its size was asked for again (Measured on Windows 10.0.22621).
///
/// True only when the window already is that size and fixed; otherwise it asks for both, and the
/// caller looks again on its next pass.
fn fixed_size(window: &slint::Window, side: u32) -> bool {
    use slint::winit_030::{WinitWindowAccessor, winit};
    window
        .with_winit_window(|window| {
            let now = window.inner_size();
            if now.width == side && now.height == side && !window.is_resizable() {
                return true;
            }
            window.set_resizable(false);
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(side, side));
            false
        })
        .unwrap_or(false)
}

/// How many passes, 20 ms apart, a window's size is asked for before the beacon stops asking
/// until its next update: two seconds.
const SIZE_ATTEMPTS: u8 = 100;

/// The screens another application covers, from the windows on the screen now.
fn full_screen(screens: &[system::Screen]) -> Vec<system::Screen> {
    let Some(primary) = screens
        .iter()
        .find(|screen| screen.primary)
        .or_else(|| screens.first())
    else {
        return Vec::new();
    };
    let bounds: Vec<Bounds> = screens.iter().map(|screen| screen.bounds).collect();
    covered(&bounds, primary.bounds, &system::ordinary_windows())
        .into_iter()
        .zip(screens)
        .filter_map(|(covered, screen)| covered.then_some(*screen))
        .collect()
}

/// A screen in physical pixels, as left, top, right and bottom.
pub type Bounds = (i32, i32, i32, i32);

/// Which of `screens` an application's windows cover. `windows` are the ordinary windows of other
/// processes, uppermost first, each with its process; `primary` is the primary screen, whose top
/// left corner is where Windows counts from.
pub fn covered(screens: &[Bounds], primary: Bounds, windows: &[(u32, Bounds)]) -> Vec<bool> {
    let primary_height = f64::from(primary.3 - primary.1);
    screens
        .iter()
        .map(|&screen| {
            let Some((front, _)) = windows.iter().find(|(_, window)| overlaps(*window, screen))
            else {
                return false;
            };
            let theirs: Vec<OtherWindow<u32>> = windows
                .iter()
                .filter(|(owner, _)| owner == front)
                .map(|&(owner, window)| OtherWindow {
                    owner,
                    bounds: rect(window),
                })
                .collect();
            is_covered(upward(screen, primary_height), 0.0, primary_height, &theirs)
        })
        .collect()
}

/// Where the beacon stands on `screen`, as its top-left corner and side in physical pixels at
/// `scale`. Windows has no menu bar: the beacon keeps the core's gap from the screen's top.
pub fn place(screen: Bounds, dot: &DotTiming, scale: f64) -> ((i32, i32), u32) {
    let logical = (
        f64::from(screen.0) / scale,
        f64::from(screen.1) / scale,
        f64::from(screen.2) / scale,
        f64::from(screen.3) / scale,
    );
    // The screen alone, its top at zero: the core's `y` grows upward from its bottom.
    let height = logical.3 - logical.1;
    let at = frame(
        Rect::new(logical.0, 0.0, logical.2 - logical.0, height),
        0.0,
        dot.is_on_the_right(),
        dot.inset,
    );
    let top = logical.1 + height - (at.origin.y + at.size.height);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place and a side on screen in whole pixels"
    )]
    (
        (
            (at.origin.x * scale).round() as i32,
            (top * scale).round() as i32,
        ),
        (SIDE * scale).round() as u32,
    )
}

/// The screen in the core's terms for `is_covered`: `y` grows upward, and the primary screen's
/// bottom is at zero.
fn upward(screen: Bounds, primary_height: f64) -> Rect {
    Rect::new(
        f64::from(screen.0),
        primary_height - f64::from(screen.3),
        f64::from(screen.2 - screen.0),
        f64::from(screen.3 - screen.1),
    )
}

/// A rectangle as Windows counts it, `y` growing downward.
fn rect(bounds: Bounds) -> Rect {
    Rect::new(
        f64::from(bounds.0),
        f64::from(bounds.1),
        f64::from(bounds.2 - bounds.0),
        f64::from(bounds.3 - bounds.1),
    )
}

fn overlaps(a: Bounds, b: Bounds) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Where the light is on its orbit at `tick` milliseconds of the shared clock: the share of a
/// turn, which takes two seconds, as Swift's. From whole milliseconds, as `lamp_trip`.
pub fn orbit(tick: i64) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a remainder below two thousand, exact in an f32"
    )]
    let turn = tick.rem_euclid(2000) as f32 / 2000.0;
    turn
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Bounds = (0, 0, 5120, 1440);
    const SECOND: Bounds = (5120, 200, 7040, 1280);

    #[test]
    fn a_window_over_the_whole_screen_in_front_covers_it() {
        let windows = [(7, SCREEN), (9, (100, 100, 900, 700))];
        assert_eq!(covered(&[SCREEN, SECOND], SCREEN, &windows), [true, false]);
    }

    #[test]
    fn a_full_screen_window_under_another_does_not_cover_its_screen() {
        let windows = [(9, (100, 100, 900, 700)), (7, SCREEN)];
        assert_eq!(covered(&[SCREEN], SCREEN, &windows), [false]);
        // A window of the same application in front still lets it cover: a tab bar is a second
        // window of a full-screen browser.
        let windows = [(7, (0, 0, 5120, 40)), (7, (0, 40, 5120, 1440))];
        assert_eq!(covered(&[SCREEN], SCREEN, &windows), [true]);
    }

    #[test]
    fn a_screen_that_does_not_start_at_the_primarys_top_is_covered_in_its_own_place() {
        let windows = [(7, SECOND)];
        assert_eq!(covered(&[SCREEN, SECOND], SCREEN, &windows), [false, true]);
        let short = [(7, (5120, 200, 7040, 1200))];
        assert_eq!(covered(&[SECOND], SCREEN, &short), [false]);
    }

    #[test]
    fn nothing_on_screen_covers_nothing() {
        assert_eq!(covered(&[SCREEN], SCREEN, &[]), [false]);
    }

    #[test]
    fn the_beacon_stands_under_the_screens_top_in_its_corner() {
        let right = DotTiming::default();
        assert_eq!(place(SCREEN, &right, 1.0), ((5120 - 28 - 44, 4), 44));
        let left = DotTiming {
            corner: agent_watch_core::theme::TOP_LEFT.to_owned(),
            ..DotTiming::default()
        };
        assert_eq!(place(SECOND, &left, 1.0), ((5120 + 28, 204), 44));
        assert_eq!(place(SCREEN, &right, 1.5), ((5120 - 108, 6), 66));
    }

    #[test]
    fn the_light_goes_round_once_in_two_seconds() {
        assert!(orbit(0).abs() < f32::EPSILON);
        assert!((orbit(500) - 0.25).abs() < f32::EPSILON);
        assert!((orbit(2500) - 0.25).abs() < f32::EPSILON);
        // A week of milliseconds still lands on the same share.
        assert!((orbit(604_800_000 + 1500) - 0.75).abs() < f32::EPSILON);
    }
}
