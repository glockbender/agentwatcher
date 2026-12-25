//! The settings window's Your Themes, Waiting Beacon and Appearance presses on themes: a theme
//! added, imported, exported, edited or deleted. The files are `theme_files`' of `native/windows-app`.

use agent_watch_core::theme::Theme;
use agent_watch_core::theme_editor::ThemeScope;
use agent_watch_core::theme_store::{NEW_NAME, ThemeShelf};
use agent_watch_windows::theme_files;
use slint::ComponentHandle;

use crate::settings::Settings;
use crate::settings_pages::{settings_owner, walk};
use crate::ui::SettingsWindow;
use crate::{APP, note_kept, refresh, settings_window, theme_editor, write_settings};

/// The Your Themes page: a theme added under a free name and put in use, as Swift's `ThemeStore`
/// does; a delete asked first, then the file handed to the Recycle Bin; the folder opened in
/// Explorer. Appearance's `Import…`, `Export…` and `New Theme` come here too.
pub fn wire_themes_page(window: &SettingsWindow) {
    window.on_new_theme(|| {
        act_on_themes(|themes, shelf, _| {
            theme_files::add_theme(themes, shelf, shelf.new_theme(&Theme::standard(), NEW_NAME))
        });
    });
    // Edit puts the theme in use and opens it in the editor, as Swift's `SettingsModel.edit`: the
    // editor changes the theme on screen, so what it shows is what the widget does.
    window.on_theme_edit(|index| {
        let write = APP.with(|app| {
            let app = app.borrow();
            settings_window::kept_theme(&app.as_ref()?.settings, index)
                .map(agent_watch_core::theme_store::select)
        });
        if let Some(write) = write {
            write_settings(&[write]);
            walk(|history| history.go(agent_watch_core::settings_pages::SettingsPage::Theme));
        }
    });
    window.on_theme_duplicated(|index| {
        act_on_kept_theme(index, |themes, shelf, theme| {
            theme_files::add_theme(themes, shelf, shelf.duplicate(&theme))
        });
    });
    window.on_theme_delete_asked(|index| {
        APP.with(|app| {
            let mut app = app.borrow_mut();
            let Some(app) = app.as_mut() else { return };
            let Some(name) =
                settings_window::kept_theme(&app.settings, index).map(|theme| theme.name.clone())
            else {
                return;
            };
            if let Some(window) = app.settings_window.as_ref() {
                window.set_question_title(settings_window::delete_question(&name).into());
                window.set_asking(true);
            }
            app.deleting = Some(name);
        });
    });
    window.on_delete_cancelled(|| {
        let _ = end_question();
    });
    window.on_delete_confirmed(|| {
        let Some(name) = end_question() else { return };
        act_on_themes(|themes, shelf, values| {
            theme_files::delete_theme(
                themes,
                shelf,
                values,
                &name,
                theme_files::move_to_recycle_bin,
            )
        });
    });
    window.on_theme_imported(import_theme_file);
    window.on_theme_exported(export_kept_theme);
    window.on_theme_in_use_exported(export_theme_in_use);
    window.on_show_folder(|| {
        let Some(folder) =
            APP.with(|app| app.borrow().as_ref().and_then(|app| app.support.clone()))
        else {
            return;
        };
        let themes = folder.join("Themes");
        // The folder made first, as Swift's `showThemeFolder` does, so there is one to open.
        if std::fs::create_dir_all(&themes).is_ok() {
            let _ = std::process::Command::new("explorer.exe")
                .arg(&themes)
                .spawn();
        }
    });
}

/// `Import…`: a theme file chosen in Windows' Open dialog added to the folder and put in use.
pub fn import_theme_file() {
    let Some(owner) = settings_owner() else {
        return;
    };
    // On a thread of its own: the dialog runs its own loop until it is answered, and the
    // app's loop goes on meanwhile — hooks, the widget, the clock.
    std::thread::spawn(move || {
        let Some(path) = agent_watch_windows::choose_file_to_open(owner, IMPORT_TITLE) else {
            return;
        };
        let read = std::fs::read(&path);
        let _ = slint::invoke_from_event_loop(move || {
            act_on_themes(|themes, shelf, _| match read {
                Ok(bytes) => theme_files::import_theme(themes, shelf, &bytes),
                Err(error) => theme_files::Edited {
                    writes: Vec::new(),
                    error: Some(theme_files::EditError::Disk(error)),
                },
            });
        });
    });
}

/// Your Themes' `Export…`: the theme at `index` of the list.
pub fn export_kept_theme(index: i32) {
    let theme = APP.with(|app| {
        let app = app.borrow();
        settings_window::kept_theme(&app.as_ref()?.settings, index).cloned()
    });
    if let Some(theme) = theme {
        export_theme_file(theme);
    }
}

