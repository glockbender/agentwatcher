//! The hover card: when it opens and closes is the core's (`HoverCardState`), what it says is the
//! core's (`hover_card_text`), and where it stands is the core's (`card_origin`). This holds the
//! window, the countdown and the conversion of the core's upward `y` to the screen's downward one.

use std::time::Duration;

use agent_watch_core::geometry::{Rect, Size};
use agent_watch_core::widget_card::{HoverCardAction, HoverCardState};
use agent_watch_core::widget_frame::card_origin;
use slint::{ComponentHandle, Timer};

use crate::system;
use crate::ui::Card;

/// A rectangle on screen in physical pixels, `y` growing downward, as Windows counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl ScreenRect {
    /// The same rectangle in the core's terms, `y` growing upward: the screen's `y` negated, so
    /// the rectangle's lower edge on screen is its lowest `y`.
    pub fn upward(self) -> Rect {
        Rect::new(
            self.left,
            -(self.top + self.height),
            self.width,
            self.height,
        )
    }
}

/// Where the card of `size` goes for `row`, as its top-left corner on screen: under the row, above
/// it when the screen has no room below, inside `work_area` when it is known. All in logical
/// pixels, so the core's gap of 4 is Swift's 4 points.
pub fn card_top_left(
    row: ScreenRect,
    size: (f64, f64),
    work_area: Option<ScreenRect>,
) -> (f64, f64) {
    let (width, height) = size;
    let origin = card_origin(
        row.upward(),
        Size::new(width, height),
        work_area.map(ScreenRect::upward),
    );
    (origin.x, -(origin.y + height))
}

pub struct HoverCard {
    state: HoverCardState,
    window: Card,
    countdown: Timer,
    /// The session whose card is on screen.
    shown: Option<String>,
    /// The size the card was last placed at, so a text that keeps its size is not placed again.
    placed: Option<(f64, f64, usize)>,
    styled: bool,
}

impl HoverCard {
    pub fn new(window: Card) -> Self {
        Self {
            state: HoverCardState::new(),
            window,
            countdown: Timer::default(),
            shown: None,
            placed: None,
            styled: false,
        }
    }

    pub fn window(&self) -> &Card {
        &self.window
    }

    pub fn hovered(&self) -> Option<&str> {
        self.state.hovered_session_id()
    }

    pub fn shown(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    pub fn pointer_entered(&mut self, session_id: &str) -> HoverCardAction {
        self.state.pointer_entered(session_id)
    }

    pub fn pointer_left_widget(&mut self) -> HoverCardAction {
        self.state.pointer_left_widget()
    }

    pub fn countdown_finished(&self, session_id: &str) -> HoverCardAction {
        self.state.countdown_finished(session_id)
    }

    pub fn sessions_changed<'a>(
        &mut self,
        live: impl IntoIterator<Item = &'a str>,
    ) -> HoverCardAction {
        self.state.sessions_changed(live)
    }

    /// Starts the countdown; `finished` runs when it ends, unless it is started again or stopped.
    pub fn arm(&self, delay: Duration, finished: impl FnMut() + 'static) {
        self.countdown
            .start(slint::TimerMode::SingleShot, delay, finished);
    }

    /// Puts `text` under the row at `row`, in physical pixels, and shows the card for
    /// `session_id`. `index` is the row's place in the list, so a card whose row moved is placed
    /// again; a text that keeps the card's size and place is not.
    pub fn show(
        &mut self,
        session_id: &str,
        text: &str,
        index: usize,
        row: ScreenRect,
        scale: f64,
    ) {
        self.window.set_text(text.into());
        let size = (
            f64::from(self.window.get_want_width()).ceil(),
            f64::from(self.window.get_want_height()).ceil(),
        );
        if self.shown.as_deref() != Some(session_id) || self.placed != Some((size.0, size.1, index))
        {
            let logical = |left: f64, top: f64, width: f64, height: f64| ScreenRect {
                left: left / scale,
                top: top / scale,
                width: width / scale,
                height: height / scale,
            };
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a position on screen in whole pixels"
            )]
            let work = system::work_area_at(row.left as i32, row.top as i32).map(
                |(left, top, right, bottom)| {
                    logical(
                        f64::from(left),
                        f64::from(top),
                        f64::from(right - left),
                        f64::from(bottom - top),
                    )
                },
            );
            let row = logical(row.left, row.top, row.width, row.height);
            let (left, top) = card_top_left(row, size, work);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a position on screen in whole pixels"
            )]
            self.window
                .window()
                .set_position(slint::PhysicalPosition::new(
                    (left * scale).round() as i32,
                    (top * scale).round() as i32,
                ));
            self.placed = Some((size.0, size.1, index));
        }
        if self.shown.is_none() {
            let _ = self.window.show();
            if !self.styled {
                self.styled = system::never_activate(self.window.window())
                    && system::ignore_pointer(self.window.window());
            }
        }
        self.shown = Some(session_id.to_owned());
    }

    pub fn hide(&mut self) {
        self.countdown.stop();
        if self.shown.take().is_some() {
            let _ = self.window.hide();
        }
        self.placed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: f64, top: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn the_card_hangs_under_its_row_inside_the_screen() {
        let screen = rect(0.0, 0.0, 1920.0, 1040.0);
        // The widget's default place, the top right corner: the card would run off the right
        // edge, and is pulled back inside.
        let row = rect(1540.0, 30.0, 372.0, 26.0);
        assert_eq!(
            card_top_left(row, (340.0, 120.0), Some(screen)),
            (1540.0, 60.0)
        );
        let narrow = rect(1700.0, 30.0, 372.0, 26.0);
        assert_eq!(
            card_top_left(narrow, (340.0, 120.0), Some(screen)),
            (1580.0, 60.0)
        );
    }

    #[test]
    fn a_card_with_no_room_below_sits_above_its_row() {
        let screen = rect(0.0, 0.0, 1920.0, 1040.0);
        let row = rect(100.0, 990.0, 372.0, 26.0);
        assert_eq!(
            card_top_left(row, (300.0, 120.0), Some(screen)),
            (100.0, 866.0)
        );
    }

    #[test]
    fn without_a_known_screen_the_card_is_just_under_its_row() {
        let row = rect(-50.0, 2000.0, 372.0, 26.0);
        assert_eq!(card_top_left(row, (300.0, 120.0), None), (-50.0, 2030.0));
    }
}
