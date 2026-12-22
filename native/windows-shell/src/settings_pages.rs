//! The settings window opened, filled and wired: every page but Tooling, Git Protection, Working
//! Copies and the theme's. What a page says is worked out in `settings_window`.

use std::time::Duration;

use agent_watch_core::settings_pages::SettingsHistory;
use agent_watch_core::settings_window::{
    OrderDemo, listed_parts, row_layout_writes, synced_listed_parts,
};
use agent_watch_core::theme::Look;
use agent_watch_core::theme_look::TextColours;
use agent_watch_core::widget_row::{RowLayout, WidgetResources};
use agent_watch_core::widget_settings::SettingWrite;
use agent_watch_core::{SessionOrdering, SessionSnapshot, event_log, virtual_key_shortcut};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;

use crate::row_view::{row_model, ui_row};
use crate::settings::Settings;
use crate::style::WidgetStyle;
use crate::themes_page::{wire_beacon_page, wire_themes_page};
use crate::tooling_page::{tooling_page_opened, wire_tooling_page};
use crate::ui::{PlacedRow, SettingsWindow};
use crate::widget_frame::{fit_size, reset_position};
use crate::{
    APP, App, SETTINGS_NOTE, fit, git_protection, hide_widget, refresh, reveal, rows,
    settings_window, shortcut, system, theme_editor, toggle_event_log, update, working_copies,
    write_settings,
};

/// The settings window's number, for a dialog to belong to it.
pub fn settings_owner() -> Option<isize> {
    APP.with(|app| {
        let app = app.borrow();
        system::window_number(app.as_ref()?.settings_window.as_ref()?.window())
    })
}

/// The settings window's made-up rows, which follow the template and the theme as the widget
/// does: the Widget page's two samples and the Order page's list.
pub fn fill_samples(app: &mut App, look: &Look, colours: &TextColours, dark: bool, pixels: u32) {
    let Some(window) = &app.settings_window else {
        return;
    };
    let room = sample_room(window);
    let mut fit = |views: &[rows::RowView]| {
        fit::fit_all(
            views,
            room,
            WidgetStyle::STANDARD,
            &app.widget,
            &mut app.widths,
        )
    };
    let samples = fit(&rows::sample_rows(&app.settings, look, colours));
    window.set_sample_rows(row_model(&samples, &mut app.agent_icons, dark, pixels));
    let phases = fit(&rows::phase_rows(&app.settings, look, colours));
    window.set_phase_rows(row_model(&phases, &mut app.agent_icons, dark, pixels));
    window.set_sample_surface(app.widget.get_surface());
    window.set_sample_secondary(app.widget.get_secondary());
    let edited = theme_editor::Edited {
        scope: app.theme_scope,
        dark_on_screen: dark,
    };
    theme_editor::panel_samples(window, &app.settings, edited, |look, colours| {
        let rows = fit(&rows::phase_rows(&app.settings, look, colours));
        row_model(&rows, &mut app.agent_icons, edited.dark(), pixels)
    });
    fill_order_demo(app, look, colours, dark, pixels);
}

/// How wide a sample row is in the settings window: what the sidebar, the page's and the group's
/// margins and the panel's own leave (`ui/settings.slint`).
fn sample_room(window: &SettingsWindow) -> f64 {
    f64::from(window.get_sample_room())
}

/// The Order page's made-up list as it now stands, each row at its place so that a move slides;
/// started over when the order or the blocks changed, and played while the page is in sight.
pub fn fill_order_demo(app: &mut App, look: &Look, colours: &TextColours, dark: bool, pixels: u32) {
    let Some(window) = &app.settings_window else {
        return;
    };
    let wanted = (app.settings.order, app.settings.blocks.clone());
    if app.demo_for != wanted {
        app.order_demo = OrderDemo::default();
        app.demo_ordering = SessionOrdering::new();
        app.demo_for = wanted;
    }
    let demo = &app.order_demo;
    let views = rows::rows(
        demo.sessions(),
        &mut app.demo_ordering,
        // The made-up sessions have no process: their resources part draws nothing.
        rows::Listing {
            held: None,
            resources: &WidgetResources::default(),
        },
        &app.settings,
        look,
        colours,
        demo.now(),
    );
    let views = fit::fit_all(
        &views,
        sample_room(window),
        WidgetStyle::STANDARD,
        &app.widget,
        &mut app.widths,
    );
    let fixed: Vec<&str> = demo.sessions().iter().map(SessionSnapshot::id).collect();
    let ordered: Vec<&str> = views.iter().map(|view| view.id.as_str()).collect();
    let placed: Vec<PlacedRow> = fixed
        .iter()
        .zip(settings_window::places(&fixed, &ordered))
        .filter_map(|(id, place)| {
            let view = views.iter().find(|view| view.id == *id)?;
            Some(PlacedRow {
                row: ui_row(view, &mut app.agent_icons, dark, pixels),
                place,
            })
        })
        .collect();
    // Row by row, so a row the order moved slides to its place instead of being drawn anew.
    if let Some(model) = settings_window::refreshed(&window.get_placed_rows(), placed) {
        window.set_placed_rows(model);
    }
    let plays = settings_window::demo_plays(
        window.window().is_visible(),
        app.history.page(),
        app.settings.order,
    );
    if !plays {
        app.demo_timer.stop();
    } else if !app.demo_timer.running() {
        let step = app.settings.theme.timing.widget.order_example_step;
        app.demo_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs_f64(step.max(0.5)),
            advance_demo,
        );
    }
}

