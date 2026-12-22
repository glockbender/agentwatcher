//! Where the widget opens and what is written when it is moved: the core's `origin`, given the
//! screens Windows names, with the place the settings file keeps.
//!
//! The file's `widgetOriginX` and `widgetOriginY` name, on Windows, the window's top-left corner in
//! the virtual screen's physical pixels, `y` growing down — not the lower-left corner in the
//! core's upward axis that the Mac's file holds. The widget's height follows its sessions and
//! Windows keeps its top still while it does, so the top-left is the corner that means the same
//! place however many rows the widget had when it was left. The translation into the core's terms
//! is made here, with the height the window has now.

use agent_watch_core::geometry::{Point, Size};
use agent_watch_core::widget_frame::{origin, save_origin};
use agent_watch_core::widget_settings::SettingWrite;

use crate::card::ScreenRect;

/// The space kept between the widget and a screen's edge, in logical pixels: Swift's.
pub const MARGIN: f64 = 16.0;

/// The top-left corner the widget opens at: `saved` on whichever work area still holds it,
/// pulled inside by `margin`; without one, or with a place no screen holds any more, the top
/// right of the primary work area. Physical pixels throughout, `y` growing down.
pub fn opening_top_left(
    saved: Option<(f64, f64)>,
    size: (f64, f64),
    work_areas: &[ScreenRect],
    primary: ScreenRect,
    margin: f64,
) -> (f64, f64) {
    let (width, height) = size;
    // The core looks for a screen that holds the lower corner. A widget left low on its screen
    // and taller now would have that corner under the screen and lose its place: raised first.
    let saved = saved.map(|at| raised(at, height, work_areas, margin).unwrap_or(at));
    // The core weighs the lower-left corner, so the saved top-left becomes one at today's height.
    let saved = saved.map(|(left, top)| Point::new(left, -(top + height)));
    let frames: Vec<_> = work_areas.iter().map(|area| area.upward()).collect();
    let at = origin(
        saved,
        Size::new(width, height),
        &frames,
        primary.upward(),
        margin,
    );
    (at.x, -(at.y + height))
}

/// Where a widget `height` high at `top_left` goes when it reaches past the end of the work area
/// its corner is on: up, to `margin` above that end, but not past the area's top. `None` while it
/// fits, or on no screen.
pub fn raised(
    top_left: (f64, f64),
    height: f64,
    work_areas: &[ScreenRect],
    margin: f64,
) -> Option<(f64, f64)> {
    let (left, top) = top_left;
    let area = work_areas.iter().find(|area| {
        left >= area.left
            && left < area.left + area.width
            && top >= area.top
            && top < area.top + area.height
    })?;
    let end = area.top + area.height;
    (top + height > end).then(|| (left, (end - margin - height).max(area.top)))
}

/// What a widget left at `top_left` writes into the settings file.
pub fn moved_to(top_left: (i32, i32)) -> [SettingWrite; 2] {
    save_origin(Point::new(f64::from(top_left.0), f64::from(top_left.1)))
}

#[cfg(test)]
mod tests {
    use agent_watch_core::json::JsonValue;

    use super::*;

    const fn area(left: f64, top: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect {
            left,
            top,
            width,
            height,
        }
    }

    const PRIMARY: ScreenRect = area(0.0, 0.0, 1920.0, 1040.0);
    /// A second screen to the left of the primary, taller and starting higher.
    const LEFT: ScreenRect = area(-1280.0, -200.0, 1280.0, 1400.0);

    #[test]
    fn a_widget_never_placed_opens_at_the_top_right_of_the_primary_screen() {
        assert_eq!(
            opening_top_left(None, (380.0, 98.0), &[PRIMARY, LEFT], PRIMARY, 16.0),
            (1524.0, 16.0)
        );
    }

    #[test]
    fn a_saved_place_holds_on_any_screen_whatever_the_height_now() {
        for height in [46.0, 98.0, 202.0] {
            assert_eq!(
                opening_top_left(
                    Some((-900.0, -150.0)),
                    (380.0, height),
                    &[PRIMARY, LEFT],
                    PRIMARY,
                    16.0
                ),
                (-900.0, -150.0),
                "{height}"
            );
        }
    }

    #[test]
    fn a_place_near_the_edge_is_pulled_inside_its_screen() {
        assert_eq!(
            opening_top_left(
                Some((1800.0, 990.0)),
                (380.0, 46.0),
                &[PRIMARY, LEFT],
                PRIMARY,
                16.0
            ),
            (1524.0, 978.0)
        );
    }

    #[test]
    fn a_widget_that_outgrows_its_screen_moves_up_and_not_sideways() {
        let areas = [PRIMARY, LEFT];
        assert_eq!(raised((700.0, 900.0), 98.0, &areas, 16.0), None, "it fits");
        assert_eq!(
            raised((700.0, 900.0), 236.0, &areas, 16.0),
            Some((700.0, 788.0))
        );
        assert_eq!(
            raised((-900.0, 1150.0), 98.0, &areas, 16.0),
            Some((-900.0, 1086.0)),
            "on the screen its corner is on"
        );
        assert_eq!(
            raised((700.0, 900.0), 1100.0, &areas, 16.0),
            Some((700.0, 0.0)),
            "taller than the screen, its top is what shows"
        );
        assert_eq!(raised((5000.0, 900.0), 236.0, &areas, 16.0), None);
        assert_eq!(
            opening_top_left(Some((700.0, 1000.0)), (380.0, 74.0), &areas, PRIMARY, 16.0),
            (700.0, 950.0),
            "left low, it opens there and not in the corner"
        );
    }

    #[test]
    fn a_place_on_a_screen_gone_since_opens_at_the_top_right() {
        assert_eq!(
            opening_top_left(
                Some((-900.0, -150.0)),
                (380.0, 46.0),
                &[PRIMARY],
                PRIMARY,
                24.0
            ),
            (1516.0, 24.0)
        );
    }

    #[test]
    fn a_move_writes_the_top_left_corner() {
        let [x, y] = moved_to((-640, 12));
        assert_eq!(
            (x.key, x.value),
            ("widgetOriginX", JsonValue::Number(-640.0))
        );
        assert_eq!((y.key, y.value), ("widgetOriginY", JsonValue::Number(12.0)));
    }
}
