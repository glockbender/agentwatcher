//! Where the widget opens, which edge a press resizes, what the settings file keeps of its
//! frame, where the hover card opens and how many rows the scroll hides.
//!
//! The cases named as in Swift are the geometry of `WidgetEdgeHighlightTests` — the lit edge
//! under the pointer, the drag in progress, the lock and the container are the window's, step
//! 5.3 — all of `HUDPlacementTests`, the placement cases of `SessionHoverCardTests`, all of
//! `HiddenRowCountTests` and the four cases of `PreferenceSeedingTests` about the widget's frame,
//! with the same numbers. Swift's frame store writes into the file; here
//! a save answers with its writes and the test puts them into the table, as `widget_settings`
//! does. The cases after each group exist only here.

#![expect(
    clippy::float_cmp,
    reason = "every value here is a small whole number or a half, exact in binary, and a frame a \
              hair off is a frame in the wrong place"
)]

use std::collections::BTreeMap;

use agent_watch_core::JsonValue;
use agent_watch_core::geometry::{Point, Rect, Size};
use agent_watch_core::settings_file::seed;
use agent_watch_core::widget_frame::{
    CARD_ROW_GAP, CORNER_RUN, DEFAULT_SIZE, EDGE_THICKNESS, Edge, EdgeZone, HIGHLIGHT_THICKNESS,
    HiddenRows, MINIMUM_SIZE, band_depth, card_origin, centered_origin, default_values, edge_zones,
    hidden_rows, highlight_rects, key, origin, reset_size, resized_frame, save_origin, save_size,
    saved_origin, size, size_follows_sessions, zone,
};
use agent_watch_core::widget_settings::SettingWrite;

type Settings = BTreeMap<String, JsonValue>;

/// The radius of the widget's corners, `WidgetStyle.windowCornerRadius` in Swift: the shell's, handed
/// to `band_depth`.
const CORNER_RADIUS: f64 = 10.0;

// MARK: - Which strip a point belongs to (`WidgetEdgeHighlightTests`)

const BOUNDS: Rect = Rect::new(0.0, 0.0, 300.0, 120.0);

fn edge_at(point: Point) -> Option<Edge> {
    zone(point, BOUNDS).map(|zone| zone.edge)
}

fn highlight(edge: Edge, bounds: Rect) -> Vec<Rect> {
    highlight_rects(edge, bounds, band_depth(CORNER_RADIUS), CORNER_RUN)
}

const ALL_EDGES: [Edge; 8] = [
    Edge::Left,
    Edge::Right,
    Edge::Top,
    Edge::Bottom,
    Edge::BottomLeft,
    Edge::BottomRight,
    Edge::TopLeft,
    Edge::TopRight,
];

#[test]
fn every_border_strip_has_a_zone_and_the_middle_has_none() {
    let zones = edge_zones(BOUNDS, EDGE_THICKNESS);

    assert_eq!(zones.len(), 8, "four edges and four corners");
    assert_eq!(
        zone(Point::new(BOUNDS.mid_x(), BOUNDS.mid_y()), BOUNDS),
        None,
        "the middle of the widget resizes nothing"
    );
}

/// A corner resizes in two directions at once, so where a corner and an edge overlap the corner
/// is the more useful answer.
#[test]
fn a_corner_wins_over_the_edges_it_overlaps() {
    let corner = Point::new(BOUNDS.min_x() + 1.0, BOUNDS.min_y() + 1.0);

    assert_eq!(edge_at(corner), Some(Edge::BottomLeft));
}

#[test]
fn each_side_answers_with_its_own_edge() {
    assert_eq!(
        edge_at(Point::new(BOUNDS.min_x() + 1.0, BOUNDS.mid_y())),
        Some(Edge::Left)
    );
    assert_eq!(
        edge_at(Point::new(BOUNDS.max_x() - 1.0, BOUNDS.mid_y())),
        Some(Edge::Right)
    );
    // Unflipped coordinates: the origin is at the bottom of the widget.
    assert_eq!(
        edge_at(Point::new(BOUNDS.mid_x(), BOUNDS.min_y() + 1.0)),
        Some(Edge::Bottom)
    );
    assert_eq!(
        edge_at(Point::new(BOUNDS.mid_x(), BOUNDS.max_y() - 1.0)),
        Some(Edge::Top)
    );
}

/// A widget squeezed to nothing would be all border, and every point would claim to resize in
/// some direction.
#[test]
fn a_widget_too_small_to_have_edges_claims_none() {
    assert!(edge_zones(Rect::new(0.0, 0.0, 8.0, 8.0), EDGE_THICKNESS).is_empty());
}

// MARK: - What gets lit

#[test]
fn a_side_is_lit_along_its_whole_length() {
    let rects = highlight(Edge::Left, BOUNDS);

    assert_eq!(rects.len(), 1);
    let [rect] = rects.as_slice() else {
        panic!("one band for a side");
    };
    assert_eq!(
        rect.min_x(),
        BOUNDS.min_x(),
        "the band sits on the border, not beside it"
    );
    assert_eq!(rect.height(), BOUNDS.height());
    // Deeper than the band that gets painted: the stroke curves inward at each end of the side,
    // and a window as narrow as the stroke would cut those curves off.
    assert!(rect.width() > HIGHLIGHT_THICKNESS);
    assert_eq!(rect.width(), band_depth(CORNER_RADIUS));
}