/// One step of the made-up list, the theme's step later.
pub fn advance_demo() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            let step = app.settings.theme.timing.widget.order_example_step;
            app.order_demo
                .advance(Duration::from_secs_f64(step.max(0.5)));
        }
    });
    refresh();
}

/// The settings window, when it has been made, as the app now is.
pub fn fill_settings_window(app: &mut App) {
    // The list read again when the row was changed from somewhere else, the file by hand
    // included; kept as it is otherwise, so a part switched off stays where a drag put it.
    app.listed_parts = synced_listed_parts(&app.listed_parts, &app.settings.layout);
    let Some(window) = &app.settings_window else {
        return;
    };
    let faulted_sessions = app
        .engine
        .snapshots()
        .values()
        .filter(|snapshot| snapshot.monitoring_fault.is_some())
        .count();
    settings_window::fill(
        window,
        &settings_window::Shown {
            history: &app.history,
            settings: &app.settings,
            listed: &app.listed_parts,
            widget_on: !app.hidden,
            is_reading: app.transcripts.is_polling(),
            faulted_sessions,
            resources: settings_window::ResourcesNow {
                report: app.resources.report(),
                is_reading: app.resources.is_reading(),
            },
            themes_writable: app.support.is_some(),
            theme_problem: &app.theme_problem,
            held_number: app.held_number,
            edited: theme_editor::Edited {
                scope: app.theme_scope,
                dark_on_screen: app.settings.is_dark(system::taskbar_is_dark()),
            },
            settings_note: &SETTINGS_NOTE.with(|note| note.borrow().clone()),
            shortcuts: &app.shortcuts,
            event_log_button: if app
                .event_window
                .as_ref()
                .is_some_and(|window| window.window().is_visible())
            {
                event_log::HIDE_TITLE
            } else {
                event_log::SHOW_TITLE
            },
            version: app.version.as_deref(),
        },
    );
}

/// The icon's `Settings…`: opens the settings window, or brings it forward.
pub fn open_settings() {
    let made = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        if app.settings_window.is_none() {
            let window = SettingsWindow::new().ok()?;
            settings_window::label(&window);
            wire_settings(&window);
            window.on_samples_resized(refresh);
            // Closing the window stops the recorder, which would otherwise keep the shortcut let go.
            window.window().on_close_requested(|| {
                with_shortcuts(shortcut::Shortcuts::stop_recording);
                refresh();
                slint::CloseRequestResponse::HideWindow
            });
            app.settings_window = Some(window);
        }
        app.settings_window.as_ref().map(ComponentHandle::as_weak)
    });
    // The settings file and the themes folder read again, as Swift's `present` does: either may
    // have been changed by hand since the last write.
    write_settings(&[]);
    if let Some(window) = made.and_then(|weak| weak.upgrade()) {
        if !window.window().is_visible()
            && let Some(page) = APP.with(|app| app.borrow().as_ref().map(|app| app.history.page()))
        {
            page_opened(page);
        }
        let _ = window.show();
        let _ = window.window().with_winit_window(|window| {
            window.set_minimized(false);
            window.focus_window();
        });
        // Once more, now that the window is on the screen: the made-up list of the Order page
        // plays only then, and with no session nothing else would refresh it.
        refresh();
    }
}

