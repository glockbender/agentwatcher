//! The card under the row the pointer is on: when it shows, and what it says. The countdown is
//! `card`'s.

use std::time::Duration;

use agent_watch_core::Moment;
use agent_watch_core::widget_card::{CardMemory, HoverCardAction, hover_card_text_counting};
use slint::{ComponentHandle, Timer};

use crate::reads::{sample_resources_soon, widget_resources};
use crate::widget_frame::widget_style;
use crate::{APP, App, card, click, now};

/// The row under the pointer changed: its index, or -1 for none.
pub fn hover_changed(index: i32) {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        app.hover = index;
        let action = match hovered_session(app) {
            Some(session_id) => app.card.pointer_entered(&session_id),
            None => app.card.pointer_left_widget(),
        };
        act_on_card(app, action, now());
    });
}

/// The session of the row under the pointer, as the rows stand now.
pub fn hovered_session(app: &App) -> Option<String> {
    app.ids.get(usize::try_from(app.hover).ok()?).cloned()
}

pub fn card_countdown_finished(session_id: &str) {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        let action = app.card.countdown_finished(session_id);
        act_on_card(app, action, now());
    });
}

/// The rows were drawn again. The pointer has not moved, but the row under it may now be another
/// session's, and the card's own session may have left the list.
pub fn sync_card(app: &mut App, now: Moment, shows: bool) {
    // No card opens over the question.
    if !shows || app.question.is_some() {
        let action = app.card.pointer_left_widget();
        act_on_card(app, action, now);
        app.card.hide();
        return;
    }
    if let Some(session_id) = hovered_session(app)
        && app.card.hovered() != Some(session_id.as_str())
    {
        let action = app.card.pointer_entered(&session_id);
        act_on_card(app, action, now);
    }
    let ids = app.ids.clone();
    let action = app.card.sessions_changed(ids.iter().map(String::as_str));
    act_on_card(app, action, now);
}

/// Carries out what the core's `HoverCardState` decided, as Swift's `HUDPanelController` does:
/// a card already open stays while the countdown for another row runs, and a rebuilt list only
/// restates the card that is open.
pub fn act_on_card(app: &mut App, action: HoverCardAction, now: Moment) {
    match action {
        HoverCardAction::None => {}
        HoverCardAction::Arm { session_id } => {
            let delay = app.settings.theme.timing.widget.hover_card_delay;
            app.card
                .arm(Duration::from_secs_f64(delay.max(0.0)), move || {
                    card_countdown_finished(&session_id);
                });
        }
        HoverCardAction::Present { session_id } => {
            present_card(app, &session_id, now);
            // The card's figures should be no older than its opening, as on macOS: a pass now,
            // and its end draws the card again. After this change of the app.
            Timer::single_shot(Duration::ZERO, sample_resources_soon);
        }
        HoverCardAction::Reattach { session_id } => {
            if app.card.shown() == Some(session_id.as_str()) {
                present_card(app, &session_id, now);
            }
        }
        HoverCardAction::Dismiss => app.card.hide(),
    }
}

/// The card for `session_id` under its row, in the widget's colours, with the line about where a
/// click leads and, while watching and the card's switch are on, the session's memory and CPU.
pub fn present_card(app: &mut App, session_id: &str, now: Moment) {
    let Some(index) = app.ids.iter().position(|id| id == session_id) else {
        return;
    };
    let Some(snapshot) = app.engine.snapshot(session_id) else {
        return;
    };
    let hint = click::card_hint(snapshot);
    let resources = widget_resources(app).card(snapshot);
    // Windows counts memory as the private working set, which is memory in RAM itself: the line
    // names it without a figure in RAM beside it (ADR-0054).
    let text = hover_card_text_counting(
        snapshot,
        now,
        &app.settings.layout,
        hint.as_deref(),
        resources.as_ref(),
        CardMemory::PrivateWorkingSet,
    );
    let window = app.widget.window();
    let scale = f64::from(window.scale_factor());
    let style = widget_style(&app.widget);
    let (padding, step, inset) = (style.list_padding(), style.row(), style.row_inset());
    let at = window.position();
    // The row where the scroll has put it, cut to the part of the list in sight: a row scrolled
    // half away has its card against the half that shows.
    let list_bottom = f64::from(window.size().height) / scale
        - padding
        - f64::from(app.widget.get_usage_height())
        - style.navigation_height();
    let row_top = padding + step * f64::from(u32::try_from(index).unwrap_or(0))
        - f64::from(app.widget.get_offset());
    let top = row_top.max(padding);
    let bottom = (row_top + step).min(list_bottom).max(top);
    let row = card::ScreenRect {
        left: f64::from(at.x) + inset * scale,
        top: f64::from(at.y) + top * scale,
        width: (f64::from(window.size().width) - 2.0 * inset * scale).max(0.0),
        height: (bottom - top) * scale,
    };
    let card = app.card.window();
    card.set_surface(app.widget.get_surface());
    card.set_ink(app.widget.get_text());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a size on offer, between a half and two"
    )]
    card.set_scale(style.scale() as f32);
    app.card.show(session_id, &text, row, scale);
}
