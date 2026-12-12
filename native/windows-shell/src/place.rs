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