pub fn wire_settings(window: &SettingsWindow) {
    window.on_switched(
        |index, is_on| match settings_window::Switch::from_index(index) {
            // The widget's own switch: on shows it at once, rows or not, as the icon's menu
            // does; off hides it until it is shown again.
            Some(settings_window::Switch::ShowsWidget) => {
                if is_on {
                    reveal();
                } else {
                    hide_widget();
                }
            }
            Some(switch) => write_settings(&[switch.write(is_on)]),
            None => {}
        },
    );
    window.on_scope_chosen(|index| {
        if let Some(write) = settings_window::scope_write(index) {
            write_settings(&[write]);
        }
    });
    wire_beacon_page(window);
    theme_editor::wire(window);
    wire_themes_page(window);
    window.on_retention_chosen(|index| {
        if let Some(write) = settings_window::retention_write(index) {
            write_settings(&[write]);
        }
    });
    window.on_transcript_chosen(|index| {
        if let Some(write) = settings_window::transcript_write(index) {
            write_settings(&[write]);
        }
    });
    window.on_reset_position(reset_position);
    wire_shortcut(window);
    window.on_reset_size(|| {
        write_settings(&settings_window::reset_size_writes());
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                // The height follows the rows again, from wherever the widget stands now.
                app.kept_height = None;
                fit_size(&app.widget, &app.settings);
            }
        });
        refresh();
    });
    window.on_page_chosen(|index| {
        if let Some(page) = settings_window::page_at(index) {
            walk(|history| history.go(page));
        }
    });
    window.on_go_back(|| walk(SettingsHistory::go_back));
    window.on_go_forward(|| walk(SettingsHistory::go_forward));
    window.on_link_chosen(|index| {
        if let Some(page) =
            settings_window::link_target(index).filter(|page| settings_window::is_drawn(*page))
        {
            walk(|history| history.go(page));
        }
    });
    window.on_lamp_trip(rows::lamp_trip);
    wire_tooling_page(window);
    git_protection::wire(window);
    working_copies::wire(window);
    wire_rows_page(window);
    window.on_order_chosen(|index| {
        if let Some(write) = settings_window::order_write(index) {
            write_settings(&[write]);
        }
    });
    window.on_block_moved(|from, to| {
        let write = APP.with(|app| {
            let app = app.borrow();
            let app = app.as_ref()?;
            settings_window::block_move_write(
                &app.settings,
                usize::try_from(from).ok()?,
                usize::try_from(to).ok()?,
            )
        });
        match write {
            Some(write) => write_settings(&[write]),
            None => refresh(),
        }
    });
    window.on_restore_order(|| write_settings(&settings_window::restore_order_writes()));
    window.on_icon_state_switched(|index, is_on| {
        write_from_settings(|settings| settings_window::icon_state_write(settings, index, is_on));
    });
    window.on_menu_state_switched(|index, is_on| {
        write_from_settings(|settings| settings_window::menu_state_write(settings, index, is_on));
    });
    window.on_theme_chosen(|index| {
        write_from_settings(|settings| settings_window::theme_write(settings, index));
    });
    window.on_scale_chosen(|index| {
        write_from_settings(|settings| settings_window::scale_write(settings, index));
    });
    window.on_mode_chosen(|index| {
        if let Some(write) = settings_window::mode_write(index) {
            write_settings(&[write]);
        }
    });
}

/// The General page's recorder: listening lets the combination go, a press is heard from the
/// window's messages and written, and Clear writes none.
pub fn wire_shortcut(window: &SettingsWindow) {
    let watched = window.as_weak();
    window.on_shortcut_record_started(move || {
        // The recorder hears each key from the window's own messages. Asked here, where the
        // window surely exists: right after `show` winit may not have made it yet. Asking again
        // replaces the same subclass.
        if let Some(window) = watched.upgrade() {
            system::hear_key_presses(window.window(), record_key);
        }
        with_shortcuts(shortcut::Shortcuts::start_recording);
        refresh();
    });
    window.on_shortcut_record_stopped(|| {
        with_shortcuts(shortcut::Shortcuts::stop_recording);
        refresh();
    });
    window.on_event_log_toggled(toggle_event_log);
    window.on_check_now(|| update::check(true));
    window.on_shortcut_cleared(|| {
        with_shortcuts(|shortcuts| {
            shortcuts.clear_refusal();
            shortcuts.stop_recording();
        });
        write_settings(&[virtual_key_shortcut::set_shortcut(None)]);
    });
}

/// A key that went down in the settings window: the recorder takes it when it listens.
pub fn record_key(pressed: agent_watch_windows::global_shortcut::Shortcut) {
    let outcome = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.shortcuts.record(Some(pressed)))
    });
    match outcome {
        Some(shortcut::Press::Taken(shortcut)) => {
            write_settings(&[virtual_key_shortcut::set_shortcut(Some(shortcut))]);
        }
        Some(shortcut::Press::Cleared) => {
            write_settings(&[virtual_key_shortcut::set_shortcut(None)]);
        }
        Some(shortcut::Press::Cancelled | shortcut::Press::Refused) => refresh(),
        Some(shortcut::Press::Ignored) | None => {}
    }
}