/// A corner's own zone is six points square. Lit alone it reads as a speck, so both of its sides
/// are lit for a short run instead.
#[test]
fn a_corner_lights_both_of_its_sides() {
    let rects = highlight(Edge::BottomRight, BOUNDS);

    assert_eq!(rects.len(), 2);
    for rect in rects {
        assert!(
            (rect.max_x() - BOUNDS.max_x()).abs() <= 0.01,
            "both bands reach the corner they mark"
        );
        assert!((rect.min_y() - BOUNDS.min_y()).abs() <= 0.01);
    }
}

/// Whether `inner` lies wholly inside `outer`, edges included.
fn holds(outer: &Rect, inner: &Rect) -> bool {
    outer.min_x() <= inner.min_x()
        && inner.max_x() <= outer.max_x()
        && outer.min_y() <= inner.min_y()
        && inner.max_y() <= outer.max_y()
}

#[test]
fn no_band_ever_leaves_the_widget() {
    for edge in ALL_EDGES {
        for rect in highlight(edge, BOUNDS) {
            assert!(holds(&BOUNDS, &rect), "{edge:?} painted outside the widget");
        }
    }
}

/// A widget narrower than a corner's run would have both of a corner's bands cover the whole
/// side, which reads as two full edges rather than a corner.
#[test]
fn a_corner_run_never_exceeds_the_widget() {
    let narrow = Rect::new(0.0, 0.0, 40.0, 30.0);

    for rect in highlight(Edge::TopLeft, narrow) {
        assert!(holds(&narrow, &rect));
    }
}

// MARK: - The drag the strip performs

/// Screen coordinates: `y` grows upward, so dragging the bottom edge downward is a negative `dy`
/// that lowers the origin and raises the height.
#[test]
fn dragging_each_side_moves_only_that_side() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);
    let minimum = Size::new(100.0, 50.0);
    let resized = |edge, dx, dy| resized_frame(initial, edge, Point::new(dx, dy), minimum);

    assert_eq!(
        resized(Edge::Right, 40.0, 0.0),
        Rect::new(100.0, 200.0, 340.0, 120.0)
    );
    assert_eq!(
        resized(Edge::Left, -40.0, 0.0),
        Rect::new(60.0, 200.0, 340.0, 120.0)
    );
    assert_eq!(
        resized(Edge::Top, 0.0, 30.0),
        Rect::new(100.0, 200.0, 300.0, 150.0)
    );
    assert_eq!(
        resized(Edge::Bottom, 0.0, -30.0),
        Rect::new(100.0, 170.0, 300.0, 150.0)
    );
}

#[test]
fn a_corner_moves_both_of_its_sides_at_once() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);

    let frame = resized_frame(
        initial,
        Edge::BottomLeft,
        Point::new(-40.0, -30.0),
        Size::new(100.0, 50.0),
    );

    assert_eq!(frame, Rect::new(60.0, 170.0, 340.0, 150.0));
}

/// A window that has shrunk as far as it goes must stop, not carry on walking across the screen:
/// the edge being dragged stops while the opposite edge stays where it was.
#[test]
fn shrinking_past_the_minimum_holds_the_opposite_edge_still() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);
    let minimum = Size::new(220.0, 96.0);

    let frame = resized_frame(initial, Edge::BottomLeft, Point::new(500.0, 500.0), minimum);

    assert_eq!(frame.size, minimum);
    assert_eq!(
        frame.max_x(),
        initial.max_x(),
        "the right edge was not being dragged"
    );
    assert_eq!(frame.max_y(), initial.max_y(), "nor the top one");
}

// Only here: the edges of the strips, every corner, the run cut short, the other corners'
// drags.

/// The strips in the order they are asked — corners first — and exactly where each lies: six
/// points along the border, the corners six points square.
#[test]
fn the_strips_lie_along_the_border_corners_first() {
    let zones = edge_zones(BOUNDS, EDGE_THICKNESS);
    let expected = [
        (Rect::new(0.0, 0.0, 6.0, 6.0), Edge::BottomLeft),
        (Rect::new(294.0, 0.0, 6.0, 6.0), Edge::BottomRight),
        (Rect::new(0.0, 114.0, 6.0, 6.0), Edge::TopLeft),
        (Rect::new(294.0, 114.0, 6.0, 6.0), Edge::TopRight),
        (Rect::new(0.0, 6.0, 6.0, 108.0), Edge::Left),
        (Rect::new(294.0, 6.0, 6.0, 108.0), Edge::Right),
        (Rect::new(6.0, 0.0, 288.0, 6.0), Edge::Bottom),
        (Rect::new(6.0, 114.0, 288.0, 6.0), Edge::Top),
    ]
    .map(|(rect, edge)| EdgeZone { rect, edge });

    assert_eq!(zones, expected);
}

#[test]
fn each_corner_answers_with_its_own_corner() {
    assert_eq!(edge_at(Point::new(1.0, 1.0)), Some(Edge::BottomLeft));
    assert_eq!(edge_at(Point::new(299.0, 1.0)), Some(Edge::BottomRight));
    assert_eq!(edge_at(Point::new(1.0, 119.0)), Some(Edge::TopLeft));
    assert_eq!(edge_at(Point::new(299.0, 119.0)), Some(Edge::TopRight));
}

