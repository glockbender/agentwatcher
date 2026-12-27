//! The app's one window: made when it is first asked for, opened on the tab somebody
//! asks for, moved between its tabs and closed. What stands on a tab is `src/projects_page.rs`'s
//! and `src/settings_pages.rs`'s, and both ask `shown` first: a tab that is not open draws nothing
//! and reads nothing.

use std::time::Duration;

use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};

use crate::shortcut::Shortcuts;
use crate::ui::{AppTab, AppWindow};
use crate::{
    APP, codex_trust, login, projects, projects_page, refresh, settings_pages, settings_window,
    show_login, system,
};

/// The window while it is on the screen with `tab` open.
pub fn shown(window: Option<&AppWindow>, tab: AppTab) -> Option<&AppWindow> {
    window.filter(|window| window.window().is_visible() && window.get_open_tab() == tab)
}

/// The window, made and wired the first time.
pub fn made() -> Option<AppWindow> {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        if app.window.is_none() {
            let window = AppWindow::new().ok()?;
            if !system::has_fluent_icons() {
                window.set_icon_font("Segoe MDL2 Assets".into());
            }
            projects::label(&window);
            settings_window::label(&window);
            projects_page::wire(&window);
            settings_pages::wire_settings(&window);
            window.on_samples_resized(refresh);
            wire(&window);
            app.window = Some(window);
        }
        app.window.as_ref().map(ComponentHandle::clone_strong)
    })
}

/// Puts `tab` in front of the other one. The recorder of the shortcut ends with the settings:
/// it would otherwise keep the shortcut let go.
pub fn turn_to(window: &AppWindow, tab: AppTab) {
    if window.get_open_tab() != tab {
        settings_pages::with_shortcuts(Shortcuts::stop_recording);
        window.set_open_tab(tab);
    }
}

fn wire(window: &AppWindow) {
    let pressed = window.as_weak();
    window.on_tab_chosen(move |tab| {
        let Some(window) = pressed.upgrade() else {
            return;
        };
        if window.get_open_tab() == tab {
            return;
        }
        turn_to(&window, tab);
        match tab {
            AppTab::Projects => projects_page::came_forward(),
            AppTab::Settings => settings_pages::came_forward(),
        }
    });
    let closing = window.as_weak();
    window.window().on_close_requested(move || {
        settings_pages::with_shortcuts(Shortcuts::stop_recording);
        codex_trust::left();
        // Drawn once more for the recorder's button. Not on Projects & Recent: the drawing would
        // start the reads the closing just stopped.
        if closing
            .upgrade()
            .is_some_and(|window| window.get_open_tab() == AppTab::Settings)
        {
            refresh();
        }
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                app.projects.close();
            }
        });
        slint::CloseRequestResponse::HideWindow
    });
    // Losing the foreground it stands among the other windows again. Handed to the event loop:
    // Windows may tell of either while the app is being changed.
    let sinking = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::Focused(is_focused) = event {
            let is_focused = *is_focused;
            let window = sinking.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(window) = window.upgrade() else {
                    return;
                };
                if !is_focused {
                    system::sink_window(window.window());
                    return;
                }
                // Task Manager may have switched it while the window stood behind.
                show_login(login::starts_now());
                if window.get_open_tab() == AppTab::Projects {
                    projects_page::came_forward();
                }
            });
        }
        EventResult::Propagate
    });
}

/// Shows the window and gives it the foreground, on the screen that holds `at` when there is one,
/// over every other window when it `floats`.
pub fn bring_forward(window: &AppWindow, floats: bool, at: Option<(i32, i32)>) {
    let _ = window.show();
    // The window is filled only while it is on the screen.
    refresh();
    place(window, floats, at, MAKING_ATTEMPTS);
}

/// How many times, 20 ms apart, a window not made yet is looked at again: two seconds.
const MAKING_ATTEMPTS: u8 = 100;

/// Slint makes the system's window at the event loop's next turn after the first `show`, not in
/// it (Measured on Windows 10.0.22621): until then there is nothing to put anywhere.
fn place(window: &AppWindow, floats: bool, at: Option<(i32, i32)>, attempts: u8) {
    if !window.window().has_winit_window() {
        let weak = window.as_weak();
        if attempts > 0 {
            slint::Timer::single_shot(Duration::from_millis(20), move || {
                if let Some(window) = weak.upgrade() {
                    place(&window, floats, at, attempts - 1);
                }
            });
        }
        return;
    }
    if let Some(at) = at {
        put_on_screen(window.window(), at);
    }
    let _ = window.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
    if floats {
        system::float_window(window.window());
    }
}

/// Moves the window to the middle of the work area `at` lies in, unless it stands there already.
fn put_on_screen(window: &slint::Window, at: (i32, i32)) {
    let Some((left, top, right, bottom)) = system::work_area_at(at.0, at.1) else {
        return;
    };
    let place = window.position();
    let size = window.size();
    let (width, height) = (
        i32::try_from(size.width).unwrap_or(0),
        i32::try_from(size.height).unwrap_or(0),
    );
    let middle = (place.x + width / 2, place.y + height / 2);
    if middle.0 >= left && middle.0 < right && middle.1 >= top && middle.1 < bottom {
        return;
    }
    window.set_position(slint::PhysicalPosition::new(
        left + (right - left - width) / 2,
        top + (bottom - top - height) / 2,
    ));
}
