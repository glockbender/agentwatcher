//! What the status item's icon decides before it draws, asked as answers rather than of a
//! drawing.
//!
//! The cases named as in Swift are the grid and sphere cases of `MenuBarIconStylesTests`. Swift
//! asks where the drawn cells landed, and the case here asks for the columns they were placed
//! by; the width of the grid and everything about colour and light are the shell's. The cases
//! after them exist only here: Swift has none for the breath's curve or for exact shares.

use agent_watch_core::SessionAttention::{self, Done, NeedsPerson, Quiet, Working};
use agent_watch_core::menu_icon::{
    NEEDS_PERSON_FLOOR, OTHER_FLOOR, SphereShare, breath_fraction, grid_columns, sphere_layout,
};

/// The grid as the states it holds, column by column, each top first.
fn grid(shown: &[SessionAttention]) -> Vec<Vec<SessionAttention>> {
    grid_columns(shown.len())
        .into_iter()
        .map(|column| {
            column
                .into_iter()
                .filter_map(|index| shown.get(index).copied())
                .collect()
        })
        .collect()
}

fn shares(counts: &[usize], needs_person_first: bool) -> Vec<f64> {
    sphere_layout(counts, needs_person_first)
        .into_iter()
        .map(|part| part.share)
        .collect()
}

#[track_caller]
fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

// MARK: - The grid with fewer states

/// Four keep the grid as it shipped: needs you and working on top, done and idle below.
#[test]
fn four_states_keep_the_grid_as_it_shipped() {
    assert_eq!(
        grid(&SessionAttention::COUNTED),
        [vec![NeedsPerson, Done], vec![Working, Quiet]]
    );
}

/// Two stand one above the other, the more important on top, in one column.
#[test]
fn two_states_stand_one_above_the_other() {
    assert_eq!(grid(&[NeedsPerson, Working]), [vec![NeedsPerson, Working]]);
}

/// Three put the most important alone on the right, on the bar's middle, and stack the other
/// two beside it.
#[test]
fn three_states_put_the_most_important_alone_on_the_right() {
    assert_eq!(
        grid(&[NeedsPerson, Working, Done]),
        [vec![Working, Done], vec![NeedsPerson]]
    );
}

/// The mirrored case: without needs you, the most important left is working, and it is working
/// that stands alone — the rule is the order, not the state.
#[test]
fn without_needs_you_the_next_most_important_stands_alone() {
    assert_eq!(
        grid(&[Working, Done, Quiet]),
        [vec![Done, Quiet], vec![Working]]
    );
}

/// One cell sits on the bar's middle, not in the top half with nothing below it: a column of
/// one.
#[test]
fn one_state_sits_on_the_bars_middle() {
    assert_eq!(grid(&[Done]), [vec![Done]]);
}

// MARK: - The sphere

/// Needs you holds at least half the sphere, however many others there are; the rest get a
/// floor of their own and share what is left by count.
#[test]
fn needs_you_holds_at_least_half() {
    let lonely = shares(&[1, 11], true);
    assert!(
        lonely[0] >= 0.5,
        "one waiting among eleven idle is lost again"
    );
    assert_close(lonely.iter().sum(), 1.0);

    // The other half: past the floor it still follows the numbers.
    let crowded = shares(&[10, 1], true);
    assert!(crowded[0] > 0.8, "the floor swallowed the proportion");

    let mixed = shares(&[1, 3, 1, 6], true);
    assert!(mixed[0] >= 0.5);
    assert!(mixed[3] > mixed[1], "a larger count is not a larger share");
    assert!(mixed[1] > mixed[2]);
    assert!(mixed[2] >= OTHER_FLOOR);
}

/// Without needs you nobody is given half: the floor is only for the state that wants a
/// person.
#[test]
fn without_needs_you_the_shares_follow_the_counts() {
    let shares = shares(&[1, 15], false);

    assert!(shares[0] >= OTHER_FLOOR);
    assert!(shares[0] < 0.25);
    assert_close(shares.iter().sum(), 1.0);
}

/// Needs you is centred on twelve o'clock and the rest follow it clockwise.
#[test]
fn needs_you_sits_on_top_and_the_rest_follow_clockwise() {
    let angles: Vec<f64> = sphere_layout(&[1, 3, 1, 6], true)
        .into_iter()
        .map(|part| part.angle)
        .collect();

    assert_close(angles[0], 0.0);
    assert!(angles.is_sorted(), "not clockwise: {angles:?}");
    assert!(angles[3] < 360.0);
}

/// The floors first, then what is left by count; each part centred where the one before it
/// ends. One waiting and three working: needs you takes its half and a quarter of the five
/// twelfths left, working its twelfth and three quarters of them, and the two meet at three and
/// nine o'clock.
#[test]
fn the_shares_are_the_floors_and_the_rest_by_count_and_each_follows_the_last() {
    let layout = sphere_layout(&[1, 3], true);

    assert_eq!(layout.len(), 2);
    assert_close(NEEDS_PERSON_FLOOR, 0.5);
    assert_close(OTHER_FLOOR, 1.0 / 12.0);
    assert_close(layout[0].share, 0.5 + 5.0 / 12.0 / 4.0);
    assert_close(layout[1].share, 1.0 / 12.0 + 5.0 / 12.0 * 3.0 / 4.0);
    assert_close(layout[0].angle, 0.0);
    assert_close(layout[1].angle, 180.0);

    let without = sphere_layout(&[1, 3], false);
    assert_close(without[0].share, 1.0 / 12.0 + 10.0 / 12.0 / 4.0);
    assert_close(without[0].angle, 0.0);
}

/// A lone state is the whole sphere, centred on twelve o'clock; no states, no shares — the
/// drawing then is the empty ring, which is the shell's.
#[test]
fn a_lone_state_is_the_whole_sphere_and_none_is_no_share() {
    let lone: Vec<SphereShare> = sphere_layout(&[4], false);
    assert_eq!(lone.len(), 1);
    assert_close(lone[0].share, 1.0);
    assert_close(lone[0].angle, 0.0);
    assert_eq!(sphere_layout(&[], true), []);
}

/// No states, or more than the four there are, is no grid at all.
#[test]
fn no_states_or_more_than_four_is_no_grid() {
    assert!(grid_columns(0).is_empty());
    assert!(grid_columns(5).is_empty());
}

// MARK: - The breath

/// A raised cosine: whole at both ends of a breath, faded by its full depth halfway, and half
/// as far a quarter of the way in.
#[test]
fn a_breath_fades_by_its_depth_halfway_and_comes_back() {
    assert_close(breath_fraction(0.65, 0.0), 1.0);
    assert_close(breath_fraction(0.65, 0.25), 1.0 - 0.65 / 2.0);
    assert_close(breath_fraction(0.65, 0.5), 0.35);
    assert_close(breath_fraction(0.65, 0.75), 1.0 - 0.65 / 2.0);
    assert_close(breath_fraction(0.65, 1.0), 1.0);
}

/// A mark of no depth does not breathe: it stays whole at every point of the breath.
#[test]
fn a_mark_without_depth_stays_whole() {
    for phase in [0.0, 0.25, 0.5, 0.9] {
        assert_close(breath_fraction(0.0, phase), 1.0);
        assert_close(breath_fraction(-0.3, phase), 1.0);
    }
}