/// Where one strip ends the next begins, and the widget's own far edges are outside it: a point
/// belongs to the strip whose minimum edge it lies on.
#[test]
fn a_point_on_the_line_between_two_strips_belongs_to_the_one_it_starts() {
    assert_eq!(edge_at(Point::new(1.0, 5.5)), Some(Edge::BottomLeft));
    assert_eq!(edge_at(Point::new(1.0, 6.0)), Some(Edge::Left));
    assert_eq!(edge_at(Point::new(294.0, 60.0)), Some(Edge::Right));
    assert_eq!(edge_at(Point::new(293.5, 60.0)), None);
    assert_eq!(edge_at(Point::new(6.0, 60.0)), None);
    assert_eq!(edge_at(Point::new(5.5, 60.0)), Some(Edge::Left));
    assert_eq!(edge_at(Point::new(300.0, 60.0)), None);
    assert_eq!(edge_at(Point::new(150.0, 120.0)), None);
}

/// Exactly two strips wide leaves no middle to drag the widget by: no strips. Half a point more
/// and there are.
#[test]
fn a_widget_needs_more_than_two_strips_each_way() {
    let thickness = EDGE_THICKNESS;

    assert!(edge_zones(Rect::new(0.0, 0.0, 2.0 * thickness, 100.0), thickness).is_empty());
    assert!(edge_zones(Rect::new(0.0, 0.0, 100.0, 2.0 * thickness), thickness).is_empty());
    assert_eq!(
        edge_zones(Rect::new(0.0, 0.0, 2.0 * thickness + 0.5, 100.0), thickness).len(),
        8
    );
    assert_eq!(
        edge_zones(Rect::new(0.0, 0.0, 100.0, 2.0 * thickness + 0.5), thickness).len(),
        8
    );
}

/// What each edge lights, exactly: a whole side `band_depth` deep, or a corner's two runs.
#[test]
fn every_edge_lights_its_own_part_of_the_outline() {
    let lit = |edge| highlight(edge, BOUNDS);

    assert_eq!(lit(Edge::Left), [Rect::new(0.0, 0.0, 13.0, 120.0)]);
    assert_eq!(lit(Edge::Right), [Rect::new(287.0, 0.0, 13.0, 120.0)]);
    assert_eq!(lit(Edge::Bottom), [Rect::new(0.0, 0.0, 300.0, 13.0)]);
    assert_eq!(lit(Edge::Top), [Rect::new(0.0, 107.0, 300.0, 13.0)]);
    assert_eq!(
        lit(Edge::BottomLeft),
        [
            Rect::new(0.0, 0.0, 13.0, 26.0),
            Rect::new(0.0, 0.0, 26.0, 13.0)
        ]
    );
    assert_eq!(
        lit(Edge::BottomRight),
        [
            Rect::new(287.0, 0.0, 13.0, 26.0),
            Rect::new(274.0, 0.0, 26.0, 13.0)
        ]
    );
    assert_eq!(
        lit(Edge::TopLeft),
        [
            Rect::new(0.0, 94.0, 13.0, 26.0),
            Rect::new(0.0, 107.0, 26.0, 13.0)
        ]
    );
    assert_eq!(
        lit(Edge::TopRight),
        [
            Rect::new(287.0, 94.0, 13.0, 26.0),
            Rect::new(274.0, 107.0, 26.0, 13.0)
        ]
    );
}

/// A widget shorter than a corner's run cuts the run to its shorter side.
#[test]
fn the_corner_run_is_cut_to_the_shorter_side() {
    let small = Rect::new(0.0, 0.0, 20.0, 16.0);

    assert_eq!(
        highlight(Edge::TopLeft, small),
        [
            Rect::new(0.0, 0.0, 13.0, 16.0),
            Rect::new(0.0, 3.0, 16.0, 13.0)
        ]
    );
}

#[test]
fn the_other_corners_move_their_own_two_sides() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);
    let minimum = Size::new(100.0, 50.0);
    let resized = |edge, dx, dy| resized_frame(initial, edge, Point::new(dx, dy), minimum);

    assert_eq!(
        resized(Edge::TopRight, 40.0, 30.0),
        Rect::new(100.0, 200.0, 340.0, 150.0)
    );
    assert_eq!(
        resized(Edge::BottomRight, 40.0, -30.0),
        Rect::new(100.0, 170.0, 340.0, 150.0)
    );
    assert_eq!(
        resized(Edge::TopLeft, -40.0, 30.0),
        Rect::new(60.0, 200.0, 340.0, 150.0)
    );
}

/// A side moves along one axis only: the pointer drifting the other way changes nothing.
#[test]
fn a_side_ignores_the_drag_across_it() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);
    let minimum = Size::new(100.0, 50.0);
    let resized = |edge, dx, dy| resized_frame(initial, edge, Point::new(dx, dy), minimum);

    assert_eq!(
        resized(Edge::Left, -40.0, 99.0),
        Rect::new(60.0, 200.0, 340.0, 120.0)
    );
    assert_eq!(
        resized(Edge::Right, 40.0, 99.0),
        Rect::new(100.0, 200.0, 340.0, 120.0)
    );
    assert_eq!(
        resized(Edge::Top, 99.0, 30.0),
        Rect::new(100.0, 200.0, 300.0, 150.0)
    );
    assert_eq!(
        resized(Edge::Bottom, 99.0, -30.0),
        Rect::new(100.0, 170.0, 300.0, 150.0)
    );
}