/// Appearance's `Export…`: the theme in use, the built-in one included, as Swift's.
pub fn export_theme_in_use() {
    let theme = APP.with(|app| Some(app.borrow().as_ref()?.settings.theme.clone()));
    if let Some(theme) = theme {
        export_theme_file(theme);
    }
}

/// A theme written where Windows' Save dialog says.
pub fn export_theme_file(theme: Theme) {
    let Some(owner) = settings_owner() else {
        return;
    };
    std::thread::spawn(move || {
        let suggested = theme_files::export_name(&theme);
        let Some(path) = agent_watch_windows::choose_file_to_save(owner, "", &suggested) else {
            return;
        };
        let written = theme_files::export_theme(&theme, &path);
        let _ = slint::invoke_from_event_loop(move || {
            let problem = written
                .err()
                .map(|error| {
                    settings_window::theme_problem_text(&theme_files::EditError::Disk(error))
                })
                .unwrap_or_default();
            APP.with(|app| {
                if let Some(app) = app.borrow_mut().as_mut() {
                    app.theme_problem = problem;
                }
            });
            write_settings(&[]);
        });
    });
}

/// What the Open dialog asks, as Swift's `NSOpenPanel.message`.
pub const IMPORT_TITLE: &str = "Choose a theme file to add to Agent Watch.";

/// The question put away; the theme it asked about, when it still asked.
pub fn end_question() -> Option<String> {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        if let Some(window) = app.settings_window.as_ref() {
            window.set_asking(false);
        }
        app.deleting.take()
    })
}

/// The Waiting Beacon page's theme controls: the corner and the sliders, which change the theme
/// in use; a slider is held where the hand has it until it is let go.
pub fn wire_beacon_page(window: &SettingsWindow) {
    window.on_corner_chosen(|index| {
        if let Some(change) = settings_window::corner_change(index) {
            change_theme(change);
        }
    });
    let moved = window.as_weak();
    window.on_beacon_field_moved(move |index, value| {
        hold_number(Some(theme_editor::HeldNumber {
            group: theme_editor::NumberGroup::Beacon,
            index,
            value,
        }));
        if let Some(window) = moved.upgrade() {
            theme_editor::moved(&window, theme_editor::NumberGroup::Beacon, index, value);
        }
    });
    window.on_beacon_field_released(|index, value| {
        theme_editor::released(theme_editor::NumberGroup::Beacon, index, value);
    });
}

/// The theme's slider a hand holds now, or none once it is let go.
pub fn hold_number(held: Option<theme_editor::HeldNumber>) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.held_number = held;
        }
    });
}

/// Which of the theme's looks the Edit Theme page changes from now on.
pub fn set_theme_scope(scope: ThemeScope) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.theme_scope = scope;
        }
    });
    refresh();
}

/// A change to the theme in use from the settings window: written into the themes folder — a copy
/// first when the theme in use is the built-in one — from the folder as it is now, and the app
/// read again. Why it was not made stays on the page until the next change.
pub fn change_theme(change: impl Fn(&mut Theme)) {
    act_on_themes(|themes, shelf, values| theme_files::edit_theme(themes, shelf, values, change));
}

/// A theme of the Your Themes list, by its place there, acted on from the folder as it is now:
/// nothing when the list has changed under the hand.
pub fn act_on_kept_theme(
    index: i32,
    act: impl FnOnce(&std::path::Path, &ThemeShelf, Theme) -> theme_files::Edited,
) {
    let Some(theme) = APP.with(|app| {
        let app = app.borrow();
        settings_window::kept_theme(&app.as_ref()?.settings, index).cloned()
    }) else {
        return;
    };
    act_on_themes(|themes, shelf, _| act(themes, shelf, theme));
}

/// What a page does to the themes folder — a change, an addition, a delete — done from the
/// folder and the settings file as they are now, then the app read again. Why it was not done
/// stays on the page until the next change.
pub fn act_on_themes(
    act: impl FnOnce(
        &std::path::Path,
        &ThemeShelf,
        &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
    ) -> theme_files::Edited,
) {
    let Some((folder, in_force)) = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        Some((app.support.clone()?, app.settings.values().clone()))
    }) else {
        return;
    };
    // The theme in use is named in the settings file: a file that does not read is moved aside
    // first, as a write of the settings would, and the change starts from the settings in force.
    let file = folder.join("settings.json");
    let kept = agent_watch_windows::settings_file::keep_aside_if_unreadable(&file, &in_force);
    let (problem, writes) = if let Ok(kept) = kept {
        note_kept(kept.as_deref());
        let (values, shelf) = Settings::read(&folder);
        let values = values.unwrap_or(in_force);
        let edited = act(&folder.join("Themes"), &shelf, &values);
        let problem = edited
            .error
            .as_ref()
            .map(settings_window::theme_problem_text)
            .unwrap_or_default();
        (problem, edited.writes)
    } else {
        (settings_window::UNREADABLE_SETTINGS.to_owned(), Vec::new())
    };
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.theme_problem = problem;
        }
    });
    write_settings(&writes);
}
