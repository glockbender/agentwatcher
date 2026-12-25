//! Where the widget and its hover card stand, how the widget is resized by an edge, how many of
//! its rows are out of sight, and where the settings file keeps its place and size.
//!
//! Rules over rectangles the caller measures: screens, the widget's frame, its rows. On screen,
//! `y` grows upward and a rectangle is named by its lower-left corner (`geometry`); the list of
//! rows counts downward, as `hidden_rows` says. What is not here: the lit edge under the pointer,
//! the drag in progress and the lock — the window's state, step 5.3 — and the height the widget
//! sizes itself to, which is measured from laid-out text.

use std::collections::BTreeMap;

use crate::geometry::{Point, Rect, Size};
use crate::json::JsonValue;
use crate::settings_file::{flag, number};
use crate::widget_settings::SettingWrite;

/// How wide the strip along each edge is that resizes the widget.
pub const EDGE_THICKNESS: f64 = 6.0;
/// How thick the lit band is: thinner than the strip it marks.
pub const HIGHLIGHT_THICKNESS: f64 = 3.0;
/// How far a corner's light runs along each of its two sides.
pub const CORNER_RUN: f64 = 26.0;

/// How deep into the widget a lit band reaches: the band is a stroke along the rounded outline,
/// and at a corner it curves inward by the corner's radius.
pub fn band_depth(corner_radius: f64) -> f64 {
    corner_radius + HIGHLIGHT_THICKNESS
}

/// An edge or a corner of the widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Bottom,
    Top,
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}

/// The strip a drag on `edge` starts in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeZone {
    pub rect: Rect,
    pub edge: Edge,
}

/// The strips along the widget's edges, corners listed first, as Swift lists them. They do not
/// overlap: a side's strip starts where its corners end, so a point is in one strip at most and
/// the order decides nothing. None for a widget not wider and taller than two strips. `y` grows
/// upward.
pub fn edge_zones(bounds: Rect, thickness: f64) -> Vec<EdgeZone> {
    if bounds.width() <= 2.0 * thickness || bounds.height() <= 2.0 * thickness {
        return Vec::new();
    }
    let inner = bounds.inset_by(thickness, thickness);
    let zone = |x: f64, y: f64, width: f64, height: f64, edge: Edge| EdgeZone {
        rect: Rect::new(x, y, width, height),
        edge,
    };
    vec![
        zone(
            bounds.min_x(),
            bounds.min_y(),
            thickness,
            thickness,
            Edge::BottomLeft,
        ),
        zone(
            inner.max_x(),
            bounds.min_y(),
            thickness,
            thickness,
            Edge::BottomRight,
        ),
        zone(
            bounds.min_x(),
            inner.max_y(),
            thickness,
            thickness,
            Edge::TopLeft,
        ),
        zone(
            inner.max_x(),
            inner.max_y(),
            thickness,
            thickness,
            Edge::TopRight,
        ),
        zone(
            bounds.min_x(),
            inner.min_y(),
            thickness,
            inner.height(),
            Edge::Left,
        ),
        zone(
            inner.max_x(),
            inner.min_y(),
            thickness,
            inner.height(),
            Edge::Right,
        ),
        zone(
            inner.min_x(),
            bounds.min_y(),
            inner.width(),
            thickness,
            Edge::Bottom,
        ),
        zone(
            inner.min_x(),
            inner.max_y(),
            inner.width(),
            thickness,
            Edge::Top,
        ),
    ]
}

/// The strip a point falls in, or `None` for the middle of the widget.
pub fn zone(point: Point, bounds: Rect) -> Option<EdgeZone> {
    edge_zones(bounds, EDGE_THICKNESS)
        .into_iter()
        .find(|zone| zone.rect.contains(point))
}

