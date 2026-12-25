//! The widget's size and place on the screen: the drag, the resize from its edges, the place it
//! opens at and the middle of the screen, where Reset Position puts it. The sums are `place`'s,
//! `edges`' and the core's.

use std::cell::Cell;

use agent_watch_core::geometry::{Rect, Size};
use agent_watch_core::widget_frame::{Edge, SCREEN_MARGIN, centered_origin, save_size};
use slint::ComponentHandle;

use crate::settings::Settings;
use crate::ui::Widget;
use crate::{
    APP, App, card, edges, place, reveal_if_off, save_settings, style, system, write_settings,
};

/// `Reset Position`: the widget to the middle of the main screen's work area, where a lost
/// widget is easiest to find, as on macOS, and the place written down. One switched off is shown.
pub fn reset_position() {
    let at = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let window = app.widget.window();
        let size = if window.is_visible() {
            let size = window.size();
            Size::new(f64::from(size.width), f64::from(size.height))
        } else {
            size_to_open(app)
        };
        let area = primary_area();
        let origin = centered_origin(
            size,
            Rect::new(area.left, area.top, area.width, area.height),
        );
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a place on screen in whole pixels"
        )]
        let at = (origin.x.round() as i32, origin.y.round() as i32);
        window.set_position(slint::PhysicalPosition::new(at.0, at.1));
        Some(at)
    });
    if let Some(at) = at {
        write_settings(&place::moved_to(at));
    }
    reveal_if_off();
}

/// How big a widget off the screen will open, in physical pixels. Its window does not tell:
/// before its first show it has no size.
fn size_to_open(app: &App) -> Size {
    let style = widget_style(&app.widget);
    let (size, follows) = app.settings.widget_size(app.settings.style());
    let height = if follows {
        style.followed_height(app.ids.len()) + f64::from(app.widget.get_usage_height())
    } else {
        size.height
    };
    let scale = f64::from(system::system_scale().max(1.0));
    Size::new(size.width * scale, height * scale)
}

/// Wires the drag's start and its steps; `keep_dragged_place` wires its end.
pub fn wire_drag(widget: &Widget) {
    let moved = widget.as_weak();
    widget.on_drag_started(move |x, y| {
        let Some(widget) = moved.upgrade() else {
            return;
        };
        let window = widget.window();
        let scale = window.scale_factor();
        let at = window.position();
        // The press in screen terms from the window itself, which has not moved yet. Taken from
        // where the pointer was when the drag began, less how far the event said it had gone, a
        // full check still lost a step once in a run where six short drags lost none.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a point of the window, rounded to whole pixels"
        )]
        let pressed = (
            at.x + (x * scale).round() as i32,
            at.y + (y * scale).round() as i32,
        );
        DRAG.with(|drag| drag.set(Some(((at.x, at.y), pressed))));
        follow_pointer(window);
    });
    let dragged = widget.as_weak();
    widget.on_dragged(move || {
        if let Some(widget) = dragged.upgrade() {
            follow_pointer(widget.window());
        }
    });
}

/// Writes where a drag left the widget into the settings file.
pub fn keep_dragged_place(widget: &Widget) {
    let moved = widget.as_weak();
    widget.on_drag_ended(move || {
        if let Some(widget) = moved.upgrade() {
            // Once more where the pointer let go: the last move may never have been told.
            follow_pointer(widget.window());
            DRAG.with(|drag| drag.set(None));
            let at = widget.window().position();
            // The app knows the place too: a widget hidden now is kept on the screen from there.
            write_settings(&place::moved_to((at.x, at.y)));
        }
    });
}

/// Where the window and the pointer were on the screen when a drag began.
pub type DragStart = ((i32, i32), (i32, i32));

thread_local! {
    /// The drag under way.
    static DRAG: std::cell::Cell<Option<DragStart>> = const { std::cell::Cell::new(None) };
}

/// Puts the window where the drag has taken it: as far from where it began as the pointer is from
/// where it was pressed. Worked out from the start each time rather than added up step by step,
/// which lost steps: a drag of -80, +40 in eight jumps of the pointer moved it by -70, 35 in about
/// half the runs (Measured on Windows 10.0.22621).
pub fn follow_pointer(window: &slint::Window) {
    let (Some(((left, top), (from_x, from_y))), Some((x, y))) =
        (DRAG.with(std::cell::Cell::get), system::cursor())
    else {
        return;
    };
    window.set_position(slint::PhysicalPosition::new(
        left + x - from_x,
        top + y - from_y,
    ));
}

