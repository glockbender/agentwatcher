//! The widget at the size a person chose (`scale`), as Swift's `WidgetStyle`: every length it is
//! laid out with is a number tuned at 100% times the scale, rounded to a whole pixel by the
//! core's `points`. The lengths the Rust side measures with as well — a row, the list's padding,
//! the row's inset, the `×` column, the floor — are worked out here and handed to
//! `ui/widget.slint`, so the two cannot drift apart; the window works out the rest, its type and
//! inner gaps, by the same rule. Corners, hairlines, the lit edge and its strips stay as they are
//! at every size, as in Swift: they are the window's shape rather than something read.
//!
//! The settings window and its samples are drawn at the standard size, as Swift's are: a person
//! who enlarges the widget is not asking for larger controls in the window they did it from.

use agent_watch_core::geometry::Size;
use agent_watch_core::widget_frame::MINIMUM_SIZE;
use agent_watch_core::widget_settings::{DEFAULT_SCALE, normalized_scale, points};

/// The widget's width while no size was chosen by hand, in logical pixels at every size: Swift's
/// `Reset Size` writes the size a fresh install has whatever the scale, and the floor below then
/// widens it where the size needs more.
pub const STANDARD_WIDTH: f64 = 380.0;
/// The most rows the height follows, as Swift's `maximumAutoSizedRowCount`: past them the list
/// scrolls.
pub const MOST_ROWS_FOLLOWED: usize = 8;

/// The widget's measures at one size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetStyle {
    scale: f64,
}

impl WidgetStyle {
    pub const STANDARD: Self = Self {
        scale: DEFAULT_SCALE,
    };

    pub const fn new(scale: f64) -> Self {
        Self { scale }
    }

    /// The size a window holds, which Slint keeps as `f32`: moved back to the size on offer it
    /// stands for, as the core's `normalized_scale` does. Most sizes on offer are not exact in
    /// `f32`, and 0.65 read back as such gave a padding a pixel off the one the window was laid out with.
    pub fn from_window(scale: f32) -> Self {
        Self::new(normalized_scale(f64::from(scale)))
    }

    pub const fn scale(self) -> f64 {
        self.scale
    }

    /// A tuned length at this size.
    pub fn points(self, base: f64) -> f64 {
        points(base, self.scale)
    }

    /// The height of one row, which every row is held to and the list steps by.
    pub fn row(self) -> f64 {
        self.points(26.0)
    }

    /// The gap above the first row and below the last.
    pub fn list_padding(self) -> f64 {
        self.points(6.0)
    }

    /// How far a row's hover wash stands in from the window's sides.
    pub fn row_inset(self) -> f64 {
        self.points(4.0)
    }

    /// The `×` column at a row's end, where neither a click on the row nor a card starts: the
    /// column of 18, the row's padding of 4 past it and 4 before it.
    pub fn dismiss_width(self) -> f64 {
        self.points(26.0)
    }

    /// The `×` itself, at the end of a row that has one.
    pub fn dismiss_column(self) -> f64 {
        self.points(18.0)
    }

    /// Before a row's first part and after its last.
    pub fn row_padding(self) -> f64 {
        self.points(4.0)
    }

    /// Between two parts of a row.
    pub fn row_spacing(self) -> f64 {
        self.points(6.0)
    }

    /// The timer: three characters, so the columns line up down the list.
    pub fn timer(self) -> f64 {
        self.points(24.0)
    }

    pub fn lamp(self) -> f64 {
        self.points(12.0)
    }

    pub fn logo(self) -> f64 {
        self.points(15.0)
    }

    /// Between a symbol and its number.
    pub fn symbol_gap(self) -> f64 {
        self.points(3.0)
    }

    /// The name is left this much before other words stay beside it: some twelve letters.
    pub fn comfortable_words(self) -> f64 {
        2.0 * self.least_words()
    }

    /// And at least this much beside the symbols, as Swift's `minimumTitleWidth`.
    pub fn least_words(self) -> f64 {
        self.points(52.0)
    }

    /// The band under the rows for `lines` lines of account limits: the hairline that divides it
    /// from the list with 4 above and below, and the lines, 2 apart; nothing for no line. A line
    /// is 15 high, which holds its 11-point type.
    #[expect(clippy::cast_precision_loss, reason = "a count of lines, at most two")]
    pub fn usage_height(self, lines: usize) -> f64 {
        if lines == 0 {
            return 0.0;
        }
        let count = lines as f64;
        2.0 * self.points(4.0) + 1.0 + count * self.points(15.0) + (count - 1.0) * self.points(2.0)
    }