/// Which parts of the widget's outline are lit for `edge`: one whole side, or the two runs that
/// meet at a corner, never longer than the widget's shorter side. Windows onto the outline
/// `depth` deep — `band_depth` — through which the band is stroked. `y` grows upward.
pub fn highlight_rects(edge: Edge, bounds: Rect, depth: f64, corner_run: f64) -> Vec<Rect> {
    let run = corner_run.min(bounds.width().min(bounds.height()));
    let left = Rect::new(bounds.min_x(), bounds.min_y(), depth, bounds.height());
    let right = Rect::new(
        bounds.max_x() - depth,
        bounds.min_y(),
        depth,
        bounds.height(),
    );
    let bottom = Rect::new(bounds.min_x(), bounds.min_y(), bounds.width(), depth);
    let top = Rect::new(
        bounds.min_x(),
        bounds.max_y() - depth,
        bounds.width(),
        depth,
    );
    let along_x = |side: Rect, from_start: bool| {
        let x = if from_start {
            side.min_x()
        } else {
            side.max_x() - run
        };
        Rect::new(x, side.min_y(), run, side.height())
    };
    let along_y = |side: Rect, from_start: bool| {
        let y = if from_start {
            side.min_y()
        } else {
            side.max_y() - run
        };
        Rect::new(side.min_x(), y, side.width(), run)
    };
    match edge {
        Edge::Left => vec![left],
        Edge::Right => vec![right],
        Edge::Bottom => vec![bottom],
        Edge::Top => vec![top],
        Edge::BottomLeft => vec![along_y(left, true), along_x(bottom, true)],
        Edge::BottomRight => vec![along_y(right, true), along_x(bottom, false)],
        Edge::TopLeft => vec![along_y(left, false), along_x(top, true)],
        Edge::TopRight => vec![along_y(right, false), along_x(top, false)],
    }
}

/// Where the widget lands for a drag of `delta` on `edge`. `y` grows upward: dragging the bottom
/// edge down lowers the origin and raises the height. The minimum holds the opposite edge still,
/// so a widget that can shrink no further does not walk across the screen.
pub fn resized_frame(initial: Rect, edge: Edge, delta: Point, minimum: Size) -> Rect {
    let mut frame = initial;
    match edge {
        Edge::Left | Edge::TopLeft | Edge::BottomLeft => {
            frame.size.width = minimum.width.max(initial.width() - delta.x);
            frame.origin.x = initial.max_x() - frame.width();
        }
        Edge::Right | Edge::TopRight | Edge::BottomRight => {
            frame.size.width = minimum.width.max(initial.width() + delta.x);
        }
        Edge::Top | Edge::Bottom => {}
    }
    match edge {
        Edge::Bottom | Edge::BottomLeft | Edge::BottomRight => {
            frame.size.height = minimum.height.max(initial.height() - delta.y);
            frame.origin.y = initial.max_y() - frame.height();
        }
        Edge::Top | Edge::TopLeft | Edge::TopRight => {
            frame.size.height = minimum.height.max(initial.height() + delta.y);
        }
        Edge::Left | Edge::Right => {}
    }
    frame
}

/// Where the widget opens: its saved place on whichever screen still holds it, pulled inside that
/// screen by `margin`; without one, the upper-right corner of the primary screen. `y` grows
/// upward.
///
/// The saved place is the lower-left corner, and a widget grows downward: with more rows than it
/// was left with, that corner can lie under the screen the widget still stands on. No screen
/// holds the corner then, and the one the widget would cover most of is its screen.
pub fn origin(
    saved: Option<Point>,
    size: Size,
    visible_frames: &[Rect],
    primary_visible_frame: Rect,
    margin: f64,
) -> Point {
    let Some((saved, screen)) = saved.and_then(|saved| {
        let widget = Rect {
            origin: saved,
            size,
        };
        visible_frames
            .iter()
            .find(|frame| frame.contains(saved))
            .or_else(|| {
                visible_frames
                    .iter()
                    .filter(|frame| frame.shared_area(&widget) > 0.0)
                    .max_by(|one, other| {
                        one.shared_area(&widget)
                            .total_cmp(&other.shared_area(&widget))
                    })
            })
            .map(|screen| (saved, *screen))
    }) else {
        return Point::new(
            primary_visible_frame.max_x() - size.width - margin,
            primary_visible_frame.max_y() - size.height - margin,
        );
    };
    let minimum_x = screen.min_x() + margin;
    let maximum_x = minimum_x.max(screen.max_x() - size.width - margin);
    let minimum_y = screen.min_y() + margin;
    let maximum_y = minimum_y.max(screen.max_y() - size.height - margin);
    Point::new(
        saved.x.max(minimum_x).min(maximum_x),
        saved.y.max(minimum_y).min(maximum_y),
    )
}

