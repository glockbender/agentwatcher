//! The counters of rows scrolled out of sight, Swift's `HUDOverflowBadge`: how many rows lie past
//! each end of the list and how many of those wait for a person, by the core's rule
//! (`hidden_rows`) and in its words (`overflow_badge`). The window lays its rows out at a fixed
//! pitch, so their frames are worked out here rather than read back from it.

use agent_watch_core::geometry::Rect;
use agent_watch_core::widget_card::{OverflowBadge, overflow_badge};
use agent_watch_core::widget_frame::hidden_rows;

/// The height of one row in the widget, in logical pixels: `ui/widget.slint` lays rows out at it.
pub const ROW: f64 = 26.0;

/// The counter above the list and the one below it, for rows of which `urgent` says which wait
/// for a person, the list scrolled down by `offset` and `view` high. Downward `y`, as the core
/// counts.
pub fn badges(urgent: &[bool], offset: f64, view: f64) -> [Option<OverflowBadge>; 2] {
    let frames: Vec<Rect> = (0..urgent.len())
        .map(|index| Rect::new(0.0, ROW * pitch(index), 1.0, ROW))
        .collect();
    let needing: Vec<Rect> = frames
        .iter()
        .zip(urgent)
        .filter(|(_, urgent)| **urgent)
        .map(|(frame, _)| *frame)
        .collect();
    let visible = Rect::new(0.0, offset, 1.0, view.max(0.0));
    let all = hidden_rows(&frames, visible);
    let needing = hidden_rows(&needing, visible);
    [
        overflow_badge(all.above, needing.above),
        overflow_badge(all.below, needing.below),
    ]
}

#[expect(clippy::cast_precision_loss, reason = "a row's index, far below 2^52")]
fn pitch(index: usize) -> f64 {
    index as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(badge: Option<&OverflowBadge>) -> Option<String> {
        badge.map(|badge| {
            format!(
                "{}{}",
                badge.count,
                badge.needing_you.as_deref().unwrap_or("")
            )
        })
    }

    #[test]
    fn every_row_in_view_shows_no_counter() {
        let [above, below] = badges(&[false; 8], 0.0, 8.0 * ROW);
        assert_eq!((said(above.as_ref()), said(below.as_ref())), (None, None));
    }

    #[test]
    fn rows_past_the_bottom_are_counted_below_with_those_needing_you() {
        let urgent = [
            false, false, false, false, false, false, false, false, true, false,
        ];
        let [above, below] = badges(&urgent, 0.0, 8.0 * ROW);
        assert_eq!(said(above.as_ref()), None);
        assert_eq!(said(below.as_ref()).as_deref(), Some("+2 · 1 needs you"));
    }

    #[test]
    fn scrolled_to_the_end_the_counter_moves_above() {
        let [above, below] = badges(&[false; 10], 2.0 * ROW, 8.0 * ROW);
        assert_eq!(said(above.as_ref()).as_deref(), Some("+2"));
        assert_eq!(said(below.as_ref()), None);
    }

    #[test]
    fn a_row_only_a_little_cut_is_not_hidden() {
        // Seven pixels of a twenty-six pixel row past the top: under the core's third.
        let [above, below] = badges(&[false; 10], 7.0, 8.0 * ROW);
        assert_eq!(said(above.as_ref()), None);
        assert_eq!(said(below.as_ref()).as_deref(), Some("+2"));
    }
}