/// Dragging the right or the top edge past the minimum stops it there, the origin unmoved.
#[test]
fn shrinking_the_right_or_the_top_edge_past_the_minimum_stops_it() {
    let initial = Rect::new(100.0, 200.0, 300.0, 120.0);
    let minimum = Size::new(220.0, 96.0);

    assert_eq!(
        resized_frame(initial, Edge::TopRight, Point::new(-500.0, -500.0), minimum),
        Rect::new(100.0, 200.0, 220.0, 96.0)
    );
}

// MARK: - Where the widget opens (`HUDPlacementTests`)

const PRIMARY_SCREEN: Rect = Rect::new(0.0, 0.0, 1_440.0, 900.0);
const SECONDARY_SCREEN: Rect = Rect::new(1_440.0, 0.0, 1_920.0, 1_080.0);
const WIDGET_SIZE: Size = Size::new(360.0, 160.0);
const MARGIN: f64 = 16.0;

fn placed(saved: Option<Point>, screens: &[Rect]) -> Point {
    origin(saved, WIDGET_SIZE, screens, PRIMARY_SCREEN, MARGIN)
}

#[test]
fn uses_the_upper_right_corner_of_the_primary_screen_without_saved_position() {
    assert_eq!(
        placed(None, &[PRIMARY_SCREEN, SECONDARY_SCREEN]),
        Point::new(1_064.0, 724.0)
    );
}

#[test]
fn restores_a_valid_position_on_another_connected_screen() {
    assert_eq!(
        placed(
            Some(Point::new(1_800.0, 600.0)),
            &[PRIMARY_SCREEN, SECONDARY_SCREEN]
        ),
        Point::new(1_800.0, 600.0)
    );
}

#[test]
fn moves_an_off_screen_saved_position_inside_the_primary_screen() {
    assert_eq!(
        placed(Some(Point::new(4_000.0, -100.0)), &[PRIMARY_SCREEN]),
        Point::new(1_064.0, 724.0)
    );
}

/// The widget keeps its top while rows come, so its saved lower corner goes under the screen.
#[test]
fn a_widget_that_grew_past_the_bottom_stays_on_its_screen() {
    let screens = [PRIMARY_SCREEN, SECONDARY_SCREEN];
    assert_eq!(
        placed(Some(Point::new(300.0, -40.0)), &screens),
        Point::new(300.0, MARGIN)
    );
    assert_eq!(
        placed(Some(Point::new(2_000.0, -40.0)), &screens),
        Point::new(2_000.0, MARGIN)
    );
    // Across two screens: the one that shows more of it.
    assert_eq!(
        placed(Some(Point::new(1_400.0, -40.0)), &screens),
        Point::new(1_440.0 + MARGIN, MARGIN)
    );
    // Touching a screen is not standing on it.
    assert_eq!(
        placed(Some(Point::new(300.0, -160.0)), &screens),
        Point::new(1_064.0, 724.0)
    );
}

#[test]
fn clamps_a_restored_position_when_the_widget_grew() {
    assert_eq!(
        placed(Some(Point::new(1_200.0, 800.0)), &[PRIMARY_SCREEN]),
        Point::new(1_064.0, 724.0)
    );
}

/// A reset is about finding the widget again, so it goes to the middle rather than back to the
/// corner a first launch uses.
#[test]
fn the_reset_position_is_the_middle_of_the_screen() {
    let origin = centered_origin(WIDGET_SIZE, PRIMARY_SCREEN);

    assert_eq!(origin, Point::new(540.0, 370.0));
    assert_eq!(origin.x + WIDGET_SIZE.width / 2.0, PRIMARY_SCREEN.mid_x());
    assert_eq!(origin.y + WIDGET_SIZE.height / 2.0, PRIMARY_SCREEN.mid_y());
}

/// Centring a widget wider than its screen would hang it off both edges at once, leaving nothing
/// to grab.
#[test]
fn a_widget_larger_than_its_screen_is_pinned_to_the_near_edge() {
    let tiny = Rect::new(100.0, 50.0, 200.0, 100.0);

    assert_eq!(centered_origin(WIDGET_SIZE, tiny), Point::new(100.0, 50.0));
}

// The three cases of the frame store, over a table of values.

/// The settings file as the frame store reads and writes it.
#[derive(Default)]
struct Store {
    settings: Settings,
}

impl Store {
    /// A store over this file, seeded as a launch seeds it.
    fn launched(settings: Settings) -> Self {
        let mut store = Self { settings };
        store.seed();
        store
    }

    /// What a launch does to the file: the defaults, read from the file before anything goes
    /// in.
    fn seed(&mut self) {
        let defaults = default_values(&self.settings);
        seed(&mut self.settings, &defaults);
    }