    /// The strip under the list with `Projects` and `Settings`, as Swift's `navigationHeight`: the
    /// buttons, never lower than 21, and 7 under them, out of the reach of the edge's strip.
    pub fn navigation_height(self) -> f64 {
        self.points(20.0).max(21.0) + 7.0
    }

    /// How tall the widget is while its height follows `rows` rows: one row's room and a little
    /// more when there are none, for the two lines that say so, and at most `MOST_ROWS_FOLLOWED`;
    /// and the strip under them, which is there without a row too.
    #[expect(clippy::cast_precision_loss, reason = "a count of rows, at most eight")]
    pub fn followed_height(self, rows: usize) -> f64 {
        let shown = rows.clamp(1, MOST_ROWS_FOLLOWED) as f64;
        let words = if rows == 0 { self.points(6.0) } else { 0.0 };
        2.0 * self.list_padding() + self.row() * shown + words + self.navigation_height()
    }

    /// The smallest a hand may make the widget: the core's width at this size, and the widget
    /// with one row, which is what the core's floor stands for. A function of the size, as
    /// Swift's `minimumWindowSize` is: a floor that stayed put would clip the rows of a larger
    /// widget.
    pub fn minimum(self) -> Size {
        Size::new(self.points(MINIMUM_SIZE.width), self.followed_height(1))
    }

    /// The width while no size was chosen by hand, widened to the floor.
    pub fn standard_width(self) -> f64 {
        STANDARD_WIDTH.max(self.minimum().width)
    }
}

#[cfg(test)]
#[expect(
    clippy::float_cmp,
    reason = "whole pixels, exact by construction: the rounding is what is checked"
)]
mod tests {
    use agent_watch_core::widget_settings::offered_scales;

    use super::*;

    /// At the standard size the widget is the one tuned by hand: rows of 26, a padding of 6, a
    /// floor of 200 by 66 and the width of 380.
    #[test]
    fn the_standard_size_is_the_tuned_widget() {
        let style = WidgetStyle::STANDARD;
        assert_eq!(
            (
                style.row(),
                style.list_padding(),
                style.row_inset(),
                style.dismiss_width()
            ),
            (26.0, 6.0, 4.0, 26.0)
        );
        assert_eq!(style.navigation_height(), 28.0);
        assert_eq!(style.minimum(), Size::new(200.0, 66.0));
        assert_eq!(style.standard_width(), STANDARD_WIDTH);
        assert_eq!(style.followed_height(0), 72.0);
        assert_eq!(style.followed_height(3), 118.0);
        assert_eq!(style.followed_height(20), 248.0);
        assert_eq!(
            [0, 1, 2].map(|lines| style.usage_height(lines)),
            [0.0, 24.0, 41.0]
        );
    }

    /// At every size on offer the lengths are whole pixels, the floor is the widget with one row,
    /// the followed height steps by exactly one row up to eight, and the width without a hand's
    /// choice is never under the floor.
    #[test]
    fn every_size_on_offer_is_whole_and_holds_its_rows() {
        for scale in offered_scales() {
            let style = WidgetStyle::new(scale);
            for length in [style.row(), style.list_padding(), style.row_inset()] {
                assert_eq!(length.fract(), 0.0, "{scale}");
            }
            assert_eq!(style.minimum().height, style.followed_height(1), "{scale}");
            for rows in 1..MOST_ROWS_FOLLOWED {
                assert_eq!(
                    style.followed_height(rows + 1) - style.followed_height(rows),
                    style.row(),
                    "{scale}"
                );
            }
            assert!(style.standard_width() >= style.minimum().width, "{scale}");
        }
        assert_eq!(WidgetStyle::new(2.0).minimum(), Size::new(400.0, 123.0));
        assert_eq!(WidgetStyle::new(0.65).list_padding(), 4.0);
        assert_eq!(WidgetStyle::new(2.0).standard_width(), 400.0);
        assert_eq!(WidgetStyle::new(0.5).minimum(), Size::new(100.0, 47.0));
    }

    /// Every size on offer handed to the window as `f32` and read back measures as the one the
    /// window was laid out with.
    #[test]
    fn a_size_read_back_from_the_window_is_the_one_handed_to_it() {
        for scale in offered_scales() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "what the window holds, as `fit_size` hands it"
            )]
            let held = scale as f32;
            assert_eq!(
                WidgetStyle::from_window(held),
                WidgetStyle::new(scale),
                "{scale}"
            );
        }
    }
}