/// Gives the widget the size and the locks the file names, wires the resize from its edges and
/// places the widget; answers where.
pub fn size_widget(widget: &Widget, settings: &Settings) -> (i32, i32) {
    let (size, follows) = fit_size(widget, settings);
    widget.on_resize_started({
        let resized = widget.as_weak();
        move |edge, x, y| {
            if let Some(widget) = resized.upgrade() {
                resize_started(&widget, edge, (x, y));
            }
        }
    });
    widget.on_resized({
        let resized = widget.as_weak();
        move || {
            if let Some(widget) = resized.upgrade() {
                resize_step(&widget);
            }
        }
    });
    widget.on_resize_ended({
        let resized = widget.as_weak();
        move || {
            if let Some(widget) = resized.upgrade() {
                resize_ended(&widget);
            }
        }
    });
    place_widget(widget, settings.saved_place(), size, follows)
}

/// The size a hand chose, or the standard width with the height following the rows; and the
/// locks. Answers the size and whether the height follows.
pub fn fit_size(widget: &Widget, settings: &Settings) -> (Size, bool) {
    let style = settings.style();
    let (size, follows) = settings.widget_size(style);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a size on screen and a widget's lengths in logical pixels, and a size on offer"
    )]
    {
        widget.set_scale(style.scale() as f32);
        widget.set_row_height(style.row() as f32);
        widget.set_list_padding(style.list_padding() as f32);
        widget.set_row_inset(style.row_inset() as f32);
        widget.set_dismiss_width(style.dismiss_width() as f32);
        widget.set_navigation_height(style.navigation_height() as f32);
        widget.set_fixed_width(size.width as f32);
        widget.set_fixed_height(size.height as f32);
    }
    widget.set_follows(follows);
    widget.set_locks_size(settings.locks_size);
    widget.set_locks_position(settings.locks_position);
    (size, follows)
}

/// The widget's measures at the size it is drawn at: the window holds the size in force, set by
/// `fit_size`, so a drag, a resize and a card measure as the rows were laid out.
pub fn widget_style(widget: &Widget) -> style::WidgetStyle {
    style::WidgetStyle::from_window(widget.get_scale())
}

/// Where the window and the pointer were on the screen when a resize began, on which edge, and
/// whether the height followed the rows before it.
pub type ResizeStart = (Edge, card::ScreenRect, (i32, i32), bool);

thread_local! {
    /// The resize under way.
    static RESIZE: Cell<Option<ResizeStart>> = const { Cell::new(None) };
}

/// A press on an edge strip at `pressed`, in logical pixels of the window: where the window and
/// the pointer were, and the height stops following the rows for the drag, as Swift's
/// `isUserResizing` stops it. The pointer is worked out from the window, as a drag's is: by the
/// time the press is handled the pointer may have moved on, and a resize read from the cursor then
/// fell three pixels short of a drag of thirty (Measured on Windows 10.0.22621).
pub fn resize_started(widget: &Widget, edge: i32, pressed: (f32, f32)) {
    let Some(edge) = edges::edge(edge) else {
        return;
    };
    let window = widget.window();
    let (at, size) = (window.position(), window.size());
    let scale = window.scale_factor();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a point on screen in whole pixels"
    )]
    let pointer = (
        at.x + (pressed.0 * scale).round() as i32,
        at.y + (pressed.1 * scale).round() as i32,
    );
    let frame = card::ScreenRect {
        left: f64::from(at.x),
        top: f64::from(at.y),
        width: f64::from(size.width),
        height: f64::from(size.height),
    };
    RESIZE.with(|resize| resize.set(Some((edge, frame, pointer, widget.get_follows()))));
    let logical = size.to_logical(scale);
    widget.set_fixed_width(logical.width);
    widget.set_fixed_height(logical.height);
    widget.set_follows(false);
}

/// Sizes and places the window where the resize has taken it — the core's `resized_frame`, from
/// where it began and where the pointer is now, as a drag is worked out — and answers that frame
/// in physical pixels.
pub fn resize_step(widget: &Widget) -> Option<card::ScreenRect> {
    let (edge, initial, (from_x, from_y), _) = RESIZE.with(Cell::get)?;
    let (x, y) = system::cursor()?;
    let window = widget.window();
    let scale = f64::from(window.scale_factor());
    let floor = widget_style(widget).minimum();
    let minimum = Size::new(floor.width * scale, floor.height * scale);
    let frame = edges::resized(
        initial,
        edge,
        (f64::from(x - from_x), f64::from(y - from_y)),
        minimum,
    );
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a frame on screen in whole pixels, and a size in logical pixels"
    )]
    {
        window.set_position(slint::PhysicalPosition::new(
            frame.left.round() as i32,
            frame.top.round() as i32,
        ));
        widget.set_fixed_width((frame.width / scale) as f32);
        widget.set_fixed_height((frame.height / scale) as f32);
    }
    crate::refit_rows();
    Some(frame)
}

