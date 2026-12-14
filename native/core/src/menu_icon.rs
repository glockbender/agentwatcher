//! What the status item's icon decides before it draws: where each state's cell goes in the
//! grid, how much of the sphere each state holds and where, and how far a mark has faded at a
//! point of its breath.
//!
//! Which states are shown and how each moves are the settings' and the theme's; the symbols,
//! the sizes in points and the drawing are the shell's. Every rule here is the Swift app's
//! `MenuBarIcon.swift` and `MenuBarSphere.swift`.

/// Where each cell of the grid goes, as columns of indices into the cells, left to right and
/// each top first. The cells come in the order of importance, needs you first.
///
/// Four keep the grid as it shipped. Fewer are stacked two to a column, so two stand one above
/// the other and one sits alone on the bar's middle. Three put the most important alone on the
/// right and stack the other two beside it: three in the four-cell grid leave a hole that reads
/// as a cell gone missing. More than four, or none, is no grid.
pub fn grid_columns(count: usize) -> Vec<Vec<usize>> {
    match count {
        1 => vec![vec![0]],
        2 => vec![vec![0, 1]],
        3 => vec![vec![1, 2], vec![0]],
        4 => vec![vec![0, 2], vec![1, 3]],
        _ => Vec::new(),
    }
}

/// How opaque a mark that breathes `depth` deep is at `phase` of one breath, `0` and `1` being
/// its start and end: a raised cosine, still at both ends and quickest in the middle. A mark of
/// no depth does not breathe and stays whole.
pub fn breath_fraction(depth: f64, phase: f64) -> f64 {
    if depth > 0.0 {
        1.0 - depth * ((1.0 - (phase * 2.0 * std::f64::consts::PI).cos()) / 2.0)
    } else {
        1.0
    }
}

/// The least of the sphere needs you holds, whatever else is on it.
///
/// Half, because a share true to the numbers is the wrong answer to the one question the icon
/// is for: one session waiting among eleven idle is a twelfth of the sphere, and next to them it
/// looked like nothing. The owner asked for no less than half.
pub const NEEDS_PERSON_FLOOR: f64 = 0.5;

/// The least of the sphere any other state holding anything holds.
pub const OTHER_FLOOR: f64 = 1.0 / 12.0;

/// One state's part of the sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SphereShare {
    /// The fraction of the sphere, all of them together making one.
    pub share: f64,
    /// Where the part is centred, in degrees clockwise from twelve o'clock.
    pub angle: f64,
}

/// Each count's share of the sphere, in the order given — the order of importance, needs you
/// first when it is there. Every count is one that holds something.
///
/// Needs you never holds less than half; any other state holds at least a twelfth. The floors
/// are given first and the rest is shared by count, so a larger count is always a larger share.
/// The floors come to three quarters at most — needs you and the three others — so something is
/// always left to share. Needs you is centred on twelve o'clock and the rest follow it
/// clockwise. The arithmetic goes in Swift's order, so both draw the same edges.
pub fn sphere_layout(counts: &[usize], needs_person_first: bool) -> Vec<SphereShare> {
    let floors: Vec<f64> = (0..counts.len())
        .map(|index| {
            if needs_person_first && index == 0 {
                NEEDS_PERSON_FLOOR
            } else {
                OTHER_FLOOR
            }
        })
        .collect();
    let left = 1.0 - floors.iter().fold(0.0, |sum, floor| sum + floor);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a count of sessions is far below the 2^53 a double holds exactly"
    )]
    let as_double = |count: usize| count as f64;
    let total = as_double(counts.iter().sum());
    let shares: Vec<f64> = counts
        .iter()
        .zip(&floors)
        .map(|(count, floor)| floor + left * as_double(*count) / total)
        .collect();
    let Some(first) = shares.first() else {
        return Vec::new();
    };
    let mut start = -first * 180.0;
    shares
        .into_iter()
        .map(|share| {
            let part = SphereShare {
                share,
                angle: start + share * 180.0,
            };
            start += share * 360.0;
            part
        })
        .collect()
}