    fn write(&mut self, writes: impl IntoIterator<Item = SettingWrite>) {
        for write in writes {
            self.settings.insert(write.key.to_owned(), write.value);
        }
    }

    fn size(&self) -> Size {
        size(&self.settings, MINIMUM_SIZE)
    }

    fn size_follows_sessions(&self) -> bool {
        size_follows_sessions(&self.settings)
    }
}

fn file(values: &[(&str, JsonValue)]) -> Settings {
    values
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

#[test]
fn position_store_persists_the_most_recent_origin() {
    let mut store = Store::default();

    store.write(save_origin(Point::new(350.0, 400.0)));

    assert_eq!(
        saved_origin(&store.settings),
        Some(Point::new(350.0, 400.0))
    );
}

/// Following the session count is a value, not a missing size, so an untouched widget has both a
/// size to open at and a stated reason the height keeps moving.
#[test]
fn the_widget_sizes_itself_until_it_is_resized_by_hand() {
    let mut store = Store::default();

    assert!(
        store.size_follows_sessions(),
        "an untouched widget must stay free to size itself"
    );
    assert_eq!(store.size(), DEFAULT_SIZE);

    store.write(save_size(Size::new(420.0, 260.0), MINIMUM_SIZE));
    assert_eq!(store.size(), Size::new(420.0, 260.0));
    assert!(
        !store.size_follows_sessions(),
        "a size chosen by hand is what ends the following"
    );

    store.write(reset_size());
    assert!(store.size_follows_sessions());
    assert_eq!(
        store.size(),
        DEFAULT_SIZE,
        "a reset writes the size back, it does not drop it"
    );
}

#[test]
fn a_saved_size_is_never_smaller_than_the_widget_can_usefully_be() {
    let mut store = Store::default();

    store.write(save_size(Size::new(10.0, 10.0), MINIMUM_SIZE));

    assert_eq!(store.size(), MINIMUM_SIZE);
}

// Only here: the edges of the screens, the seeding of the file, what a file holds by hand.

/// Two screens share an edge, and a saved place on it belongs to the one it starts.
#[test]
fn a_saved_place_on_the_edge_between_two_screens_is_on_the_second() {
    let saved = Some(Point::new(1_440.0, 600.0));

    assert_eq!(
        placed(saved, &[PRIMARY_SCREEN, SECONDARY_SCREEN]),
        Point::new(1_456.0, 600.0),
        "inside the second screen by the margin"
    );
    assert_eq!(
        placed(saved, &[PRIMARY_SCREEN]),
        Point::new(1_064.0, 724.0),
        "on no screen without the second"
    );
}

#[test]
fn a_saved_place_in_the_corner_of_a_screen_is_pulled_in_by_the_margin() {
    assert_eq!(
        placed(Some(Point::new(0.0, 0.0)), &[PRIMARY_SCREEN]),
        Point::new(16.0, 16.0)
    );
}

/// A widget larger than the screen that holds its place is pinned at the margin from the lower
/// left, rather than pushed off the far side.
#[test]
fn a_widget_larger_than_the_screen_it_was_left_on_is_pinned_at_the_margin() {
    let tiny = Rect::new(0.0, 0.0, 200.0, 100.0);

    assert_eq!(
        origin(
            Some(Point::new(50.0, 50.0)),
            WIDGET_SIZE,
            &[tiny],
            PRIMARY_SCREEN,
            MARGIN
        ),
        Point::new(16.0, 16.0)
    );
}

/// The first launch goes by the primary screen's usable area, wherever that starts.
#[test]
fn the_first_place_is_the_corner_of_the_primary_screens_usable_area() {
    let usable = Rect::new(0.0, 80.0, 1_440.0, 790.0);

    assert_eq!(
        origin(None, WIDGET_SIZE, &[usable], usable, MARGIN),
        Point::new(1_064.0, 694.0)
    );
}

/// Each axis is pinned on its own: a widget taller than the screen but narrower is still centred
/// across it.
#[test]
fn a_widget_taller_than_its_screen_is_still_centred_across_it() {
    let wide = Rect::new(10.0, 20.0, 1_000.0, 100.0);

    assert_eq!(centered_origin(WIDGET_SIZE, wide), Point::new(330.0, 20.0));
}

#[test]
fn a_place_needs_both_coordinates() {
    assert_eq!(
        saved_origin(&file(&[(key::ORIGIN_X, JsonValue::Number(1.0))])),
        None
    );
    assert_eq!(
        saved_origin(&file(&[(key::ORIGIN_Y, JsonValue::Number(1.0))])),
        None
    );
}

// Four cases of `PreferenceSeedingTests`, named as in Swift: the ones about the widget's frame.

/// The size is seeded like everything else, and what used to be its absence is now a value
/// beside it: `widgetSizeFollowsSessions`. A widget that has never been resized still has a size
/// to open at and still follows the session count.
#[test]
fn the_widgets_size_is_seeded_along_with_the_reason_it_keeps_moving() {
    let store = Store::launched(Settings::new());

    assert_eq!(
        store.settings.get(key::WIDTH),
        Some(&JsonValue::Number(DEFAULT_SIZE.width))
    );
    assert_eq!(
        store.settings.get(key::HEIGHT),
        Some(&JsonValue::Number(DEFAULT_SIZE.height))
    );
    assert_eq!(
        store.settings.get(key::SIZE_FOLLOWS_SESSIONS),
        Some(&JsonValue::Bool(true))
    );
}

/// The one key still written by nothing at launch, because there is no answer to write: where
/// the widget goes depends on the screen.
#[test]
fn the_position_is_written_at_the_first_placement_rather_than_seeded() {
    let store = Store::launched(Settings::new());

    assert_eq!(store.settings.get(key::ORIGIN_X), None);
    assert_eq!(store.settings.get(key::ORIGIN_Y), None);
    assert_eq!(saved_origin(&store.settings), None);
}

/// A widget resized by hand before `widgetSizeFollowsSessions` existed keeps that size on the
/// launch that adds the key. Seeding a plain `true` would hand every such widget back to the
/// session count while the file still named the size.
#[test]
fn a_widget_resized_before_the_key_existed_is_not_handed_back_to_the_session_count() {
    // The file exactly as the previous version left it: a size, and nothing about following the
    // session count.
    let mut store = Store {
        settings: file(&[
            (key::WIDTH, JsonValue::Number(380.0)),
            (key::HEIGHT, JsonValue::Number(300.0)),
        ]),
    };

    assert!(
        !store.size_follows_sessions(),
        "a size with no key beside it is the old way of saying the widget was resized"
    );

    store.seed();

    assert_eq!(
        store.settings.get(key::SIZE_FOLLOWS_SESSIONS),
        Some(&JsonValue::Bool(false))
    );
    assert_eq!(store.size(), Size::new(380.0, 300.0));
}

/// The other half of the same rule: a file from before the key that never carried a size is a
/// widget that was never resized, and it goes on sizing itself.
#[test]
fn a_widget_never_resized_before_the_key_existed_goes_on_following() {
    let mut store = Store::default();

    assert!(store.size_follows_sessions());

    store.seed();

    assert_eq!(
        store.settings.get(key::SIZE_FOLLOWS_SESSIONS),
        Some(&JsonValue::Bool(true))
    );
}

/// Half a size is no size: the file is read as one never resized.
#[test]
fn a_file_with_half_a_size_is_read_as_never_resized() {
    let store = file(&[(key::WIDTH, JsonValue::Number(420.0))]);

    assert!(size_follows_sessions(&store));
    assert_eq!(size(&store, MINIMUM_SIZE), DEFAULT_SIZE);
    assert!(size_follows_sessions(&file(&[(
        key::HEIGHT,
        JsonValue::Number(260.0)
    )])));
}

/// Once the file says, the size in it no longer decides.
#[test]
fn the_stated_setting_wins_over_the_size_in_the_file() {
    let following_with_a_size = file(&[
        (key::WIDTH, JsonValue::Number(420.0)),
        (key::HEIGHT, JsonValue::Number(260.0)),
        (key::SIZE_FOLLOWS_SESSIONS, JsonValue::Bool(true)),
    ]);
    let fixed_without_a_size = file(&[(key::SIZE_FOLLOWS_SESSIONS, JsonValue::Bool(false))]);

    assert!(size_follows_sessions(&following_with_a_size));
    assert!(!size_follows_sessions(&fixed_without_a_size));
}

/// A size typed into the file by hand is held to the floor in force when it is read.
#[test]
fn a_size_below_the_floor_in_the_file_is_read_as_the_floor() {
    let store = file(&[
        (key::WIDTH, JsonValue::Number(10.0)),
        (key::HEIGHT, JsonValue::Number(500.0)),
    ]);

    assert_eq!(size(&store, MINIMUM_SIZE), Size::new(200.0, 500.0));
    assert_eq!(
        size(&store, Size::new(300.0, 600.0)),
        Size::new(300.0, 600.0)
    );
}

/// The default is what a widget never resized opens at, whatever the floor: the floor holds a
/// size someone chose.
#[test]
fn the_default_size_is_not_held_to_the_floor() {
    assert_eq!(DEFAULT_SIZE, Size::new(340.0, 84.0));
    assert_eq!(MINIMUM_SIZE, Size::new(200.0, 84.0));
    assert_eq!(
        size(&Settings::new(), Size::new(400.0, 100.0)),
        DEFAULT_SIZE
    );
}

#[test]
fn a_save_writes_the_size_held_to_the_floor_and_ends_the_following() {
    assert_eq!(
        save_size(Size::new(10.0, 300.0), Size::new(250.0, 90.0)),
        [
            SettingWrite {
                key: key::WIDTH,
                value: JsonValue::Number(250.0)
            },
            SettingWrite {
                key: key::HEIGHT,
                value: JsonValue::Number(300.0)
            },
            SettingWrite {
                key: key::SIZE_FOLLOWS_SESSIONS,
                value: JsonValue::Bool(false)
            },
        ]
    );
}

// MARK: - Where the hover card opens (`SessionHoverCardTests`)

const CARD_SCREEN: Rect = Rect::new(0.0, 0.0, 1_440.0, 900.0);
const CARD_SIZE: Size = Size::new(340.0, 80.0);

#[test]
fn the_card_sits_just_under_the_row_it_explains() {
    let row = Rect::new(500.0, 500.0, 360.0, 20.0);

    let origin = card_origin(row, CARD_SIZE, Some(CARD_SCREEN));

    assert_eq!(origin.x, 500.0);
    assert_eq!(origin.y, 500.0 - CARD_SIZE.height - CARD_ROW_GAP);
}

#[test]
fn a_card_with_no_room_below_goes_above_the_row() {
    let row = Rect::new(100.0, 20.0, 360.0, 20.0);

    let origin = card_origin(row, CARD_SIZE, Some(CARD_SCREEN));

    assert_eq!(origin.y, row.max_y() + CARD_ROW_GAP);
    assert!(origin.y >= CARD_SCREEN.min_y());
}

#[test]
fn a_card_is_pulled_back_inside_the_right_edge() {
    let row = Rect::new(1_300.0, 500.0, 130.0, 20.0);

    let origin = card_origin(row, CARD_SIZE, Some(CARD_SCREEN));

    assert_eq!(origin.x, CARD_SCREEN.max_x() - CARD_SIZE.width);
    assert!(origin.x + CARD_SIZE.width <= CARD_SCREEN.max_x());
}

#[test]
fn a_card_is_pulled_back_inside_the_left_edge() {
    let row = Rect::new(-60.0, 500.0, 360.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, Some(CARD_SCREEN)).x,
        CARD_SCREEN.min_x()
    );
}