/// The middle of a screen, where a lost widget is easiest to find; a widget larger than the
/// screen is pinned to its lower-left edge instead of hanging off both.
pub fn centered_origin(size: Size, visible_frame: Rect) -> Point {
    Point::new(
        visible_frame
            .min_x()
            .max(visible_frame.mid_x() - size.width / 2.0),
        visible_frame
            .min_y()
            .max(visible_frame.mid_y() - size.height / 2.0),
    )
}

/// The gap between a row and its hover card.
pub const CARD_ROW_GAP: f64 = 4.0;

/// Where the hover card goes for a row at this place on screen: just under the row, above it
/// when there is no room below, and inside the screen's usable area. Without a known screen,
/// just under the row. `y` grows upward.
pub fn card_origin(row: Rect, size: Size, visible_frame: Option<Rect>) -> Point {
    let mut origin = Point::new(row.min_x(), row.min_y() - size.height - CARD_ROW_GAP);
    let Some(visible) = visible_frame else {
        return origin;
    };
    origin.x = origin
        .x
        .max(visible.min_x())
        .min(visible.min_x().max(visible.max_x() - size.width));
    if origin.y < visible.min_y() {
        origin.y = row.max_y() + CARD_ROW_GAP;
    }
    origin.y = origin
        .y
        .max(visible.min_y())
        .min(visible.min_y().max(visible.max_y() - size.height));
    origin
}

/// How many rows are out of sight past each edge of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HiddenRows {
    pub above: usize,
    pub below: usize,
}

/// The space kept between the widget and a screen's edge.
pub const SCREEN_MARGIN: f64 = 16.0;

/// The most rows the widget's height follows until a person sizes it by hand: past them the list
/// scrolls.
pub const MOST_ROWS_FOLLOWED: usize = 8;

/// How much of a row has to lie past an edge before it counts as hidden: nearly a third of a
/// line gone is where a row stops being read and has to be scrolled to.
pub const HIDDEN_ROW_FRACTION: f64 = 0.3;

/// The rows past each edge of the visible part of the list, from the rows' real frames. The list
/// counts downward: a smaller `y` is higher up. Each edge is judged on its own, and only the
/// vertical axis counts — a row wider than the view is scrolled to, not hidden.
pub fn hidden_rows(row_frames: &[Rect], visible: Rect) -> HiddenRows {
    let is_past = |overhang: f64, row: &Rect| overhang > row.height() * HIDDEN_ROW_FRACTION;
    HiddenRows {
        above: row_frames
            .iter()
            .filter(|row| is_past(visible.min_y() - row.min_y(), row))
            .count(),
        below: row_frames
            .iter()
            .filter(|row| is_past(row.max_y() - visible.max_y(), row))
            .count(),
    }
}

/// The settings file's keys for the widget's place and size.
pub mod key {
    pub const ORIGIN_X: &str = "widgetOriginX";
    pub const ORIGIN_Y: &str = "widgetOriginY";
    pub const WIDTH: &str = "widgetWidth";
    pub const HEIGHT: &str = "widgetHeight";
    pub const SIZE_FOLLOWS_SESSIONS: &str = "widgetSizeFollowsSessions";
}