pub fn with_shortcuts(change: impl FnOnce(&mut shortcut::Shortcuts)) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            change(&mut app.shortcuts);
        }
    });
}

/// Writes what `write` makes of the settings as the app now holds them; with nothing to write,
/// the window is filled again, so a switch that wrote nothing goes back.
pub fn write_from_settings(write: impl FnOnce(&Settings) -> Option<SettingWrite>) {
    let write = APP.with(|app| {
        let app = app.borrow();
        write(&app.as_ref()?.settings)
    });
    match write {
        Some(write) => write_settings(&[write]),
        None => refresh(),
    }
}

/// The Rows page: each change writes the whole template, as Swift does.
pub fn wire_rows_page(window: &SettingsWindow) {
    use settings_window::RowsEdit;
    let line = |index: i32| usize::try_from(index).ok();
    window.on_part_switched(move |index, is_on| {
        if let Some(line) = line(index) {
            edit_rows(RowsEdit::Switch { line, is_on });
        }
    });
    window.on_part_variant_chosen(move |index, variant| {
        if let (Some(line), Some(variant)) = (line(index), line(variant)) {
            edit_rows(RowsEdit::Variant { line, variant });
        }
    });
    window.on_kind_counted(move |kind, is_counted| {
        if let Some(kind) = line(kind) {
            edit_rows(RowsEdit::Count { kind, is_counted });
        }
    });
    window.on_shorten_chosen(move |index| {
        if let Some(index) = line(index) {
            edit_rows(RowsEdit::Shorten(index));
        }
    });
    window.on_keep_column_switched(|is_kept| edit_rows(RowsEdit::KeepColumn(is_kept)));
    window.on_part_moved(move |from, to| {
        let (Some(from), Some(to)) = (line(from), line(to)) else {
            return;
        };
        let writes = APP.with(|app| {
            let mut app = app.borrow_mut();
            let app = app.as_mut()?;
            let (listed, layout) =
                settings_window::moved_rows(&app.listed_parts, &app.settings.layout, from, to)?;
            // The list keeps the drop even where the row does not change: a part switched off
            // keeps the place it was dragged to.
            app.listed_parts = listed;
            Some(row_layout_writes(&layout))
        });
        match writes {
            Some(writes) => write_settings(&writes),
            None => refresh(),
        }
    });
    window.on_restore_rows(|| {
        let standard = RowLayout::standard();
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                app.listed_parts = listed_parts(&standard);
            }
        });
        write_settings(&row_layout_writes(&standard));
    });
}

/// A change of the Rows page written into the file, or nothing when the core refuses it.
pub fn edit_rows(edit: settings_window::RowsEdit) {
    let writes = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        settings_window::edited_layout(edit, &app.listed_parts, &app.settings.layout)
            .map(|layout| row_layout_writes(&layout))
    });
    match writes {
        Some(writes) => write_settings(&writes),
        // Refused: the window shows the file as it is, the switch that was clicked included.
        None => refresh(),
    }
}

/// A step through the settings window's pages; one Windows does not draw yet is not stepped to.
pub fn walk(step: impl FnOnce(&mut SettingsHistory)) {
    let page = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let mut history = app.history.clone();
        step(&mut history);
        // The recorder goes with its page and stops listening, as on macOS.
        app.shortcuts.stop_recording();
        if settings_window::is_drawn(history.page()) {
            app.history = history;
        }
        Some(app.history.page())
    });
    if let Some(page) = page {
        page_opened(page);
    }
    // A page that shows themes reads their folder again, as Swift's does: a file dropped in or
    // corrected there by hand is listed.
    if page.is_some_and(settings_window::shows_themes) {
        write_settings(&[]);
    } else {
        refresh();
    }
}

/// A page came on screen, by a walk to it or with the window: one that shows files reads them
/// again, since they may have been changed by hand meanwhile.
pub fn page_opened(page: agent_watch_core::settings_pages::SettingsPage) {
    use agent_watch_core::settings_pages::SettingsPage;
    match page {
        SettingsPage::Tooling => tooling_page_opened(),
        SettingsPage::GitProtection => git_protection::opened(),
        SettingsPage::WorktreeDisk => working_copies::opened(),
        _ => {}
    }
}