#[test]
fn the_card_stays_inside_the_usable_area_rather_than_the_display() {
    let usable = Rect::new(0.0, 80.0, 1_440.0, 780.0);
    let row = Rect::new(100.0, 120.0, 360.0, 20.0);

    let origin = card_origin(row, CARD_SIZE, Some(usable));

    assert!(origin.y >= usable.min_y());
    assert!(origin.y + CARD_SIZE.height <= usable.max_y());
}

#[test]
fn a_card_larger_than_the_screen_is_still_placed_inside_it() {
    let tiny = Rect::new(0.0, 0.0, 200.0, 60.0);
    let row = Rect::new(10.0, 20.0, 180.0, 20.0);

    let origin = card_origin(row, CARD_SIZE, Some(tiny));

    assert!(origin.x >= tiny.min_x());
    assert!(origin.y >= tiny.min_y());
}

#[test]
fn with_no_known_screen_the_card_keeps_its_intended_place() {
    let row = Rect::new(500.0, 500.0, 360.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, None),
        Point::new(500.0, 500.0 - CARD_SIZE.height - CARD_ROW_GAP)
    );
}

// Only here: the exact places, and the line between below and above.

/// A card that just fits under its row stays there; a point less room sends it above.
#[test]
fn a_card_goes_above_only_when_it_does_not_fit_below() {
    let fits = Rect::new(100.0, 84.0, 360.0, 20.0);
    let does_not = Rect::new(100.0, 83.0, 360.0, 20.0);

    assert_eq!(
        card_origin(fits, CARD_SIZE, Some(CARD_SCREEN)),
        Point::new(100.0, 0.0)
    );
    assert_eq!(
        card_origin(does_not, CARD_SIZE, Some(CARD_SCREEN)),
        Point::new(100.0, 107.0)
    );
}