/// The resize let go: the widget takes its last step, and the file keeps its size, in logical
/// pixels, and its place, which a drag on the left or the top edge moves. The core's `save_size`
/// ends the following, so a new session does not resize what a hand has just sized. A press that
/// changed nothing writes nothing and gives the following back, as on macOS; after a resize it
/// comes back through Reset Size in the settings window.
pub fn resize_ended(widget: &Widget) {
    let frame = resize_step(widget);
    let start = RESIZE.with(Cell::take);
    let (Some(frame), Some((_, initial, _, followed))) = (frame, start) else {
        return;
    };
    let moved = [
        frame.left - initial.left,
        frame.top - initial.top,
        frame.width - initial.width,
        frame.height - initial.height,
    ];
    if moved.iter().all(|step| step.abs() < 0.5) {
        widget.set_follows(followed);
        return;
    }
    let scale = f64::from(widget.window().scale_factor());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a place on screen in whole pixels"
    )]
    let top_left = (frame.left.round() as i32, frame.top.round() as i32);
    let mut writes = save_size(
        Size::new(frame.width / scale, frame.height / scale),
        widget_style(widget).minimum(),
    )
    .to_vec();
    writes.extend(place::moved_to(top_left));
    write_settings(&writes);
}

/// Puts the widget where the core's `origin` says, given the place the file keeps (`place`) and
/// the widget's size, and answers where that is.
pub fn place_widget(
    widget: &Widget,
    saved: Option<(f64, f64)>,
    size: Size,
    follows: bool,
) -> (i32, i32) {
    // Not the window's size: before its first show it has none, 0 by 0 (Measured on Windows
    // 10.0.22621). The widget's width, and the height a hand chose or, while the height follows
    // the rows, the least it is.
    let height = if follows {
        widget_style(widget).minimum().height
    } else {
        size.height
    };
    let scale = f64::from(system::system_scale().max(1.0));
    let areas: Vec<_> = system::work_areas().into_iter().map(screen_area).collect();
    let size = (size.width * scale, height * scale);
    let margin = SCREEN_MARGIN * scale;
    let at = place::opening_top_left(saved, size, &areas, primary_area(), margin);
    put_at(widget, at)
}

/// A widget whose height follows its rows has grown: its top left corner stays, unless the new
/// height reaches past the screen's end, and then the widget moves up. Off the screen the place
/// is the file's, where a drag wrote it.
pub fn keep_on_screen(app: &mut App) {
    let widget = &app.widget;
    if !widget.get_follows() || DRAG.with(Cell::get).is_some() {
        return;
    }
    let height =
        widget_style(widget).followed_height(app.ids.len()) + f64::from(widget.get_usage_height());
    if app
        .kept_height
        .is_some_and(|kept| (kept - height).abs() < 0.5)
    {
        return;
    }
    app.kept_height = Some(height);
    let window = widget.window();
    let place = if window.is_visible() {
        let at = window.position();
        Some((f64::from(at.x), f64::from(at.y)))
    } else {
        app.settings.saved_place()
    };
    // The scale of the screen it stands on; a window never shown has none yet.
    let scale = f64::from(if window.is_visible() {
        window.scale_factor()
    } else {
        system::system_scale().max(1.0)
    });
    let areas: Vec<_> = system::work_areas().into_iter().map(screen_area).collect();
    if let Some((left, top)) =
        place.and_then(|at| place::raised(at, height * scale, &areas, SCREEN_MARGIN * scale))
    {
        put_at(widget, (left, top));
    }
}

/// Puts the widget's corner there and answers with the whole pixels it stands at.
pub fn put_at(widget: &Widget, (left, top): (f64, f64)) -> (i32, i32) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a place on screen in whole pixels"
    )]
    let at = (left.round() as i32, top.round() as i32);
    widget
        .window()
        .set_position(slint::PhysicalPosition::new(at.0, at.1));
    at
}

pub fn screen_area(
    ((left, top, right, bottom), _): ((i32, i32, i32, i32), bool),
) -> card::ScreenRect {
    card::ScreenRect {
        left: f64::from(left),
        top: f64::from(top),
        width: f64::from(right - left),
        height: f64::from(bottom - top),
    }
}

/// The main screen's work area in physical pixels; a common screen's when none answers.
pub fn primary_area() -> card::ScreenRect {
    system::work_areas()
        .into_iter()
        .find(|(_, primary)| *primary)
        .map_or(
            card::ScreenRect {
                left: 0.0,
                top: 0.0,
                width: 1920.0,
                height: 1040.0,
            },
            screen_area,
        )
}

/// Writes where the widget now is into the settings file. A failed write leaves the widget as it
/// is: it only opens at the corner next time.
pub fn save_place(
    file: Option<&std::path::Path>,
    top_left: (i32, i32),
    in_force: &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
) {
    if let Some(file) = file {
        save_settings(file, &place::moved_to(top_left), in_force);
    }
}
