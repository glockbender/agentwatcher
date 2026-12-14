//! The waiting beacon: on which screens it stands, where on a screen, whether another
//! application's windows cover a screen the way a full-screen space does, and what its count
//! says.
//!
//! Over rectangles the caller lists — screens and other applications' windows. The panel, the
//! drawing and the orbit are the shell's, step 5.3.

use crate::geometry::Rect;
use crate::widget_settings::WaitingBeaconScope;

/// The side of the beacon's square target.
pub const SIDE: f64 = 44.0;
/// The gap between the menu bar and the beacon.
pub const MENU_GAP: f64 = 4.0;

pub const TOOL_TIP: &str = "Click to open waiting chats. Right-click for beacon settings.";
pub const SETTINGS_ITEM: &str = "Waiting Beacon Settings…";

/// The screens the beacon stands on: none while it is off or nothing waits; every screen for
/// `AllModes`; otherwise the full-screen ones, which only then are worth asking for.
pub fn target_screens<Screen: Clone>(
    waiting_count: usize,
    enabled: bool,
    scope: WaitingBeaconScope,
    screens: &[Screen],
    full_screen: impl FnOnce(&[Screen]) -> Vec<Screen>,
) -> Vec<Screen> {
    if !enabled || waiting_count == 0 {
        return Vec::new();
    }
    if scope == WaitingBeaconScope::AllModes {
        screens.to_vec()
    } else {
        full_screen(screens)
    }
}

/// Where the beacon stands on a screen: under the menu bar, `inset` from the left or the right
/// edge. `y` grows upward.
pub fn frame(screen: Rect, menu_height: f64, right: bool, inset: f64) -> Rect {
    let x = if right {
        screen.max_x() - inset - SIDE
    } else {
        screen.min_x() + inset
    };
    Rect::new(
        x,
        screen.max_y() - menu_height - MENU_GAP - SIDE,
        SIDE,
        SIDE,
    )
}

/// One application's window, as the caller lists the windows on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OtherWindow<Owner> {
    pub owner: Owner,
    /// Counted from the top left of the primary screen, `y` growing downward.
    pub bounds: Rect,
}

/// Whether one application's windows together cover the screen edge to edge and top to bottom —
/// below `top_inset`, the band a notch takes — which is what a full-screen space looks like
/// from outside. Together, because a full-screen window with a tab bar is two windows. Each edge
/// is allowed a point either way.
///
/// `frame` has `y` growing upward; the windows' bounds count down from the top of the primary
/// screen, `primary_height` tall.
pub fn is_covered<Owner: Ord + Copy>(
    frame: Rect,
    top_inset: f64,
    primary_height: f64,
    windows: &[OtherWindow<Owner>],
) -> bool {
    let top = primary_height - frame.max_y();
    let bottom = primary_height - frame.min_y();
    let mut spanning: Vec<&OtherWindow<Owner>> = windows
        .iter()
        .filter(|window| {
            (window.bounds.min_x() - frame.min_x()).abs() < 1.0
                && (window.bounds.width() - frame.width()).abs() < 1.0
                && window.bounds.min_y() >= top - 1.0
                && window.bounds.max_y() <= bottom + 1.0
        })
        .collect();
    spanning.sort_by(|a, b| a.bounds.min_y().total_cmp(&b.bounds.min_y()));
    let owners: std::collections::BTreeSet<Owner> =
        spanning.iter().map(|window| window.owner).collect();
    owners.into_iter().any(|owner| {
        // How far down the screen is covered so far; above the notch's band it need not be.
        let mut reach = top + top_inset;
        for window in spanning.iter().filter(|window| window.owner == owner) {
            if window.bounds.min_y() > reach + 1.0 {
                break;
            }
            reach = reach.max(window.bounds.max_y());
        }
        reach >= bottom - 1.0
    })
}

/// The count the beacon shows: past 99, "99+".
pub fn count_title(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// What the beacon says to a screen reader: the exact count, however the title shortens it.
pub fn accessibility_label(count: usize) -> String {
    if count == 1 {
        "1 chat waiting for a reply".to_owned()
    } else {
        format!("{count} chats waiting for a reply")
    }
}