#[test]
fn a_card_above_its_row_is_placed_exactly_over_it() {
    let usable = Rect::new(0.0, 80.0, 1_440.0, 780.0);
    let row = Rect::new(100.0, 120.0, 360.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, Some(usable)),
        Point::new(100.0, 144.0)
    );
}

/// A row below the usable area — the widget dragged under the Dock — still gets its card inside
/// that area, not over the Dock.
#[test]
fn a_card_for_a_row_below_the_usable_area_is_pulled_up_into_it() {
    let usable = Rect::new(0.0, 80.0, 1_440.0, 780.0);
    let row = Rect::new(100.0, 20.0, 360.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, Some(usable)),
        Point::new(100.0, 80.0)
    );
}

/// A card that fits nowhere is pinned to the lower left of the screen, where its start can be
/// read.
#[test]
fn a_card_larger_than_the_screen_is_pinned_to_its_lower_left() {
    let tiny = Rect::new(0.0, 0.0, 200.0, 60.0);
    let row = Rect::new(10.0, 20.0, 180.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, Some(tiny)),
        Point::new(0.0, 0.0)
    );
}

/// A card above a row near the top of the screen is pulled back under the top edge.
#[test]
fn a_card_above_a_row_near_the_top_stays_under_the_top_edge() {
    let short = Rect::new(0.0, 0.0, 1_440.0, 150.0);
    let row = Rect::new(100.0, 60.0, 360.0, 20.0);

    assert_eq!(
        card_origin(row, CARD_SIZE, Some(short)),
        Point::new(100.0, 70.0)
    );
}

// MARK: - How many rows the scroll hides (`HiddenRowCountTests`)

const VISIBLE: Rect = Rect::new(0.0, 0.0, 300.0, 100.0);
/// Scrolled down by two rows: the first two are past the top edge, and the view reaches further
/// down by the same amount.
const SCROLLED_DOWN: Rect = Rect::new(0.0, 64.0, 300.0, 100.0);

const NONE: HiddenRows = HiddenRows { above: 0, below: 0 };

