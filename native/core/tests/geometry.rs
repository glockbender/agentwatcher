//! Rectangles read the way `NSRect` reads them: standardized, holding a point on the minimum
//! edges and not on the maximum ones. Swift has no test of its own for this — the rules are the
//! system's — so every case here exists only here; the queue for the Mac in
//! `docs/rust-core-windows.md` asks the system the same questions.

#![expect(
    clippy::float_cmp,
    reason = "every value here is a small whole number or a half, exact in binary"
)]

use agent_watch_core::geometry::{Point, Rect};

#[test]
fn a_rectangle_with_a_negative_size_is_read_from_its_smaller_end() {
    let rect = Rect::new(10.0, 20.0, -4.0, -6.0);

    assert_eq!(rect.min_x(), 6.0);
    assert_eq!(rect.max_x(), 10.0);
    assert_eq!(rect.min_y(), 14.0);
    assert_eq!(rect.max_y(), 20.0);
    assert_eq!(rect.width(), 4.0);
    assert_eq!(rect.height(), 6.0);
    assert_eq!(rect.mid_x(), 8.0);
    assert_eq!(rect.mid_y(), 17.0);
}

#[test]
fn the_middle_is_halfway_between_the_edges() {
    let rect = Rect::new(-10.0, 4.0, 30.0, 8.0);

    assert_eq!(rect.mid_x(), 5.0);
    assert_eq!(rect.mid_y(), 8.0);
}

/// Two screens side by side share an edge, and a point on it belongs to one of them only: the
/// one it starts.
#[test]
fn a_point_on_a_minimum_edge_is_inside_and_on_a_maximum_edge_is_not() {
    let rect = Rect::new(0.0, 0.0, 100.0, 50.0);

    assert!(rect.contains(Point::new(0.0, 0.0)));
    assert!(rect.contains(Point::new(99.5, 49.5)));
    assert!(!rect.contains(Point::new(100.0, 10.0)));
    assert!(!rect.contains(Point::new(10.0, 50.0)));
    assert!(!rect.contains(Point::new(-0.5, 10.0)));
    assert!(!rect.contains(Point::new(10.0, -0.5)));
}

#[test]
fn a_rectangle_with_a_negative_size_holds_the_points_between_its_ends() {
    let rect = Rect::new(10.0, 10.0, -10.0, -10.0);

    assert!(rect.contains(Point::new(0.0, 0.0)));
    assert!(!rect.contains(Point::new(10.0, 5.0)));
}

#[test]
fn a_rectangle_holds_another_up_to_and_including_its_edges() {
    let outer = Rect::new(0.0, 0.0, 100.0, 50.0);

    assert!(outer.contains_rect(&outer));
    assert!(outer.contains_rect(&Rect::new(10.0, 10.0, 90.0, 40.0)));
    assert!(!outer.contains_rect(&Rect::new(10.0, 10.0, 90.5, 40.0)));
    assert!(!outer.contains_rect(&Rect::new(10.0, 10.0, 90.0, 40.5)));
    assert!(!outer.contains_rect(&Rect::new(-0.5, 10.0, 10.0, 10.0)));
    assert!(!outer.contains_rect(&Rect::new(10.0, -0.5, 10.0, 10.0)));
}

#[test]
fn an_inset_takes_the_same_amount_off_both_ends_of_each_side() {
    let rect = Rect::new(10.0, 20.0, 100.0, 50.0).inset_by(6.0, 4.0);

    assert_eq!(rect, Rect::new(16.0, 24.0, 88.0, 42.0));
}

#[test]
fn an_inset_of_a_rectangle_with_a_negative_size_starts_from_its_smaller_end() {
    let rect = Rect::new(110.0, 70.0, -100.0, -50.0).inset_by(6.0, 4.0);

    assert_eq!(rect, Rect::new(16.0, 24.0, 88.0, 42.0));
}
