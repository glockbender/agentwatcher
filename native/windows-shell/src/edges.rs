//! The widget's edges: which strip of the window a point is in, which parts of the outline light
//! up, and where the window lands for a drag on an edge — the core's `widget_frame`, given in the
//! window's terms, `y` growing down. The core weighs `y` growing up; the turn is made here, as
//! `place` makes it for the opening place.

use agent_watch_core::geometry::{Point, Rect, Size};
use agent_watch_core::widget_frame::{
    CORNER_RUN, Edge, band_depth, highlight_rects, resized_frame, zone,
};

use crate::card::ScreenRect;

/// The widget's rounded corner in `ui/widget.slint`, which the lit band follows round: the same
/// at every size, as Swift's `windowCornerRadius`.
pub const CORNER_RADIUS: f64 = 12.0;

/// The strip of a `width` by `height` window that `(x, y)` is in, `y` from the window's top.
pub fn edge_at(x: f64, y: f64, width: f64, height: f64) -> Option<Edge> {
    zone(
        Point::new(x, height - y),
        Rect::new(0.0, 0.0, width, height),
    )
    .map(|zone| zone.edge)
}

/// The windows onto the outline that light up for `edge`, each as left, top, width and height in
/// the window, `y` from its top.
pub fn bands(edge: Edge, width: f64, height: f64) -> Vec<ScreenRect> {
    highlight_rects(
        edge,
        Rect::new(0.0, 0.0, width, height),
        band_depth(CORNER_RADIUS),
        CORNER_RUN,
    )
    .into_iter()
    .map(|band| ScreenRect {
        left: band.origin.x,
        top: height - (band.origin.y + band.size.height),
        width: band.size.width,
        height: band.size.height,
    })
    .collect()
}

/// Where a window that stood at `initial` lands when the pointer has moved by `moved` since the
/// press on `edge`; `y` grows down in both, and `minimum` is in the same pixels.
pub fn resized(initial: ScreenRect, edge: Edge, moved: (f64, f64), minimum: Size) -> ScreenRect {
    let frame = resized_frame(
        initial.upward(),
        edge,
        Point::new(moved.0, -moved.1),
        minimum,
    );
    ScreenRect {
        left: frame.origin.x,
        top: -(frame.origin.y + frame.size.height),
        width: frame.size.width,
        height: frame.size.height,
    }
}

/// The number the markup knows an edge by: 0 for none.
pub const fn number(edge: Option<Edge>) -> i32 {
    match edge {
        None => 0,
        Some(Edge::Left) => 1,
        Some(Edge::Right) => 2,
        Some(Edge::Top) => 3,
        Some(Edge::Bottom) => 4,
        Some(Edge::TopLeft) => 5,
        Some(Edge::TopRight) => 6,
        Some(Edge::BottomLeft) => 7,
        Some(Edge::BottomRight) => 8,
    }
}

/// The edge the markup's number names.
pub const fn edge(number: i32) -> Option<Edge> {
    match number {
        1 => Some(Edge::Left),
        2 => Some(Edge::Right),
        3 => Some(Edge::Top),
        4 => Some(Edge::Bottom),
        5 => Some(Edge::TopLeft),
        6 => Some(Edge::TopRight),
        7 => Some(Edge::BottomLeft),
        8 => Some(Edge::BottomRight),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::WidgetStyle;

    const fn rect(left: f64, top: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn a_point_near_the_windows_top_is_on_the_top_edge() {
        assert_eq!(edge_at(190.0, 2.0, 380.0, 98.0), Some(Edge::Top));
        assert_eq!(edge_at(190.0, 96.0, 380.0, 98.0), Some(Edge::Bottom));
        assert_eq!(edge_at(2.0, 2.0, 380.0, 98.0), Some(Edge::TopLeft));
        assert_eq!(edge_at(378.0, 96.0, 380.0, 98.0), Some(Edge::BottomRight));
        assert_eq!(edge_at(378.0, 50.0, 380.0, 98.0), Some(Edge::Right));
        assert_eq!(edge_at(190.0, 50.0, 380.0, 98.0), None);
    }

    #[test]
    fn the_top_band_lies_along_the_windows_top() {
        let depth = band_depth(CORNER_RADIUS);
        assert_eq!(
            bands(Edge::Top, 380.0, 98.0),
            [rect(0.0, 0.0, 380.0, depth)]
        );
        assert_eq!(
            bands(Edge::Bottom, 380.0, 98.0),
            [rect(0.0, 98.0 - depth, 380.0, depth)]
        );
        // A corner lights a run down its side from the top and one along the top.
        assert_eq!(
            bands(Edge::TopRight, 380.0, 98.0),
            [
                rect(380.0 - depth, 0.0, depth, CORNER_RUN),
                rect(380.0 - CORNER_RUN, 0.0, CORNER_RUN, depth)
            ]
        );
    }

    #[test]
    fn dragging_the_bottom_down_grows_the_window_and_keeps_its_top() {
        let at = rect(1000.0, 100.0, 380.0, 98.0);
        assert_eq!(
            resized(
                at,
                Edge::Bottom,
                (5.0, 40.0),
                WidgetStyle::STANDARD.minimum()
            ),
            rect(1000.0, 100.0, 380.0, 138.0)
        );
    }

    #[test]
    fn dragging_the_top_up_grows_the_window_and_keeps_its_bottom() {
        let at = rect(1000.0, 100.0, 380.0, 98.0);
        assert_eq!(
            resized(at, Edge::Top, (0.0, -30.0), WidgetStyle::STANDARD.minimum()),
            rect(1000.0, 70.0, 380.0, 128.0)
        );
    }

    #[test]
    fn a_corner_moves_both_of_its_sides_and_the_minimum_holds_the_far_edges() {
        let at = rect(1000.0, 100.0, 380.0, 98.0);
        assert_eq!(
            resized(
                at,
                Edge::TopLeft,
                (-20.0, -10.0),
                WidgetStyle::STANDARD.minimum()
            ),
            rect(980.0, 90.0, 400.0, 108.0)
        );
        // Far past the minimum: the right and bottom edges stay where they were.
        assert_eq!(
            resized(
                at,
                Edge::TopLeft,
                (500.0, 500.0),
                WidgetStyle::STANDARD.minimum()
            ),
            rect(1180.0, 132.0, 200.0, 66.0)
        );
    }

    #[test]
    fn every_edge_has_a_number_and_back() {
        for number in 0..=8 {
            assert_eq!(super::number(edge(number)), number);
        }
        assert_eq!(edge(9), None);
    }
}