fn rows(count: u32) -> Vec<Rect> {
    (0..count)
        .map(|index| Rect::new(0.0, f64::from(index) * 32.0, 300.0, 24.0))
        .collect()
}

const fn hidden(above: usize, below: usize) -> HiddenRows {
    HiddenRows { above, below }
}

#[test]
fn nothing_is_hidden_when_every_row_fits() {
    assert_eq!(hidden_rows(&rows(3), VISIBLE), NONE);
}

#[test]
fn rows_below_the_fold_are_counted() {
    assert_eq!(hidden_rows(&rows(6), VISIBLE), hidden(0, 3));
}

/// The reason there are two counts. A list scrolled down has sessions behind it as well as ahead
/// of it, and one number cannot say which.
#[test]
fn rows_past_the_top_edge_are_counted_separately() {
    assert_eq!(hidden_rows(&rows(6), SCROLLED_DOWN), hidden(2, 1));
}

#[test]
fn a_row_mostly_past_the_fold_is_hidden() {
    let straddling = Rect::new(0.0, 90.0, 300.0, 30.0);

    assert_eq!(hidden_rows(&[straddling], VISIBLE), hidden(0, 1));
}

/// The same rule at the other edge: a row mostly past the top is a row there is more of to
/// scroll back to.
#[test]
fn a_row_mostly_past_the_top_edge_is_hidden() {
    let straddling = Rect::new(0.0, 50.0, 300.0, 30.0);

    assert_eq!(hidden_rows(&[straddling], SCROLLED_DOWN), hidden(1, 0));
}

/// A last row clipped by a point or two is the bottom sliver of a line already in front of the
/// reader, not something below.
#[test]
fn a_row_barely_past_the_fold_is_not_hidden() {
    let barely = Rect::new(0.0, 82.0, 300.0, 20.0);

    assert_eq!(
        hidden_rows(&[barely], VISIBLE),
        NONE,
        "2 points of 20 is readable"
    );
}

#[test]
fn a_row_barely_past_the_top_edge_is_not_hidden() {
    let barely = Rect::new(0.0, 62.0, 300.0, 20.0);

    assert_eq!(
        hidden_rows(&[barely], SCROLLED_DOWN),
        NONE,
        "2 points of 20"
    );
}

/// Exactly on the line, both ways round. Heights picked so the arithmetic is exact: 30 % of 20
/// points is 6, so 6 points over is still readable and 6.5 is not.
#[test]
fn the_fraction_of_a_row_that_may_hang_off_is_exact() {
    let on_the_line = Rect::new(0.0, 86.0, 300.0, 20.0);
    let just_past = Rect::new(0.0, 86.5, 300.0, 20.0);

    assert_eq!(
        hidden_rows(&[on_the_line], VISIBLE),
        NONE,
        "6 points of 20 exactly"
    );
    assert_eq!(
        hidden_rows(&[just_past], VISIBLE),
        hidden(0, 1),
        "6.5 points of 20"
    );
}

#[test]
fn the_fraction_of_a_row_that_may_hang_off_the_top_is_exact() {
    let on_the_line = Rect::new(0.0, 58.0, 300.0, 20.0);
    let just_past = Rect::new(0.0, 57.5, 300.0, 20.0);

    assert_eq!(
        hidden_rows(&[on_the_line], SCROLLED_DOWN),
        NONE,
        "6 points of 20 exactly"
    );
    assert_eq!(
        hidden_rows(&[just_past], SCROLLED_DOWN),
        hidden(1, 0),
        "6.5 points of 20"
    );
}

/// A row wider than the clip view is reached by scrolling sideways, not hidden.
#[test]
fn a_row_wider_than_the_view_is_not_hidden() {
    let wide = Rect::new(0.0, 0.0, 900.0, 24.0);

    assert_eq!(hidden_rows(&[wide], VISIBLE), NONE);
}

#[test]
fn a_horizontally_scrolled_view_still_hides_nothing_vertically() {
    let scrolled_right = Rect::new(200.0, 0.0, 300.0, 100.0);

    assert_eq!(hidden_rows(&rows(3), scrolled_right), NONE);
}

/// Row frames land on fractional coordinates, so one ending flush with the fold must not be
/// rounded into the hidden set.
#[test]
fn a_row_ending_exactly_at_the_fold_is_visible() {
    let flush = Rect::new(0.0, 76.0, 300.0, 24.0);

    assert_eq!(hidden_rows(&[flush], VISIBLE), NONE);
}

/// And the mirror of it: a row starting flush with the top edge is in view, not above it.
#[test]
fn a_row_starting_exactly_at_the_top_edge_is_visible() {
    let flush = Rect::new(0.0, 64.0, 300.0, 24.0);

    assert_eq!(hidden_rows(&[flush], SCROLLED_DOWN), NONE);
}

#[test]
fn an_empty_list_hides_nothing() {
    assert_eq!(hidden_rows(&[], VISIBLE), NONE);
}

// Only here.

/// Each edge is judged on its own: a row taller than the view, hanging off both ends, counts at
/// both.
#[test]
fn a_row_past_both_edges_is_counted_at_both() {
    let tall = Rect::new(0.0, -100.0, 300.0, 300.0);

    assert_eq!(hidden_rows(&[tall], VISIBLE), hidden(1, 1));
}