/// The smallest the tuned widget may be, and what a fresh file is written with: no lower than the
/// empty widget. The floor in force moves with the scale; the callers below take it.
pub const MINIMUM_SIZE: Size = Size::new(200.0, 84.0);
/// What a widget never resized is: wide enough for a name, and as short as allowed, since its
/// height follows the sessions.
pub const DEFAULT_SIZE: Size = Size::new(340.0, MINIMUM_SIZE.height);

/// What seeding writes: the default size, and whether it follows the sessions as the file
/// already means it. Read before anything is seeded — a size seeded first would read as one
/// chosen by hand.
pub fn default_values(settings: &BTreeMap<String, JsonValue>) -> BTreeMap<String, JsonValue> {
    BTreeMap::from([
        (key::WIDTH.to_owned(), JsonValue::Number(DEFAULT_SIZE.width)),
        (
            key::HEIGHT.to_owned(),
            JsonValue::Number(DEFAULT_SIZE.height),
        ),
        (
            key::SIZE_FOLLOWS_SESSIONS.to_owned(),
            JsonValue::Bool(size_follows_sessions(settings)),
        ),
    ])
}

/// Where the widget was left, if the file says.
pub fn saved_origin(settings: &BTreeMap<String, JsonValue>) -> Option<Point> {
    Some(Point::new(
        number(settings, key::ORIGIN_X)?,
        number(settings, key::ORIGIN_Y)?,
    ))
}

/// The size in the file, no smaller than `minimum`; the default when the file has none.
pub fn size(settings: &BTreeMap<String, JsonValue>, minimum: Size) -> Size {
    match (number(settings, key::WIDTH), number(settings, key::HEIGHT)) {
        (Some(width), Some(height)) => clamped_size(Size::new(width, height), minimum),
        _ => DEFAULT_SIZE,
    }
}

/// Whether the height follows the number of sessions. A file without the key was written before
/// the setting existed, when a size in the file meant the widget had been resized for good: it is
/// read the way that version read it.
pub fn size_follows_sessions(settings: &BTreeMap<String, JsonValue>) -> bool {
    flag(settings, key::SIZE_FOLLOWS_SESSIONS).unwrap_or_else(|| {
        number(settings, key::WIDTH).is_none() || number(settings, key::HEIGHT).is_none()
    })
}

pub fn save_origin(origin: Point) -> [SettingWrite; 2] {
    [
        SettingWrite {
            key: key::ORIGIN_X,
            value: JsonValue::Number(origin.x),
        },
        SettingWrite {
            key: key::ORIGIN_Y,
            value: JsonValue::Number(origin.y),
        },
    ]
}

/// A size chosen by hand, which also ends the following: a new session must not resize a widget
/// someone has just sized.
pub fn save_size(size: Size, minimum: Size) -> [SettingWrite; 3] {
    let clamped = clamped_size(size, minimum);
    [
        SettingWrite {
            key: key::WIDTH,
            value: JsonValue::Number(clamped.width),
        },
        SettingWrite {
            key: key::HEIGHT,
            value: JsonValue::Number(clamped.height),
        },
        SettingWrite {
            key: key::SIZE_FOLLOWS_SESSIONS,
            value: JsonValue::Bool(false),
        },
    ]
}

/// Back to following the sessions, with the default size written out rather than dropped.
pub fn reset_size() -> [SettingWrite; 3] {
    [
        SettingWrite {
            key: key::WIDTH,
            value: JsonValue::Number(DEFAULT_SIZE.width),
        },
        SettingWrite {
            key: key::HEIGHT,
            value: JsonValue::Number(DEFAULT_SIZE.height),
        },
        SettingWrite {
            key: key::SIZE_FOLLOWS_SESSIONS,
            value: JsonValue::Bool(true),
        },
    ]
}

pub fn clamped_size(size: Size, minimum: Size) -> Size {
    Size::new(
        size.width.max(minimum.width),
        size.height.max(minimum.height),
    )
}
