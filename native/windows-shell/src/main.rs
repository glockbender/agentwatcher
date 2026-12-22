//! Agent Watch on Windows: the shell on Slint (ADR-0034) over `agent_watch_core` and
//! `agent_watch_windows`. The rules stay in the core; this package draws and wires.
//!
//! So far: the hook channel feeds the core's session engine, the widget shows a row for each
//! session (step 5.3 of `docs/windows-plan.md`), and the icon in the notification area says how
//! many sessions are in which state and quits. The widget never takes focus. An agent's process
//! is watched, and its end closes the session; a working session's transcript is read on the
//! core's schedule, so a turn the hooks never end — an interruption — ends all the same; one
//! whose process nobody watches says "no signal" after half an hour of silence.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("agent-watch-windows-shell builds on Windows only");

mod agent_icons;
mod background;
mod beacon;
mod card;
mod click;
mod discovery;
mod edges;
mod git_protection;
mod links;
mod live_rows;
mod login;
mod memory;
mod overflow;
mod place;
mod projects;
mod projects_window;
mod records;
mod resources;
mod rows;
mod settings;
mod settings_window;
mod shortcut;
mod silence;
mod sphere;
mod style;
mod system;
mod theme_editor;
mod tooling;
mod transcripts;
mod update;
mod usage;
mod working_copies;

#[allow(
    clippy::all,
    clippy::pedantic,
    reason = "Slint generates this module; its lints are Slint's"
)]
mod ui {
    slint::include_modules!();
}

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_watch_core::end_agent_question;
use agent_watch_core::event::normalize_request;
use agent_watch_core::event_log;
use agent_watch_core::geometry::Rect;
use agent_watch_core::geometry::Size;
use agent_watch_core::menu::{self, NO_ACTIVE_SESSIONS, widget_line_title};
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::presence::{self, RowDismissal};
use agent_watch_core::project_catalog::WatchDestination;
use agent_watch_core::resource_figures;
use agent_watch_core::session::{self, SessionAttention};
use agent_watch_core::session_reach::{self, AgentEnding, EndAgentReason, SessionClick};
use agent_watch_core::settings_pages::{IconHome, SettingsHistory};
use agent_watch_core::settings_window::{
    OrderDemo, listed_parts, row_layout_writes, synced_listed_parts,
};
use agent_watch_core::supervisor_log;
use agent_watch_core::theme::{LampMotion, Look, Theme};
use agent_watch_core::theme_editor::ThemeScope;
use agent_watch_core::theme_look::{IconCell, TextColours, phase_counts};
use agent_watch_core::theme_store::{NEW_NAME, ThemeShelf};
use agent_watch_core::usage::AgentUsageLimits;
use agent_watch_core::virtual_key_shortcut;
use agent_watch_core::waiting_chats::WaitingChats;
use agent_watch_core::widget_card::{
    CardMemory, HoverCardAction, LampShape, hover_card_text_counting,
};
use agent_watch_core::widget_frame::{Edge, centered_origin, save_size};
use agent_watch_core::widget_row::WidgetResources;
use agent_watch_core::widget_row::{RowLayout, RowPart};
use agent_watch_core::widget_settings::{ClosedSessionRetention, SettingWrite, set_flag};
use agent_watch_core::wire::{AgentSource, HookIngressRequest, SessionClientKind, control};
use agent_watch_core::{
    Moment, ResourceReport, SessionOrdering, SessionSnapshot, SessionStateEngine,
};
use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};
use agent_watch_windows::channel::{
    ListenError, Received, Server, channel_endpoint, support_folder,
};
use agent_watch_windows::event_log_file::EventLogFile;
use agent_watch_windows::run_ending::{RunEnding, end_run};
use agent_watch_windows::theme_files;
use agent_watch_windows::transcript_files::TranscriptRoots;
use agent_watch_windows::{clock_text, home_folder, local_time_of_day};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, VecModel};

use settings::Settings;
use ui::{
    AgentChoice, Badge, Band, Beacon, Card, Cell as UiCell, EventLogWindow, MenuLine, PlacedRow,
    ProjectsWindow, Row, SettingsWindow, Tooling, ToolingAction, ToolingRow, ToolingSection, Tray,
    Widget,
};

/// A debug build listens on the channel of `AGENT_WATCH_SUPPORT_DIR`, as the sender does, so it
/// runs beside an installed copy.
const DEBUG: bool = cfg!(debug_assertions);

thread_local! {
    /// Set while the widget is constructed: the attribute hook is global, and it runs when the
    /// component creates its window adapter, not when the window is shown.
    static CREATING_WIDGET: Cell<bool> = const { Cell::new(false) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// What the settings window says about the settings file: where a file that did not read
    /// was moved this run, or nothing.
    static SETTINGS_NOTE: RefCell<String> = const { RefCell::new(String::new()) };
}

struct App {
    engine: SessionStateEngine,
    ordering: SessionOrdering,
    /// The settings file and the theme in use, read at the start and again after each write of
    /// the settings window.
    settings: Settings,
    /// The support folder, which holds the settings file; `None` when there is no home.
    support: Option<std::path::PathBuf>,
    /// The settings window, made when it is first asked for, and its page and history, which
    /// outlive its closing.
    settings_window: Option<SettingsWindow>,
    history: SettingsHistory,
    /// The Rows page's list: every part in the order a person arranged them, the ones switched
    /// off included. Kept here and not in the file, as Swift's `SettingsModel` keeps it: the row
    /// keeps no place for a part it does not show.
    listed_parts: Vec<RowPart>,
    widget: Widget,
    /// The widget's rows, changed in place (`src/live_rows.rs`).
    rows: live_rows::LiveRows,
    /// How high the widget's window was when it was last kept on its screen.
    kept_height: Option<f64>,
    tray: Tray,
    /// Ticks once a second while a row shows a time; stopped when there is none.
    clock: Timer,
    styled: bool,
    style_tries: u8,
    /// Asked for by the icon's menu or a second copy: the widget then stays when it has no
    /// rows, saying so, as the widget on macOS does once it is shown.
    revealed: bool,
    /// The agents' processes, watched for their end by session.
    exits: ExitWatcher,
    /// The search for live agents the app has not heard from (`src/discovery.rs`).
    discovery: discovery::Discovery,
    /// The sessions and pairings kept for the next launch (`src/memory.rs`).
    memory: memory::Memory,
    /// The silence after which a session nobody watches says "no signal" (`silence`).
    disconnect_after: Duration,
    /// The sessions of the rows on the screen, in their order: what a click's index names.
    ids: Vec<String>,
    /// The sessions of the menu's lines, in their order; a closed session has none.
    menu_ids: Vec<String>,
    /// Hidden from the icon's menu or the settings window: the widget stays away, rows or not,
    /// until it is shown again, as `showsWidget` off on macOS, which it writes.
    hidden: bool,
    /// The cells the icon was last painted from, so it is painted only when they change.
    painted: Option<(Vec<IconCell>, bool)>,
    /// Each working session's transcript, read on the core's schedule.
    transcripts: transcripts::Transcripts,
    /// Claude Code's record of each session that waits for a person (`src/records.rs`).
    records: records::Records,
    /// What the agents use, read every five seconds while watching is on and a row is open.
    resources: resources::Resources,
    /// When Claude's limits are read and asked for; what is known of them is the engine's.
    usage: usage::UsageFeed,
    /// The agents' logos, read once per background and size.
    agent_icons: agent_icons::AgentIcons,
    /// The card under a hovered row, and the row the pointer is on: -1 for none.
    card: card::HoverCard,
    /// The chats waiting for a reply, which the beacon counts and the projects window lists.
    waiting: WaitingChats,
    /// The waiting beacon's windows.
    beacons: beacon::Beacons,
    /// The Projects & Recent window, made when it is first asked for, and what it shows.
    projects_window: Option<ProjectsWindow>,
    projects: projects::Projects,
    hover: i32,
    /// The rows on screen while the pointer is over the widget, which keep their places
    /// meanwhile; none while it is away.
    held: Option<Vec<String>>,
    /// The Order page's made-up list, ordered on its own, never by the app's engine; the order
    /// and blocks it was started for; and the timer that plays it.
    order_demo: OrderDemo,
    demo_ordering: SessionOrdering,
    demo_for: (SessionOrder, Vec<SessionBlock>),
    demo_timer: Timer,
    /// Why the last change to the theme from the settings window was not made, or nothing.
    theme_problem: String,
    /// The theme the settings window asks about deleting, while it asks.
    deleting: Option<String>,
    /// The theme's slider a hand holds, on the Waiting Beacon or Timing page, and where: the page
    /// keeps it there through the clock's refresh until it is let go.
    held_number: Option<theme_editor::HeldNumber>,
    /// Which of the theme's looks the Edit Theme page changes: both until a person picks one, for
    /// as long as the app runs, as Swift's `SettingsModel` keeps it.
    theme_scope: ThemeScope,
    /// The question over the rows, while it is open.
    question: Option<Question>,
    /// The widget's shortcut and the General page's recorder.
    shortcuts: shortcut::Shortcuts,
    /// The event log and its file; `None` without a support folder, when nothing is logged.
    event_log: Option<EventLogFile>,
    /// The event log's window, made when the Diagnostics page first asks for it.
    event_window: Option<EventLogWindow>,
    /// The running version, or nothing in a copy Velopack did not install (`update.rs`).
    version: Option<String>,
    /// The Tooling page's reading, its guide and the heard file (`src/tooling.rs`).
    tooling: tooling::Tooling,
    /// The Git Protection page's state (`src/git_protection.rs`).
    git_protection: git_protection::GitPage,
    /// The Working Copies page's state (`src/working_copies.rs`).
    working_copies: working_copies::WorkingCopiesPage,
}

/// The question about ending an agent, while it is open over the rows.
struct Question {
    /// The session whose agent it asks to end.
    session_id: String,
    /// Whether the widget was hidden from the icon's menu when the question showed it: it hides
    /// again when the question closes.
    was_hidden: bool,
}

/// A click on the row at `index`, as the row stood when it was drawn.
fn click_row(index: i32) {
    let session = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let id = app.ids.get(usize::try_from(index).ok()?)?;
        app.engine.snapshot(id).cloned()
    });
    if let Some(session) = session {
        let id = session.id().to_owned();
        click_session(&id, |clicker| clicker.click(&session));
    }
}

/// A click on the working `×` of the row at `index`, as the row stood when it was drawn: the core
/// forgets the session and remembers it was dismissed, so its `SessionEnd` arriving afterwards is
/// withheld rather than brought back as a closed row (`dismiss_session`); a session that speaks
/// again gets a row again. The markup offers the click only where the core said `Now`; asked
/// again here, so a row that has spoken since is not taken. The transcript watcher and the card
/// follow the rows on the refresh below.
fn dismiss_row(index: i32) {
    let removed = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let id = app.ids.get(usize::try_from(index).ok()?)?.clone();
        if presence::dismissal(app.engine.snapshot(&id)?, now()) != RowDismissal::Now {
            return None;
        }
        let removed = app.engine.dismiss_session(&id)?;
        background::unwatch(&app.exits, &id);
        Some(removed)
    });
    refresh();
    if let Some(removed) = removed {
        log_event(&supervisor_log::removed_note(&removed));
    }
}

/// A click on the menu's line at `index`, answered from the session as it is now: the core's
/// `menu_click` says so when it has gone or closed since the menu opened.
fn click_menu_line(index: i32) {
    let session = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let id = app.menu_ids.get(usize::try_from(index).ok()?)?;
        Some((id.clone(), app.engine.snapshot(id).cloned()))
    });
    if let Some((id, session)) = session {
        click_session(&id, |clicker| {
            session_reach::menu_click(session.as_ref(), clicker)
        });
    }
}

/// Every folder Claude Code keeps its files in: the default one, then those a person listed,
/// asked on every use, so a folder added in Tooling counts from the next one.
fn claude_folders(app: &App) -> Vec<PathBuf> {
    app.tooling
        .folders(app.settings.values())
        .folders(AgentSource::Claude)
        .cloned()
        .collect()
}

fn claude_folders_now() -> Vec<PathBuf> {
    APP.with(|app| app.borrow().as_ref().map(claude_folders))
        .unwrap_or_default()
}

/// Where the agents' transcripts lie, in the default folders and in the listed ones.
fn transcript_roots(
    tooling: &tooling::Tooling,
    values: &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
) -> TranscriptRoots {
    let folders = tooling.folders(values);
    TranscriptRoots::in_folders(
        folders.folders(AgentSource::Claude),
        folders.folders(AgentSource::Codex),
    )
}

/// Runs a click through the core with no borrow of the app held while a window is raised:
/// Windows may send this thread's windows messages meanwhile. When the core answers with its
/// question about ending an agent, the widget puts it over the rows, shown even if it was hidden:
/// a line of the icon's menu asks there too.
fn click_session(
    session_id: &str,
    click: impl FnOnce(&mut click::Clicker<fn(&str) -> Option<SessionSnapshot>>) -> SessionClick,
) -> SessionClick {
    fn mark(session_id: &str) -> Option<SessionSnapshot> {
        APP.with(|app| {
            app.borrow_mut()
                .as_mut()?
                .engine
                .mark_terminal_closed(session_id)
        })
    }
    let mut clicker = click::Clicker::new(
        mark as fn(&str) -> Option<SessionSnapshot>,
        claude_folders_now(),
    );
    let click = click(&mut clicker);
    let asks = matches!(click, SessionClick::AsksToEndAgent(_));
    for note in &clicker.notes {
        log_event(note);
    }
    if asks {
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                ask(app, session_id);
            }
        });
    }
    refresh();
    click
}

/// Puts the question about ending `session_id`'s agent over the rows, in the core's words.
fn ask(app: &mut App, session_id: &str) {
    let Some(session) = app.engine.snapshot(session_id) else {
        return;
    };
    let reason = EndAgentReason::of(session);
    let name = session_reach::end_agent_name(session);
    app.widget
        .set_question_heading(end_agent_question::heading(reason).into());
    app.widget
        .set_question_text(end_agent_question::explanation(name, reason).into());
    app.widget
        .set_question_short(end_agent_question::short_question(reason).into());
    app.widget.set_asking(true);
    let was_hidden = app
        .question
        .as_ref()
        .map_or(app.hidden, |question| question.was_hidden);
    app.question = Some(Question {
        session_id: session_id.to_owned(),
        was_hidden,
    });
    app.hidden = false;
    app.card.hide();
}

/// Closes the question, if one is open, and answers which session it asked about.
fn close_question(app: &mut App) -> Option<String> {
    let question = app.question.take()?;
    app.widget.set_asking(false);
    if question.was_hidden {
        app.hidden = true;
    }
    Some(question.session_id)
}

/// The answer to the question: only the first counts. A yes asks everything again (`end_agent`)
/// and ends the run's process if that still holds (ADR-0051); the row then goes when its session
/// closes, and not before.
fn answered(yes: bool) {
    let asked = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let session_id = close_question(app)?;
        let session = app.engine.snapshot(&session_id).cloned();
        Some((session_id, session))
    });
    let Some((session_id, session)) = asked else {
        return;
    };
    if yes {
        fn mark(_session_id: &str) -> Option<SessionSnapshot> {
            None
        }
        let mut clicker = click::Clicker::new(
            mark as fn(&str) -> Option<SessionSnapshot>,
            claude_folders_now(),
        );
        let ending = session_reach::end_agent(&session_id, session.as_ref(), &mut clicker);
        for note in &clicker.notes {
            log_event(note);
        }
        let sent = match (ending, &session) {
            (Some(AgentEnding::Terminate { process_id }), Some(session)) => {
                let ended = end_run(process_id, session.last_observed_at) == RunEnding::Ended;
                // Swift's two lines, without its signal: Windows has none to send.
                let outcome = if ended { "ended" } else { "could not end" };
                let name = supervisor_log::label(session);
                log_event(&format!("{name} · {outcome} the run ({process_id})"));
                ended
            }
            // A lost terminal's device and a tab's hang-up have no form on Windows.
            _ => false,
        };
        if sent {
            APP.with(|app| {
                if let Some(app) = app.borrow_mut().as_mut() {
                    app.engine.remove_when_closed(&session_id);
                }
            });
        }
    }
    refresh();
}

/// Shows the widget, with no rows too: Swift's `revealExistingInstance`.
fn reveal() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.hidden = false;
            app.revealed = true;
        }
    });
    write_settings(&[set_flag(
        agent_watch_core::widget_settings::key::SHOWS_WIDGET,
        true,
    )]);
    // A person asking what is going on: the moment an agent never heard from is worth finding.
    discovery::search();
}

/// The menu's widget line: hides a widget on the screen, and shows one that is not.
fn toggle_widget() {
    let shown = APP.with(|app| {
        app.borrow()
            .as_ref()
            .is_some_and(|app| app.widget.window().is_visible())
    });
    if shown { hide_widget() } else { reveal() }
}

/// Hides the widget until it is shown again, and writes `showsWidget` off.
fn hide_widget() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.hidden = true;
            app.revealed = false;
        }
    });
    write_settings(&[set_flag(
        agent_watch_core::widget_settings::key::SHOWS_WIDGET,
        false,
    )]);
}

/// Puts `writes` into the settings file, reads it again and lets the app follow: the locks, the
/// transcript reading, and through `refresh` the rows, the retention and the settings window. A
/// write the disk refused changes nothing, and the window shows the file as it is.
/// The Your Themes page: a theme added under a free name and put in use, as Swift's `ThemeStore`
/// does; a delete asked first, then the file handed to the Recycle Bin; the folder opened in
/// Explorer. Appearance's `Import…`, `Export…` and `New Theme` come here too.
fn wire_themes_page(window: &SettingsWindow) {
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
fn import_theme_file() {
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
fn export_kept_theme(index: i32) {
    let theme = APP.with(|app| {
        let app = app.borrow();
        settings_window::kept_theme(&app.as_ref()?.settings, index).cloned()
    });
    if let Some(theme) = theme {
        export_theme_file(theme);
    }
}

/// Appearance's `Export…`: the theme in use, the built-in one included, as Swift's.
fn export_theme_in_use() {
    let theme = APP.with(|app| Some(app.borrow().as_ref()?.settings.theme.clone()));
    if let Some(theme) = theme {
        export_theme_file(theme);
    }
}

/// A theme written where Windows' Save dialog says.
fn export_theme_file(theme: Theme) {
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
const IMPORT_TITLE: &str = "Choose a theme file to add to Agent Watch.";

/// The settings window's number, for a dialog to belong to it.
fn settings_owner() -> Option<isize> {
    APP.with(|app| {
        let app = app.borrow();
        system::window_number(app.as_ref()?.settings_window.as_ref()?.window())
    })
}

/// The question put away; the theme it asked about, when it still asked.
fn end_question() -> Option<String> {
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
fn wire_beacon_page(window: &SettingsWindow) {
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
fn hold_number(held: Option<theme_editor::HeldNumber>) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.held_number = held;
        }
    });
}

/// Which of the theme's looks the Edit Theme page changes from now on.
fn set_theme_scope(scope: ThemeScope) {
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
fn change_theme(change: impl Fn(&mut Theme)) {
    act_on_themes(|themes, shelf, values| theme_files::edit_theme(themes, shelf, values, change));
}

/// A theme of the Your Themes list, by its place there, acted on from the folder as it is now:
/// nothing when the list has changed under the hand.
fn act_on_kept_theme(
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
fn act_on_themes(
    act: impl FnOnce(
        &std::path::Path,
        &ThemeShelf,
        &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
    ) -> theme_files::Edited,
) {
    let Some(folder) = APP.with(|app| app.borrow().as_ref().and_then(|app| app.support.clone()))
    else {
        return;
    };
    // The theme in use is named in the settings file: a file that does not read is moved aside
    // first, as a write of the settings would, so the change starts from what a new file says.
    let file = folder.join("settings.json");
    let kept = agent_watch_windows::settings_file::keep_aside_if_unreadable(&file);
    let (problem, writes) = if let Ok(kept) = kept {
        note_kept(kept.as_deref());
        let (values, shelf) = Settings::read(&folder);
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

/// `writes` put into the settings file `file`. A failed write leaves the app as it is: the next
/// one tries again. A file that did not read and was moved aside is said in the settings window.
fn save_settings(file: &std::path::Path, writes: &[SettingWrite]) {
    if let Ok(kept) = agent_watch_windows::settings_file::save(file, writes) {
        note_kept(kept.as_deref());
    }
}

/// Keeps where a settings file that did not read was moved, for the settings window to say.
fn note_kept(kept: Option<&std::path::Path>) {
    let Some(name) = kept.and_then(std::path::Path::file_name) else {
        return;
    };
    let name = name.to_string_lossy();
    let text = settings_window::kept_aside_text(&name);
    SETTINGS_NOTE.with(|note| *note.borrow_mut() = text);
    // Said once the app is free: a write runs with the app borrowed, or before it is made.
    let line = format!("Settings · the settings file could not be read; kept as {name}");
    Timer::single_shot(Duration::ZERO, move || log_event(&line));
}

/// Fills in the settings file's missing keys, before anything reads it: Swift's `seed` at every
/// launch, which is what makes the file name everything the app is going to do.
fn seed_settings(folder: &std::path::Path) {
    let defaults = settings::default_values(DEBUG);
    if let Ok(kept) =
        agent_watch_windows::settings_file::seed(&folder.join("settings.json"), &defaults)
    {
        note_kept(kept.as_deref());
    }
}

/// Holds the settings' combination and writes down what came of it, when that changed: a
/// combination that does not work is otherwise told only on the General page.
fn apply_shortcut(app: &mut App) {
    if app.shortcuts.apply(app.settings.toggle_shortcut) {
        let line = app.shortcuts.log_line();
        Timer::single_shot(Duration::ZERO, move || log_event(&line));
    }
}

/// The updater, with the version it found and the checks the settings ask of it.
fn start_updates() {
    let version = update::start();
    let checks = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        app.version = version;
        Some(app.settings.checks_for_updates(app.version.is_none()))
    });
    update::schedule(checks.unwrap_or(false));
}

/// `writes` put into the settings file, when there are any, and the app read again from the
/// support folder: the settings file and the themes.
fn write_settings(writes: &[SettingWrite]) {
    let steps = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let folder = app.support.clone()?;
        if !writes.is_empty() {
            save_settings(&folder.join("settings.json"), writes);
        }
        let settings = Settings::load(&folder);
        app.widget.set_locks_size(settings.locks_size);
        app.widget.set_locks_position(settings.locks_position);
        let poll = settings.transcript_poll;
        let poll_changed = poll != app.settings.transcript_poll;
        let resized = settings.style() != app.settings.style();
        let updates_changed = settings.checks_for_updates(app.version.is_none())
            != app.settings.checks_for_updates(app.version.is_none());
        app.settings = settings;
        apply_shortcut(app);
        if updates_changed {
            update::schedule(app.settings.checks_for_updates(app.version.is_none()));
        }
        // A new size is drawn at once, rows, floor and all, as Swift's `setScale` does: a hand-
        // chosen size under the new floor is drawn at the floor and kept in the file as chosen.
        if resized {
            fit_size(&app.widget, &app.settings);
        }
        let watching = app
            .resources
            .set_enabled(app.settings.watches_resources(), now());
        let mut reading = Vec::new();
        if poll_changed {
            reading.extend(app.transcripts.set_poll(poll, now()));
        }
        let roots = transcript_roots(&app.tooling, app.settings.values());
        reading.extend(app.transcripts.set_roots(roots, now()));
        Some((reading, watching))
    });
    refresh();
    if let Some((reading, watching)) = steps {
        run_transcript_steps(reading);
        run_resource_steps(watching);
    }
}

/// The text the settings file holds under `key`.
fn setting_text(key: &str) -> Option<String> {
    APP.with(|app| {
        let app = app.borrow();
        let values = app.as_ref()?.settings.values();
        agent_watch_core::settings_file::string(values, key).map(str::to_owned)
    })
}

/// The settings window's made-up rows, which follow the template and the theme as the widget
/// does: the Widget page's two samples and the Order page's list.
fn fill_samples(app: &mut App, look: &Look, colours: &TextColours, dark: bool, pixels: u32) {
    let Some(window) = &app.settings_window else {
        return;
    };
    let samples = rows::sample_rows(&app.settings, look, colours);
    window.set_sample_rows(row_model(&samples, &mut app.agent_icons, dark, pixels));
    let phases = rows::phase_rows(&app.settings, look, colours);
    window.set_phase_rows(row_model(&phases, &mut app.agent_icons, dark, pixels));
    window.set_sample_surface(app.widget.get_surface());
    window.set_sample_secondary(app.widget.get_secondary());
    let edited = theme_editor::Edited {
        scope: app.theme_scope,
        dark_on_screen: dark,
    };
    theme_editor::panel_samples(window, &app.settings, edited, |look, colours| {
        let rows = rows::phase_rows(&app.settings, look, colours);
        row_model(&rows, &mut app.agent_icons, edited.dark(), pixels)
    });
    fill_order_demo(app, look, colours, dark, pixels);
}

/// The Order page's made-up list as it now stands, each row at its place so that a move slides;
/// started over when the order or the blocks changed, and played while the page is in sight.
fn fill_order_demo(app: &mut App, look: &Look, colours: &TextColours, dark: bool, pixels: u32) {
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
fn advance_demo() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            let step = app.settings.theme.timing.widget.order_example_step;
            app.order_demo
                .advance(Duration::from_secs_f64(step.max(0.5)));
        }
    });
    refresh();
}

/// How often, and how long apart, the widget's window is looked for to be given its style.
const STYLE_TRIES: u8 = 20;
const STYLE_PAUSE: Duration = Duration::from_millis(50);

/// The widget on the screen or off it, as `shows` says.
fn show_widget(app: &mut App, shows: bool) {
    if !shows {
        let _ = app.widget.hide();
        // A widget hidden under the pointer hears no leave: let its rows go now.
        app.held = None;
        app.hover = -1;
        return;
    }
    if !app.widget.window().is_visible() {
        let _ = app.widget.show();
    }
    if !app.styled {
        app.styled = system::never_activate(app.widget.window());
        // Windows makes the window on a later turn of the event loop than its first show, and with
        // no session nothing else would come back here.
        if !app.styled && app.style_tries < STYLE_TRIES {
            app.style_tries += 1;
            Timer::single_shot(STYLE_PAUSE, refresh);
        }
    }
}

/// The settings window, when it has been made, as the app now is.
fn fill_settings_window(app: &mut App) {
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
fn open_settings() {
    let made = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        if app.settings_window.is_none() {
            let window = SettingsWindow::new().ok()?;
            settings_window::label(&window);
            wire_settings(&window);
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

fn wire_settings(window: &SettingsWindow) {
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
fn wire_shortcut(window: &SettingsWindow) {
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
fn record_key(pressed: agent_watch_windows::global_shortcut::Shortcut) {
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

fn with_shortcuts(change: impl FnOnce(&mut shortcut::Shortcuts)) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            change(&mut app.shortcuts);
        }
    });
}

/// Writes what `write` makes of the settings as the app now holds them; with nothing to write,
/// the window is filled again, so a switch that wrote nothing goes back.
fn write_from_settings(write: impl FnOnce(&Settings) -> Option<SettingWrite>) {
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
fn wire_rows_page(window: &SettingsWindow) {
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
fn edit_rows(edit: settings_window::RowsEdit) {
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
fn walk(step: impl FnOnce(&mut SettingsHistory)) {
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
fn page_opened(page: agent_watch_core::settings_pages::SettingsPage) {
    use agent_watch_core::settings_pages::SettingsPage;
    match page {
        SettingsPage::Tooling => tooling_page_opened(),
        SettingsPage::GitProtection => git_protection::opened(),
        SettingsPage::WorktreeDisk => working_copies::opened(),
        _ => {}
    }
}

/// The Tooling page came on screen: the disk read again, and the guide started when nothing is
/// connected.
fn tooling_page_opened() {
    with_tooling(tooling::Tooling::page_opened);
}

/// A change to the Tooling page's state, then the page drawn again from it.
fn with_tooling(
    change: impl FnOnce(
        &mut tooling::Tooling,
        &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
    ),
) {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        let values = app.settings.values().clone();
        change(&mut app.tooling, &values);
        fill_tooling(app);
    });
}

/// A press of the Tooling page that writes, its lines into the event log and a setting it
/// changes into the file; then the disk read again, since every row can change with any press.
fn tooling_press(press: &agent_watch_core::tooling_page::Press) {
    use agent_watch_core::tooling_page::Press;
    if let Press::AddFolder(source) = press {
        add_agent_folder(*source);
        return;
    }
    let outcome = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let values = app.settings.values().clone();
        Some(app.tooling.press(press, &values))
    });
    let Some((lines, write)) = outcome else {
        return;
    };
    for line in &lines {
        log_event(line);
    }
    if let Some(write) = write {
        write_settings(&[write]);
    }
    with_tooling(tooling::Tooling::reread);
}

/// `Add Folder…`: Windows' folder browser on a thread of its own, as a theme's import, and the
/// chosen folder listed.
fn add_agent_folder(source: AgentSource) {
    let owner = settings_owner();
    std::thread::spawn(move || {
        let title = format!("Choose a folder {} is started with", source.shown_name());
        let Some(chosen) = agent_watch_windows::choose_folder(owner.unwrap_or(0), &title) else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            let outcome = APP.with(|app| {
                let app = app.borrow();
                let app = app.as_ref()?;
                Some(
                    app.tooling
                        .add_folder(source, &chosen, app.settings.values()),
                )
            });
            let Some((line, write)) = outcome else {
                return;
            };
            log_event(&line);
            if let Some(write) = write {
                write_settings(&[write]);
            }
            with_tooling(tooling::Tooling::reread);
        });
    });
}

/// The agent of `--connect claude` or `--connect codex`.
fn connect_argument() -> Option<AgentSource> {
    let arguments: Vec<String> = std::env::args().collect();
    let at = arguments
        .iter()
        .position(|argument| argument == "--connect")?;
    let name = arguments.get(at + 1)?;
    AgentSource::ALL
        .into_iter()
        .find(|source| source.log_name().eq_ignore_ascii_case(name))
}

/// A debug copy started with `--connect <agent>` installs that agent's hooks into its home with
/// the Tooling page's own press, and leaves: how `check.ps1` gives its scratch home an agent
/// that can report, as a person has one after the guide. Answers the exit code.
fn connect_and_leave(source: AgentSource) -> i32 {
    let support = support_folder(DEBUG);
    let values = support
        .as_deref()
        .map(|folder| Settings::read(folder).0)
        .unwrap_or_default();
    let mut tooling = tooling::Tooling::new(home_folder(DEBUG), support.as_deref());
    let (lines, _) = tooling.press(
        &agent_watch_core::tooling_page::Press::InstallHooks(source),
        &values,
    );
    for line in &lines {
        println!("{line}");
    }
    i32::from(tooling.last_error().is_some())
}

/// The uninstaller's last call into the app (Velopack's `--veloapp-uninstall`): the
/// `agentwatch://` links and the start at login go, and so do Agent Watch's hooks and Git
/// protection's hook, with Codex's rule, out of every folder of both agents, since the programs
/// they name are about to go.
fn leave_on_uninstall() {
    links::unregister();
    if let Ok(executable) = std::env::current_exe() {
        login::forget(login::Keys::for_build(DEBUG), &executable);
    }
    let home = home_folder(DEBUG);
    let support = support_folder(DEBUG);
    let values = support
        .as_deref()
        .map(|folder| Settings::read(folder).0)
        .unwrap_or_default();
    let tooling = tooling::Tooling::new(home, support.as_deref());
    tooling.remove_everything(&values);
    git_protection::take_out_every_hook(tooling.agent_profiles(&values));
}

fn wire_tooling_page(window: &SettingsWindow) {
    let page = window.global::<Tooling>();
    page.on_pressed(|index| {
        let press = TOOLING_PRESSES.with(|presses| {
            usize::try_from(index)
                .ok()
                .and_then(|index| presses.borrow().get(index).cloned())
        });
        if let Some(press) = press {
            tooling_press(&press);
        }
    });
    page.on_start_setup(|| with_tooling(|tooling, _| tooling.start_setup()));
    page.on_choose(|index| {
        with_tooling(|tooling, _| tooling.choose(usize::try_from(index).unwrap_or(usize::MAX)));
    });
    page.on_back(|| with_tooling(|tooling, _| tooling.back()));
    page.on_finish(|| with_tooling(|tooling, _| tooling.finish()));
    page.on_continue_on(|| with_tooling(|tooling, _| tooling.continue_on()));
    page.on_connect(|| {
        let press = APP.with(|app| app.borrow().as_ref()?.tooling.connect_press());
        if let Some(press) = press {
            tooling_press(&press);
        }
    });
}

thread_local! {
    /// The presses of the Tooling page as last drawn, by the index each button carries.
    static TOOLING_PRESSES: RefCell<Vec<agent_watch_core::tooling_page::Press>> =
        const { RefCell::new(Vec::new()) };
}

/// The Tooling page drawn from the reading in hand. Only after a change, never on the clock: a
/// list made again under a press would lose the press.
fn fill_tooling(app: &mut App) {
    let Some(window) = &app.settings_window else {
        return;
    };
    let shortcut = app
        .shortcuts
        .active()
        .map(virtual_key_shortcut::VirtualKeyShortcut::displayed);
    let drawing = app.tooling.drawing(shortcut.as_deref());
    let page = window.global::<Tooling>();
    let mut index = 0;
    let sections: Vec<ToolingSection> = drawing
        .sections
        .iter()
        .enumerate()
        .map(|(position, section)| ToolingSection {
            title: section.title.as_str().into(),
            hint: AgentSource::ALL
                .get(position)
                .map_or("", |source| app.tooling.installation_hint(*source))
                .into(),
            rows: std::rc::Rc::new(slint::VecModel::from(
                section
                    .rows
                    .iter()
                    .map(|row| tooling_row(row, &mut index))
                    .collect::<Vec<_>>(),
            ))
            .into(),
        })
        .collect();
    TOOLING_PRESSES.with(|presses| *presses.borrow_mut() = drawing.presses);
    page.set_sections(std::rc::Rc::new(slint::VecModel::from(sections)).into());
    page.set_error(app.tooling.last_error().unwrap_or_default().into());
    page.set_setup_title(tooling::SETUP_TITLE.into());
    page.set_setup_button(tooling::SETUP_BUTTON.into());
    page.set_setup_footnote(tooling::SETUP_FOOTNOTE.into());
    page.set_guiding(drawing.guide.is_some());
    let Some(guide) = drawing.guide else {
        return;
    };
    let dark = app.settings.is_dark(system::taskbar_is_dark());
    let pixels = agent_icons::pixels(window.window().scale_factor(), 28.0);
    page.set_guide_heading(tooling::GUIDE_HEADING.into());
    page.set_guide_title(tooling::GUIDE_TITLE.into());
    page.set_guide_text(tooling::GUIDE_TEXT.into());
    page.set_step_titles(strings_model(tooling::STEP_TITLES.iter().copied()));
    page.set_step(guide.step);
    let choices: Vec<AgentChoice> = guide
        .choices
        .iter()
        .map(|choice| AgentChoice {
            name: choice.source.shown_name().into(),
            logo: app.agent_icons.image(choice.source, dark, pixels),
            installed: choice.installed.into(),
            path: choice.path.as_str().into(),
            connection: choice.connection.into(),
            button: choice.button.as_str().into(),
        })
        .collect();
    page.set_choices(std::rc::Rc::new(slint::VecModel::from(choices)).into());
    page.set_step_heading(guide.heading.as_str().into());
    page.set_step_lines(strings_model(guide.lines.iter().map(String::as_str)));
    page.set_step_detail(guide.detail.as_str().into());
    page.set_step_button(guide.button.as_str().into());
    let notes: Vec<ToolingRow> = guide
        .notes
        .iter()
        .map(|(heading, text)| ToolingRow {
            title: heading.as_str().into(),
            state: text.as_str().into(),
            ..ToolingRow::default()
        })
        .collect();
    page.set_step_notes(std::rc::Rc::new(slint::VecModel::from(notes)).into());
    page.set_back_text(tooling::BACK.into());
    page.set_finish_text(guide.finish.into());
    page.set_continue_text(tooling::CONTINUE.into());
    page.set_can_continue(guide.can_continue);
}

fn tooling_row(row: &agent_watch_core::tooling_page::Row, index: &mut i32) -> ToolingRow {
    let actions: Vec<ToolingAction> = row
        .actions
        .iter()
        .map(|action| {
            let made = ToolingAction {
                title: action.title.as_str().into(),
                enabled: action.is_enabled,
                hint: action.hint.as_deref().unwrap_or_default().into(),
                index: *index,
            };
            *index += 1;
            made
        })
        .collect();
    ToolingRow {
        title: row.title.as_str().into(),
        state: row.state.as_str().into(),
        details: strings_model(row.details.iter().map(String::as_str)),
        next_step: row.next_step.as_deref().unwrap_or_default().into(),
        actions: std::rc::Rc::new(slint::VecModel::from(actions)).into(),
    }
}

fn strings_model<'a>(lines: impl Iterator<Item = &'a str>) -> slint::ModelRc<slint::SharedString> {
    std::rc::Rc::new(slint::VecModel::from(
        lines.map(slint::SharedString::from).collect::<Vec<_>>(),
    ))
    .into()
}

/// `Reset Position`: the widget to the middle of the main screen's work area, where a lost
/// widget is easiest to find, as on macOS, and the place written down.
fn reset_position() {
    let at = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let window = app.widget.window();
        let size = window.size();
        let area = primary_area();
        let origin = centered_origin(
            Size::new(f64::from(size.width), f64::from(size.height)),
            Rect::new(area.left, area.top, area.width, area.height),
        );
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a place on screen in whole pixels"
        )]
        let at = (origin.x.round() as i32, origin.y.round() as i32);
        window.set_position(slint::PhysicalPosition::new(at.0, at.1));
        Some((at, app.support.clone()))
    });
    if let Some((at, Some(folder))) = at {
        save_place(Some(&folder.join("settings.json")), at);
        write_settings(&[]);
    }
}

/// Writes where a drag left the widget into the settings file.
fn keep_dragged_place(widget: &Widget, settings_file: Option<std::path::PathBuf>) {
    let moved = widget.as_weak();
    widget.on_drag_ended(move || {
        if let Some(widget) = moved.upgrade() {
            // Once more where the pointer let go: the last move may never have been told.
            follow_pointer(widget.window());
            DRAG.with(|drag| drag.set(None));
            let at = widget.window().position();
            save_place(settings_file.as_deref(), (at.x, at.y));
            // The app knows the place too: a widget hidden now is kept on the screen from there.
            write_settings(&[]);
        }
    });
}

/// The settings' combination held from the start. A press arrives on the registrar's thread; the
/// widget lives on the event loop.
fn held_shortcut(settings: &Settings) -> shortcut::Shortcuts {
    let mut shortcuts = shortcut::Shortcuts::new(|| {
        let _ = slint::invoke_from_event_loop(toggle_widget);
    });
    shortcuts.apply(settings.toggle_shortcut);
    shortcuts
}

fn main() -> Result<(), slint::PlatformError> {
    update::run_installer_hooks(links::register, leave_on_uninstall);
    if DEBUG && let Some(source) = connect_argument() {
        std::process::exit(connect_and_leave(source));
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(window_attributes)
        .select()?;

    let listening = match listen() {
        Listening::Leave => return Ok(()),
        Listening::Started(server) => Some(server),
        Listening::Unavailable => None,
    };
    let widget = make_widget()?;
    let card_window = make_card()?;

    // Read at the start, and again after each write of the settings window.
    if let Some(folder) = support_folder(DEBUG) {
        seed_settings(&folder);
    }
    let settings =
        support_folder(DEBUG).map_or_else(Settings::standard, |folder| Settings::load(&folder));
    let settings_file = support_folder(DEBUG).map(|folder| folder.join("settings.json"));
    let opened_at = size_widget(&widget, &settings, settings_file.clone());
    // Swift's first placement too: the file then says where the widget is rather than leaving it
    // to an absence only the source explains. Only the copy holding the channel gets this far.
    if settings.saved_place().is_none() {
        save_place(settings_file.as_deref(), opened_at);
    }
    keep_dragged_place(&widget, settings_file);

    let tray = make_tray()?;
    let shortcuts = held_shortcut(&settings);
    let shortcut_line = shortcuts.log_line();

    // The agents' folders in the account's home, or a debug build's `AGENT_WATCH_HOME_DIR`, and
    // those a person listed.
    let tooling = tooling::Tooling::new(home_folder(DEBUG), support_folder(DEBUG).as_deref());
    let transcripts = transcripts::Transcripts::new(
        settings.transcript_poll,
        home_folder(DEBUG).map(|_| transcript_roots(&tooling, settings.values())),
    );
    let watches_resources = settings.watches_resources();
    APP.with(|app| {
        *app.borrow_mut() = Some(App {
            engine: SessionStateEngine::new(),
            ordering: SessionOrdering::new(),
            hidden: !settings.shows_widget,
            listed_parts: listed_parts(&settings.layout),
            settings,
            support: support_folder(DEBUG),
            settings_window: None,
            history: SettingsHistory::new(),
            rows: live_rows::LiveRows::new(&widget),
            kept_height: None,
            widget,
            tray,
            clock: Timer::default(),
            styled: false,
            style_tries: 0,
            revealed: false,
            // Each end is told on a thread of the system's pool and handed to the event loop,
            // where the engine lives.
            exits: ExitWatcher::new(|session_id| {
                let session_id = session_id.to_owned();
                let _ = slint::invoke_from_event_loop(move || agent_exited(&session_id));
            }),
            discovery: discovery::Discovery::default(),
            memory: memory::Memory::open(support_folder(DEBUG)),
            disconnect_after: silence::threshold(DEBUG),
            ids: Vec::new(),
            menu_ids: Vec::new(),
            painted: None,
            transcripts,
            records: records::Records::default(),
            resources: resources::Resources::new(watches_resources),
            usage: usage::UsageFeed::new(home_folder(DEBUG)),
            agent_icons: agent_icons::AgentIcons::default(),
            card: card::HoverCard::new(card_window),
            waiting: WaitingChats::default(),
            beacons: beacon::Beacons::default(),
            projects_window: None,
            projects: projects::Projects::default(),
            hover: -1,
            held: None,
            order_demo: OrderDemo::default(),
            demo_ordering: SessionOrdering::new(),
            // Nothing yet: the first fill starts the list for the settings' order.
            demo_for: (SessionOrder::Arrival, Vec::new()),
            demo_timer: Timer::default(),
            theme_problem: String::new(),
            deleting: None,
            held_number: None,
            theme_scope: ThemeScope::default(),
            question: None,
            shortcuts,
            event_log: support_folder(DEBUG).and_then(|folder| EventLogFile::open(&folder)),
            event_window: None,
            version: None,
            tooling,
            git_protection: git_protection::GitPage::new(support_folder(DEBUG).as_deref()),
            working_copies: working_copies::WorkingCopiesPage::default(),
        });
    });
    log_event(&shortcut_line);
    started(listening.is_some());
    let result = slint::run_event_loop_until_quit();
    drop(listening);
    result
}

/// The app made: what is read once, the updater, the log's first line and the first drawing.
fn started(listening: bool) {
    // Read once at the start: the empty widget's sentence needs it before the page is opened.
    with_tooling(tooling::Tooling::reread);
    start_updates();
    log_event(if listening {
        event_log::LISTENING
    } else {
        event_log::LISTENER_UNAVAILABLE
    });
    // Before the first drawing, which is also the first write of the memory: written first, it
    // would hold none of the sessions about to come back.
    restore_remembered_sessions();
    refresh();
    discovery::search();
    system::on_wake(|| {
        let _ = slint::invoke_from_event_loop(discovery::search);
    });
    // With no session open nothing else would draw the widget in the colours just chosen.
    system::on_colours_change(|| {
        let _ = slint::invoke_from_event_loop(refresh);
    });
    open_asked_window();
}

/// Opens the window the app's own arguments ask for: `--settings` in a debug build or a test build
/// of the installer, which is how `settings-check.ps1` and `update-check.ps1` reach it, since no
/// script presses the icon's menu; or the `agentwatch://` link somebody opened, which Windows gives
/// as an argument. Of several links the last one counts, as on macOS.
fn open_asked_window() {
    if (DEBUG || update::IS_TEST_BUILD) && std::env::args().any(|argument| argument == "--settings")
    {
        open_settings();
    }
    if let Some(page) = links::asked_page() {
        go_to(page);
    }
}

/// Opens the page an `agentwatch://` link names.
fn go_to(destination: WatchDestination) {
    match destination {
        WatchDestination::Projects => projects_window::show_projects(),
        WatchDestination::Waiting => projects_window::show_waiting(None),
        WatchDestination::Settings => open_settings(),
    }
}

/// Puts back the sessions the last launch knew about whose agent still runs, as Swift's
/// `restoreRememberedSessions`: each comes back with no phase but a remembered wait under check,
/// is watched for its end as a heard one is and paired with its process; the first drawing writes
/// the memory without the rest; and the transcripts are asked once how long ago each did
/// something and whether a remembered wait still holds. A wait no read was started for is
/// answered with nothing, so its row does not stay `no signal` for good.
fn restore_remembered_sessions() {
    let restored = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let remembered = app.memory.take_remembered();
        if remembered.is_empty() {
            return None;
        }
        let alive: Vec<SessionSnapshot> = remembered
            .iter()
            .filter(|session| memory::Memory::is_host_alive(session))
            .cloned()
            .collect();
        let restored = app.engine.restore(&alive);
        for row in &restored {
            app.watch_agent(row);
            app.memory.remember_process(row);
            // A terminal closed while the app was down is no viewer, whatever the file says.
            background::look_for_viewer(app, row, true);
        }
        Some((restored, remembered.len()))
    });
    let Some((restored, remembered)) = restored else {
        return;
    };
    refresh();
    let steps = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let waits = app.engine.remembered_waits_awaiting_evidence().clone();
        let (asked, steps) = app.transcripts.catch_up(&restored, &waits, now());
        for id in waits.keys().filter(|id| !asked.contains(*id)) {
            app.engine.confirm_remembered_wait(id, None);
        }
        Some(steps)
    });
    log_event(&format!(
        "restored {} of {remembered} session(s) from the last launch",
        restored.len()
    ));
    if let Some(steps) = steps {
        run_transcript_steps(steps);
    }
}

/// How the hook channel started.
enum Listening {
    /// Another copy holds it and was asked to show its widget, or the page of the link this one
    /// was started with (ADR-0047): this one leaves.
    Leave,
    Started(Server),
    /// No address, or the listener would not start: the app runs on without it and its event log
    /// says so, as Swift's does — monitoring is fail-open.
    Unavailable,
}

/// Said when the channel is taken and whoever has it does not answer: without a word the app
/// would seem not to start at all (ADR-0036, ADR-0047).
const NO_ANSWER: &str = "Agent Watch could not start: another copy of it is running and does not \
                         answer, or another program holds its channel.\n\nQuit the other copy in \
                         Task Manager, then open Agent Watch again. If there is none, restart the PC.";

/// The channel, first of all, so a second copy leaves before it has made a window or an icon.
/// The channel's thread hands each request to the event loop, which runs them once the app
/// exists; the engine lives there alone.
fn listen() -> Listening {
    let Some(name) = channel_endpoint(DEBUG) else {
        return Listening::Unavailable;
    };
    let server = Server::start(&name, |received| {
        if let Received::Message(bytes) = received {
            let _ = slint::invoke_from_event_loop(move || receive(&bytes));
        }
    });
    match server {
        Ok(server) => Listening::Started(server),
        Err(ListenError::NameTaken) => {
            let answered = if let Some(page) = links::asked_page() {
                system::give_foreground_away();
                agent_watch_sender::request_open_page(&name, page)
            } else {
                agent_watch_sender::request_reveal_existing_instance(&name)
            };
            if !answered {
                system::tell(NO_ANSWER);
            }
            Listening::Leave
        }
        Err(_) => Listening::Unavailable,
    }
}

/// The card's window, made as the widget's is.
fn make_card() -> Result<Card, slint::PlatformError> {
    CREATING_WIDGET.with(|creating| creating.set(true));
    let card = Card::new();
    CREATING_WIDGET.with(|creating| creating.set(false));
    card
}

/// The widget's window, never activated, with its drag and its click wired and placed in the
/// top right corner.
fn make_widget() -> Result<Widget, slint::PlatformError> {
    CREATING_WIDGET.with(|creating| creating.set(true));
    let widget = Widget::new();
    CREATING_WIDGET.with(|creating| creating.set(false));
    let widget = widget?;

    widget.on_edge_at(|x, y, width, height| {
        edges::number(edges::edge_at(
            f64::from(x),
            f64::from(y),
            f64::from(width),
            f64::from(height),
        ))
    });
    widget.on_bands_of(|edge, width, height| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a part of the window in logical pixels"
        )]
        let bands: Vec<Band> = edges::edge(edge)
            .map(|edge| edges::bands(edge, f64::from(width), f64::from(height)))
            .unwrap_or_default()
            .into_iter()
            .map(|band| Band {
                x: band.left as f32,
                y: band.top as f32,
                width: band.width as f32,
                height: band.height as f32,
            })
            .collect();
        ModelRc::new(VecModel::from(bands))
    });
    if !system::has_fluent_icons() {
        widget.set_icon_font("Segoe MDL2 Assets".into());
    }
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
    widget.on_row_clicked(click_row);
    widget.on_projects_clicked(projects_window::show_projects);
    widget.on_settings_clicked(open_settings);
    // The guide at its first step, wherever it was left, as Swift's `showSetupGuide`.
    widget.on_connect_clicked(|| {
        open_settings();
        walk(|history| history.go(agent_watch_core::settings_pages::SettingsPage::Tooling));
        with_tooling(|tooling, _| tooling.start_setup());
    });
    widget.on_row_dismissed(dismiss_row);
    widget.on_answered(answered);
    widget.on_hover_changed(hover_changed);
    widget.on_pointer_over(|over| {
        let changed = APP.with(|app| {
            let mut app = app.borrow_mut();
            let app = app.as_mut()?;
            let changed = app.held.is_some() != over;
            app.held = over.then(|| app.ids.clone());
            Some(changed)
        });
        // Let go, the rows go where the order puts them.
        if changed == Some(true) && !over {
            refresh();
        }
    });
    widget.on_lamp_trip(rows::lamp_trip);
    widget.on_badges_of(|rows, row, offset, view| badges_of(&rows, row, offset, view));
    Ok(widget)
}

/// The notification-area icon with its menu wired: quit, the widget's line, starting at login and
/// the sessions.
fn make_tray() -> Result<Tray, slint::PlatformError> {
    let tray = Tray::new()?;
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    tray.on_toggle_widget(toggle_widget);
    tray.on_open_projects(projects_window::show_projects);
    tray.on_open_settings(open_settings);
    // Starting at login is the registry's, read when the menu is built and after each change.
    if let Ok(executable) = std::env::current_exe() {
        let keys = login::Keys::for_build(DEBUG);
        tray.set_starts_at_login(login::starts_at_login(keys, &executable));
        let switched = tray.as_weak();
        tray.on_toggle_login(move || {
            let Some(tray) = switched.upgrade() else {
                return;
            };
            let wanted = tray.get_starts_at_login();
            tray.set_starts_at_login(login::set_starts_at_login(keys, &executable, wanted));
        });
    }
    tray.on_session_clicked(click_menu_line);
    tray.show()?;
    Ok(tray)
}

/// How a window of this app is made: the widget's, the card's and a beacon's never activated and
/// off the taskbar. Slint asks it when a component is built, not when its window is first shown.
fn window_attributes(
    attributes: winit::window::WindowAttributes,
) -> winit::window::WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    if !CREATING_WIDGET.with(Cell::get) {
        return attributes;
    }
    // `with_active(false)` covers only the first show; `system::never_activate` covers every
    // later one and every click.
    attributes.with_active(false).with_skip_taskbar(true)
}

/// A beacon's window, never activated: a click opens the list of waiting chats on its screen.
/// Built without the flag, it took the foreground from a full-screen window at its first show
/// (Measured on Windows 10.0.22621).
fn make_beacon() -> Option<Beacon> {
    CREATING_WIDGET.with(|creating| creating.set(true));
    let beacon = Beacon::new();
    CREATING_WIDGET.with(|creating| creating.set(false));
    let beacon = beacon.ok()?;
    beacon.on_orbit(beacon::orbit);
    beacon.set_settings_item(agent_watch_core::waiting_beacon::SETTINGS_ITEM.into());
    beacon.on_settings_asked(|| {
        open_settings();
        walk(|history| {
            history.go(agent_watch_core::settings_pages::SettingsPage::WaitingBeacon);
        });
    });
    let clicked = beacon.as_weak();
    beacon.on_clicked(move || {
        let at = clicked.upgrade().map(|beacon| beacon.window().position());
        projects_window::show_waiting(at.map(|at| (at.x, at.y)));
    });
    Some(beacon)
}

/// One request off the channel: a second copy asking for the widget, or a hook's request, read,
/// made an event by the core and given to the engine. A request the core does not take changes
/// nothing. The event log says what came, as the core words it.
fn receive(bytes: &[u8]) {
    let request = HookIngressRequest::from_message(bytes).ok();
    if let Some(page) = request.as_ref().and_then(control::page_to_open) {
        go_to(page);
        return;
    }
    let mut steps = None;
    let mut notes = Vec::new();
    let message = event_log::handle(
        request.as_ref(),
        |request| {
            // Before anything is made of it: the arrival proves the agent's hooks reach the app,
            // and an event refused below arrived just the same.
            let first = APP.with(|app| {
                let mut app = app.borrow_mut();
                let app = app.as_mut()?;
                app.tooling.heard_from(request, now());
                Some(app.tooling.wants_reading())
            });
            if first == Some(true) {
                with_tooling(tooling::Tooling::reread);
            }
            let event = match normalize_request(request, now()) {
                Ok(event) => event,
                Err(error) => {
                    let refusal = supervisor_log::refusal(&error);
                    notes.push(supervisor_log::refused_note(request.source, &refusal));
                    return None;
                }
            };
            let mut refused = false;
            steps = APP.with(|app| {
                let mut app = app.borrow_mut();
                let app = app.as_mut()?;
                let change = match app.engine.receive(&event) {
                    Ok(change) => change,
                    Err(error) => {
                        let refusal = supervisor_log::ingestion_refusal(&error);
                        notes.push(supervisor_log::refused_note(request.source, &refusal));
                        refused = true;
                        return None;
                    }
                };
                // A row that never appeared is otherwise indistinguishable from an event that
                // never came: what the core decided is said, before the event's own line.
                notes.extend(supervisor_log::arrival_notes(&event, &change));
                for departure in &change.rows_that_left {
                    background::unwatch(&app.exits, departure.row.id());
                }
                if let Some(row) = &change.row {
                    app.watch_agent(row);
                    app.memory.remember_process(row);
                    background::look_after_event(app, row, &event);
                }
                // The agent writes its record before it runs the hook: the next read comes
                // sooner.
                Some(app.transcripts.note_hook(event.observed_at, now()))
            });
            (!refused).then_some(event)
        },
        reveal,
    );
    for note in &notes {
        log_event(note);
    }
    if let Some(message) = message {
        log_event(&message);
    }
    if let Some(steps) = steps {
        run_transcript_steps(steps);
        refresh();
    }
}

/// One line into the event log, stamped with the local time as Swift's `HH:mm:ss`, and into its
/// window when that is open.
fn log_event(message: &str) {
    let (hour, minute, second) = local_time_of_day();
    let entry = event_log::entry(&format!("{hour:02}:{minute:02}:{second:02}"), message);
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        let Some(log) = app.event_log.as_mut() else {
            return;
        };
        log.append(&entry);
        if let Some(window) = app
            .event_window
            .as_ref()
            .filter(|window| window.window().is_visible())
        {
            window.set_text(log_text(log).into());
            window.invoke_scroll_to_end();
        }
    });
}

/// The log's lines as its window shows them, each ended by a line feed.
fn log_text(log: &EventLogFile) -> String {
    log.recent_entries().fold(String::new(), |mut text, entry| {
        text.push_str(entry);
        text.push('\n');
        text
    })
}

/// The Diagnostics page's button: opens the event log's window at its newest line, or puts it
/// away.
fn toggle_event_log() {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        if app.event_window.is_none() {
            let Ok(window) = EventLogWindow::new() else {
                return;
            };
            window.set_window_title(event_log::WINDOW_TITLE.into());
            // Its close button puts it away; the page's button then says so.
            window.window().on_close_requested(|| {
                let _ = slint::invoke_from_event_loop(refresh);
                slint::CloseRequestResponse::HideWindow
            });
            app.event_window = Some(window);
        }
        let Some(window) = app.event_window.as_ref() else {
            return;
        };
        if window.window().is_visible() {
            let _ = window.hide();
        } else {
            let text = app.event_log.as_ref().map(log_text).unwrap_or_default();
            window.set_text(text.into());
            let _ = window.show();
            window.invoke_scroll_to_end();
        }
    });
    refresh();
}

impl App {
    /// Watches the agent's process for its end, as Swift's `SessionHostRegistry.associate`: a
    /// Claude row, or a Codex one whose process is its own — a headless run or the program in a
    /// terminal, never the desktop application, whose one process holds every thread. The watch
    /// changes only when the process does.
    fn watch_agent(&mut self, row: &SessionSnapshot) {
        let owns_its_process = row.source() == AgentSource::Claude
            || matches!(
                row.client_kind,
                Some(SessionClientKind::Headless | SessionClientKind::Cli)
            );
        let Some(process_id) = row.agent_process_id.filter(|_| owns_its_process) else {
            return;
        };
        if self.exits.watched_process(row.id()) == Some(process_id) {
            return;
        }
        // A process already gone ended between its hook and this line: that is its end.
        if self.exits.watch(row.id(), process_id) == Watch::Gone
            && let Some(end) = self.engine.agent_process_ended(row.id(), now())
        {
            let line = supervisor_log::agent_end_note(&end);
            Timer::single_shot(Duration::ZERO, move || log_event(&line));
        }
    }
}

/// The agent's process ended: its session is closed, and its row leaves after the retention; the
/// row of an agent never heard from goes at once.
/// A refusal to watch is no end, so only a real one comes here (`ExitWatcher`).
fn agent_exited(session_id: &str) {
    if let Some(session_id) = background::session_of_viewer(session_id) {
        background::viewer_exited(session_id);
        return;
    }
    let end = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        // Its pairing goes with it, so the next launch does not ask about it.
        app.memory.forget_ended_processes();
        app.engine.agent_process_ended(session_id, now())
    });
    if let Some(end) = end {
        refresh();
        log_event(&supervisor_log::agent_end_note(&end));
    }
}

/// A row whose agent a person asked to end goes once its session has closed, before the
/// transcript watcher and the clock hear of the rows; the question closes when it no longer holds:
/// its session gone, or its run ended. Answers with the event log's lines.
fn settle_the_question(app: &mut App) -> Vec<String> {
    let ended = app.engine.take_rows_ended_as_asked();
    for row in &ended {
        background::unwatch(&app.exits, row.id());
    }
    if let Some(question) = &app.question
        && !app
            .engine
            .snapshot(&question.session_id)
            .is_some_and(click::can_end)
    {
        let _ = close_question(app);
    }
    ended
        .iter()
        .map(supervisor_log::ended_as_asked_note)
        .collect()
}

/// Puts the engine's sessions on the screen: the rows, the icon's summary, whether the widget
/// shows at all and whether the clock ticks.
fn refresh() {
    let steps = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return (Heard::default(), None, projects_window::Reads::default());
        };
        let now = now();
        drop_expired(app, now);
        // A working session silent for half an hour whose process nobody watches says "no
        // signal", as on macOS; the clock below ticks while it has a row, so nothing else waits.
        let mut notes: Vec<String> =
            silence::mark_silent(&mut app.engine, &app.exits, now, app.disconnect_after)
                .iter()
                .map(supervisor_log::no_signal_note)
                .collect();
        notes.extend(settle_the_question(app));
        // The memory too, as Swift's history on publish, with the waits still under check.
        app.memory.update(
            app.engine.snapshots().values(),
            app.engine.remembered_waits_awaiting_evidence(),
            now,
        );
        let heard = Heard {
            notes,
            ..tell_the_watchers(app, now)
        };
        // The taskbar says light or dark, for the theme in `auto` and for the empty ring's ink.
        let taskbar_dark = system::taskbar_is_dark();
        let look = app.settings.look(taskbar_dark).clone();
        // What a person is shown: headless runs only when asked for (ADR-0021). The transcript
        // watcher above, the watch on processes and the clock below still have every row.
        let snapshots: Vec<SessionSnapshot> = session::shown(
            app.engine.snapshots().values(),
            app.settings.shows_headless_runs(),
        )
        .into_iter()
        .cloned()
        .collect();
        let colours = paint_widget(&app.widget, &look, &app.settings, &snapshots);
        let dark = app.settings.is_dark(taskbar_dark);
        // The widget's logos at its size, the settings window's samples at the standard one.
        let screen = app.widget.window().scale_factor();
        let pixels = agent_icons::pixels(screen, app.settings.style().scale());
        let sample_pixels = agent_icons::pixels(screen, style::WidgetStyle::STANDARD.scale());
        let resources = widget_resources(app);
        let views = rows::rows(
            &snapshots,
            &mut app.ordering,
            rows::Listing {
                held: app.held.as_deref(),
                resources: &resources,
            },
            &app.settings,
            &look,
            &colours,
            now,
        );
        app.tray.set_summary(rows::summary(&snapshots).into());
        app.rows
            .show(ui_rows(&views, &mut app.agent_icons, dark, pixels));
        fill_samples(app, &look, &colours, dark, sample_pixels);
        app.ids = views.iter().map(|view| view.id.clone()).collect();
        if app.held.is_some() {
            app.held = Some(app.ids.clone());
        }
        show_limits(app, now);
        fill_tray(app, &look, taskbar_dark);

        // The clock runs while a row shows a time, shown or not, and while a hidden run has a row:
        // it also retires closed rows.
        if app.engine.snapshots().is_empty() {
            app.clock.stop();
        } else if !app.clock.running() {
            app.clock
                .start(slint::TimerMode::Repeated, Duration::from_secs(1), refresh);
        }
        // The beacon of the chats waiting for a reply, on the clock's tick too: a window going
        // full screen tells nothing, and the clock runs while anyone waits.
        app.waiting.update(&snapshots);
        app.beacons.show(
            app.waiting.rows().len(),
            &app.settings,
            make_beacon,
            refresh,
        );
        let asks = views.is_empty() && fill_empty_widget(app);
        let shows = !app.hidden && (!views.is_empty() || app.revealed || asks);
        keep_on_screen(app);
        sync_card(app, now, shows);
        app.tray.set_widget_line(
            virtual_key_shortcut::menu_line(
                widget_line_title(shows),
                app.shortcuts.active().as_ref(),
            )
            .into(),
        );
        fill_settings_window(app);
        let listed = projects_window::fill(app, now);
        show_widget(app, shows);
        (heard, due_usage_read(app, now), listed)
    });
    let (heard, usage_read, listed) = steps;
    for note in &heard.notes {
        log_event(note);
    }
    projects_window::start(listed);
    run_transcript_steps(heard.transcripts);
    run_resource_steps(heard.resources);
    if heard.reads_records {
        records::read();
    }
    run_sweep(usage_read);
}

/// What the widget says with no rows. True when nothing can report to the app: the empty widget
/// is then shown with the sentence that says so, the one thing it asks for, as on macOS; hidden
/// by hand, it stays hidden. The hooks' files are read again each time: another program may have
/// changed them, and this is the one time the sentence shows.
fn fill_empty_widget(app: &App) -> bool {
    let asks = app.tooling.complaint(app.settings.values());
    app.widget
        .set_empty_text(asks.unwrap_or(NO_ACTIVE_SESSIONS).into());
    app.widget.set_asks_to_connect(asks.is_some());
    asks.is_some()
}

/// What the watchers of the rows ask for once they heard of a change, run with no borrow of the
/// app held.
#[derive(Default)]
struct Heard {
    transcripts: transcripts::Steps,
    resources: resources::Steps,
    /// The records of the waiting sessions are to be read at once.
    reads_records: bool,
    /// The event log's lines for what the refresh itself did to the rows.
    notes: Vec<String>,
}

/// The rows as they are now, for everything that follows them, as Swift's watchers hear of them on
/// publish. The resource monitor keeps them while it is off.
fn tell_the_watchers(app: &mut App, now: Moment) -> Heard {
    let rows: Vec<SessionSnapshot> = app.engine.snapshots().values().cloned().collect();
    Heard {
        reads_records: app.records.update(&rows),
        transcripts: app.transcripts.update(rows.clone(), now),
        resources: app.resources.update(rows, now),
        notes: Vec::new(),
    }
}

/// A closed session's row goes after the retention the settings name, as on macOS; kept by hand,
/// it stays until its `×` is clicked (`dismiss_row`).
fn drop_expired(app: &mut App, now: Moment) {
    if let ClosedSessionRetention::After(seconds) = app.settings.retention {
        for gone in app
            .engine
            .remove_expired_closed_sessions(now, Duration::from_secs_f64(seconds))
        {
            background::unwatch(&app.exits, &gone);
        }
    }
}

/// The icon's menu and sphere: the menu lists the sessions where the widget has their rows, and
/// the sphere is painted again only when its marks or the taskbar's shade changed.
fn fill_tray(app: &mut App, look: &Look, taskbar_dark: bool) {
    let ordered: Vec<SessionSnapshot> = app
        .ids
        .iter()
        .filter_map(|id| app.engine.snapshot(id).cloned())
        .collect();
    let lines = rows::menu_lines(&ordered, &app.settings, click::can_end);
    app.menu_ids = lines.iter().map(|line| line.session_id.clone()).collect();
    let menu: Vec<MenuLine> = lines
        .iter()
        .map(|line| MenuLine {
            title: line.title.as_str().into(),
            enabled: line.is_enabled,
        })
        .collect();
    app.tray.set_sessions(ModelRc::new(VecModel::from(menu)));
    let (figure, machine) = tray_resources(&app.settings, app.resources.report());
    app.tray.set_figure(figure.into());
    app.tray.set_machine_line(machine.into());
    let cells = rows::icon_cells(&ordered, &app.settings, look);
    if app.painted.as_ref() != Some(&(cells.clone(), taskbar_dark)) {
        let ink = app.settings.theme.timing.menu_bar.empty_mark;
        app.tray.set_sphere(sphere(&cells, taskbar_dark, ink));
        app.painted = Some((cells, taskbar_dark));
    }
}

/// Every account's limits known now: the engine's and the default Codex folder's, as Swift's
/// widget and menu are handed them.
fn account_limits(app: &App) -> Vec<AgentUsageLimits> {
    [AgentSource::Claude, AgentSource::Codex]
        .into_iter()
        .filter_map(|source| app.engine.usage_limits(source))
        .chain(app.transcripts.default_codex_usage())
        .copied()
        .collect()
}

/// Puts the accounts' limits under the widget's rows and into the icon's menu. A widget with no
/// row has none, as on macOS: it holds one sentence and the height of one row.
fn show_limits(app: &App, now: Moment) {
    let limits = account_limits(app);
    let lines = if app.ids.is_empty() {
        Vec::new()
    } else {
        usage::widget_lines(&limits, &clock_text)
    };
    let line = |index: usize| lines.get(index).map(String::as_str).unwrap_or_default();
    app.widget.set_usage_first(line(0).into());
    app.widget.set_usage_second(line(1).into());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a widget's length in logical pixels"
    )]
    app.widget
        .set_usage_height(app.settings.style().usage_height(lines.len()) as f32);
    let shown = app.settings.shows_usage_limits_in_menu();
    app.tray
        .set_usage_line(usage::menu_text(&limits, shown, now, &clock_text).into());
}

/// The read of Claude's snapshot to start now, if the sweep has work and one is due.
fn due_usage_read(app: &mut App, now: Moment) -> Option<usage::ReadJob> {
    let phases = app.engine.snapshots().values().map(|session| session.phase);
    if !session_reach::has_maintenance_work_in(phases, app.settings.retention) {
        return None;
    }
    app.usage.due_read(std::time::Instant::now(), now)
}

/// What the sweep does beside the rows: the read of the plan's usage when one is due, and the
/// search for agents the app has not heard from.
fn run_sweep(usage_read: Option<usage::ReadJob>) {
    if let Some(job) = usage_read {
        run_usage_read(job);
    }
    discovery::sweep();
}

/// Reads Claude's snapshot on a thread of its own.
fn run_usage_read(job: usage::ReadJob) {
    let not_run = job.not_run();
    let started = std::thread::Builder::new()
        .name("claude usage snapshot".into())
        .spawn(move || {
            let outcome = job.run();
            let _ = slint::invoke_from_event_loop(move || usage_read_finished(outcome));
        });
    if started.is_err() {
        usage_read_finished(not_run);
    }
}

/// The snapshot is read: the engine takes what it holds, and only then is a run of Claude Code
/// considered, since the snapshot may be fresher than anything a run would bring.
fn usage_read_finished(outcome: usage::ReadOutcome) {
    let (changed, probe) = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return (false, None);
        };
        let changed = app
            .usage
            .finish_read(outcome)
            .is_some_and(|limits| app.engine.merge_usage_limits(limits));
        let sessions: Vec<SessionSnapshot> = app.engine.snapshots().values().cloned().collect();
        let known = app
            .engine
            .usage_limits(AgentSource::Claude)
            .map(|limits| limits.observed_at);
        let working = session_reach::claude_is_working(&sessions);
        (changed, app.usage.due_probe(now(), known, working))
    });
    if let Some(probe) = probe {
        let started = std::thread::Builder::new()
            .name("claude usage run".into())
            .spawn(move || {
                let outcome = probe.run(now);
                let _ = slint::invoke_from_event_loop(move || usage_probe_finished(&outcome));
            });
        if started.is_err() {
            usage_probe_finished(&usage::ProbeOutcome::Said(None));
        }
    }
    if changed {
        refresh();
    }
}

fn usage_probe_finished(outcome: &usage::ProbeOutcome) {
    let changed = APP.with(|app| {
        app.borrow_mut().as_mut().is_some_and(|app| {
            app.usage
                .finish_probe(outcome)
                .is_some_and(|limits| app.engine.merge_usage_limits(limits))
        })
    });
    if changed {
        refresh();
    }
}

/// What the icon's menu says about memory and CPU, as Swift's `StatusMenu` does: the agents'
/// figure beside the summary, and the PC's line above the widget's, each while watching and its
/// switch are on and a report holds it; an empty text for nothing. Windows' menu has no
/// tooltips, so the PC's swap and pressure are left to the Resources page.
fn tray_resources(settings: &Settings, report: Option<&ResourceReport>) -> (String, String) {
    let Some(report) = report.filter(|_| settings.watches_resources()) else {
        return (String::new(), String::new());
    };
    let figure = if settings.shows_resources_in_menu() {
        resource_figures::format::short(report.agents())
    } else {
        String::new()
    };
    let machine = report
        .machine_figure()
        .filter(|_| settings.shows_machine_resources_in_menu())
        .map(|figure| menu::machine_line(IconHome::Tray.machine_name(), &figure).title)
        .unwrap_or_default();
    (figure, machine)
}

/// What the widget says about memory and CPU now: the settings' switches and the latest report.
fn widget_resources(app: &App) -> WidgetResources {
    WidgetResources {
        is_watching: app.settings.watches_resources(),
        shows_in_card: app.settings.shows_resources_in_card(),
        report: app.resources.report().cloned(),
    }
}

/// Runs the resource monitor's steps with the app borrowed only while they are taken: logs what
/// it asks to, and redraws when a report came or went.
fn run_resource_steps(steps: resources::Steps) {
    if steps.is_empty() {
        return;
    }
    let shown = APP.with(|app| {
        app.borrow_mut().as_mut().map(|app| {
            app.resources
                .run(steps, resource_timer_fired, resource_pass_finished)
        })
    });
    let Some(shown) = shown else {
        return;
    };
    for line in &shown.log {
        log_event(line);
    }
    if shown.changed {
        refresh();
    }
}

fn resource_timer_fired() {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.tick(now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

/// A pass now rather than at the next tick; nothing while nothing is read.
fn sample_resources_soon() {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.sample_soon(now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

fn resource_pass_finished(finished: resources::Finished) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.resources.finish(finished, now()))
    });
    run_resource_steps(steps.unwrap_or_default());
}

/// The row under the pointer changed: its index, or -1 for none.
fn hover_changed(index: i32) {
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
fn hovered_session(app: &App) -> Option<String> {
    app.ids.get(usize::try_from(app.hover).ok()?).cloned()
}

fn card_countdown_finished(session_id: &str) {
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
fn sync_card(app: &mut App, now: Moment, shows: bool) {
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
fn act_on_card(app: &mut App, action: HoverCardAction, now: Moment) {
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
fn present_card(app: &mut App, session_id: &str, now: Moment) {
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

/// Runs the transcript watcher's steps with the app borrowed only while they are taken, and
/// redraws when what the reads found changed a row.
fn run_transcript_steps(steps: transcripts::Steps) {
    if steps.is_empty() {
        return;
    }
    let mut notes = Vec::new();
    let changed = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return false;
        };
        let updates = app.transcripts.run(
            steps,
            now(),
            transcript_timer_fired,
            transcript_read_finished,
        );
        transcripts::apply(&mut app.engine, &updates, &mut notes)
    });
    for note in &notes {
        log_event(note);
    }
    if changed {
        refresh();
    }
}

fn transcript_timer_fired(generation: u64) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.transcripts.timer_fired(generation, now()))
    });
    run_transcript_steps(steps.unwrap_or_default());
}

fn transcript_read_finished(
    generation: u64,
    results: Vec<agent_watch_core::transcript_watcher::ReadResult<std::path::PathBuf>>,
) {
    let steps = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .map(|app| app.transcripts.finish(generation, results, now()))
    });
    run_transcript_steps(steps.unwrap_or_default());
}

/// The widget in the theme's colours: its background at the theme's opacity, and the text the
/// core picks for that background. There is no glass on Windows, so the text follows the
/// background itself.
fn paint_widget(
    widget: &Widget,
    look: &Look,
    settings: &Settings,
    sessions: &[SessionSnapshot],
) -> TextColours {
    let background = look.text_background(true, false);
    let colours = look.text_colours(&background, &settings.theme.timing.widget);
    // The lit edge is drawn in the account's accent, as Swift's in `controlAccentColor`, at 0.9.
    let accent = system::accent_colour().unwrap_or(0x0000_78D4);
    let [_, red, green, blue] = accent.to_be_bytes();
    widget.set_accent(slint::Color::from_argb_u8(230, red, green, blue));
    widget.set_surface(colour(&look.widget_background(), look.widget_opacity()));
    widget.set_text(colour(&colours.text, 1.0));
    widget.set_secondary(colour(&colours.secondary, 1.0));
    widget.set_hover_wash(colour(&colours.text, colours.hover_wash));
    // The counters of hidden rows: the colour of needs you, as its state's mark is drawn.
    widget.set_urgent_ink(colour(
        &look.attention_accent(SessionAttention::NeedsPerson, &phase_counts(sessions)),
        1.0,
    ));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction of the theme's, between 0 and 1"
    )]
    {
        let widget_timing = &settings.theme.timing.widget;
        widget.set_counter_border(widget_timing.counter_border as f32);
        widget.set_counter_border_quiet(widget_timing.counter_border_quiet as f32);
    }
    colours
}

/// The counters above and below the list for these rows, scrolled by `offset` with `view` of
/// them in sight: the core's rule and words (`overflow::badges`).
fn badges_of(rows: &ModelRc<Row>, row: f32, offset: f32, view: f32) -> ModelRc<Badge> {
    use slint::Model as _;
    // The list is changed in place, and the window asks again only for what it was told to follow.
    rows.model_tracker().track_row_count_changes();
    for index in 0..rows.row_count() {
        rows.model_tracker().track_row_data_changes(index);
    }
    let urgent: Vec<bool> = rows.iter().map(|row| row.urgent).collect();
    let badges: Vec<Badge> =
        overflow::badges(&urgent, f64::from(row), f64::from(offset), f64::from(view))
            .into_iter()
            .map(|badge| {
                badge.map_or_else(Badge::default, |badge| Badge {
                    count: badge.count.into(),
                    needing: badge.needing_you.unwrap_or_default().into(),
                })
            })
            .collect();
    ModelRc::new(VecModel::from(badges))
}

/// The rows for the window, each agent's logo read for the background in use and `pixels` wide.
fn row_model(
    views: &[rows::RowView],
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(ui_rows(views, icons, dark, pixels)))
}

fn ui_rows(
    views: &[rows::RowView],
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> Vec<Row> {
    views
        .iter()
        .map(|view| ui_row(view, icons, dark, pixels))
        .collect()
}

/// One row for the window.
fn ui_row(
    view: &rows::RowView,
    icons: &mut agent_icons::AgentIcons,
    dark: bool,
    pixels: u32,
) -> Row {
    Row {
        cells: ModelRc::new(VecModel::from(
            view.cells
                .iter()
                .map(|part| {
                    let icon = part
                        .agent
                        .map(|source| icons.image(source, dark, pixels))
                        .unwrap_or_default();
                    cell(part, icon)
                })
                .collect::<Vec<UiCell>>(),
        )),
        spoken: view.spoken.as_str().into(),
        dismiss: match view.dismiss {
            rows::Dismiss::Nothing => 0,
            rows::Dismiss::HeldOpen => 1,
            rows::Dismiss::NotYet => 2,
            rows::Dismiss::Now => 3,
        },
        urgent: view.urgent,
    }
}

/// One part of a row for the window, as `ui/widget.slint` numbers the kinds.
fn cell(cell: &rows::Cell, icon: slint::Image) -> UiCell {
    let kind = match cell.kind {
        rows::CellKind::Text => 0,
        rows::CellKind::Timer => 1,
        rows::CellKind::Lamp => 2,
        rows::CellKind::Agent => 3,
        rows::CellKind::Symbol => 4,
        rows::CellKind::Gap => 5,
    };
    UiCell {
        kind,
        text: cell.text.as_str().into(),
        head: cell.head().into(),
        ending: cell.ending().into(),
        widest: cell.widest.as_str().into(),
        glyph: cell.glyph.as_str().into(),
        color: slint::Color::from_argb_encoded(0xFF00_0000 | cell.colour),
        flexible: cell.flexible,
        strong: cell.strong,
        motion: cell.lamp.map_or(0, |lamp| match lamp.motion {
            LampMotion::Steady => 0,
            LampMotion::Dim => 1,
            LampMotion::Gradient => 2,
        }),
        fade_to: slint::Color::from_argb_encoded(
            0xFF00_0000 | cell.lamp.map_or(cell.colour, |lamp| lamp.fade_to),
        ),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a cycle the theme holds to between half a second and ten"
        )]
        cycle: cell.lamp.map_or(0.0, |lamp| lamp.cycle as f32),
        shape: cell.lamp.map_or(0, |lamp| match lamp.shape {
            LampShape::Disc => 0,
            LampShape::Ring => 1,
            LampShape::Pause => 2,
        }),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an opacity between zero and one"
        )]
        dimmest: cell.lamp.map_or(1.0, |lamp| lamp.dimmest as f32),
        icon,
    }
}

/// `#RRGGBB` at `alpha`.
fn colour(spelling: &str, alpha: f64) -> slint::Color {
    let [red, green, blue] = rows::rgb(spelling).to_be_bytes()[1..] else {
        return slint::Color::from_argb_u8(0, 0, 0, 0);
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an alpha clamped to a byte's range first"
    )]
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    slint::Color::from_argb_u8(alpha, red, green, blue)
}

fn now() -> Moment {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Moment::from_unix_nanoseconds(i64::try_from(since.as_nanos()).unwrap_or(i64::MAX))
}

/// Where the window and the pointer were on the screen when a drag began.
type DragStart = ((i32, i32), (i32, i32));

thread_local! {
    /// The drag under way.
    static DRAG: std::cell::Cell<Option<DragStart>> = const { std::cell::Cell::new(None) };
}

/// Puts the window where the drag has taken it: as far from where it began as the pointer is from
/// where it was pressed. Worked out from the start each time rather than added up step by step,
/// which lost steps: a drag of -80, +40 in eight jumps of the pointer moved it by -70, 35 in about
/// half the runs (Measured on Windows 10.0.22621).
fn follow_pointer(window: &slint::Window) {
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
fn size_widget(
    widget: &Widget,
    settings: &Settings,
    settings_file: Option<std::path::PathBuf>,
) -> (i32, i32) {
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
        let file = settings_file;
        move || {
            if let Some(widget) = resized.upgrade() {
                resize_ended(&widget, file.as_deref());
            }
        }
    });
    place_widget(widget, settings.saved_place(), size, follows)
}

/// The size a hand chose, or the standard width with the height following the rows; and the
/// locks. Answers the size and whether the height follows.
fn fit_size(widget: &Widget, settings: &Settings) -> (Size, bool) {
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
fn widget_style(widget: &Widget) -> style::WidgetStyle {
    style::WidgetStyle::from_window(widget.get_scale())
}

/// Where the window and the pointer were on the screen when a resize began, on which edge, and
/// whether the height followed the rows before it.
type ResizeStart = (Edge, card::ScreenRect, (i32, i32), bool);

thread_local! {
    /// The resize under way.
    static RESIZE: Cell<Option<ResizeStart>> = const { Cell::new(None) };
}

/// A press on an edge strip at `pressed`, in logical pixels of the window: where the window and
/// the pointer were, and the height stops following the rows for the drag, as Swift's
/// `isUserResizing` stops it. The pointer is worked out from the window, as a drag's is: by the
/// time the press is handled the pointer may have moved on, and a resize read from the cursor then
/// fell three pixels short of a drag of thirty (Measured on Windows 10.0.22621).
fn resize_started(widget: &Widget, edge: i32, pressed: (f32, f32)) {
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
fn resize_step(widget: &Widget) -> Option<card::ScreenRect> {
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
    Some(frame)
}

/// The resize let go: the widget takes its last step, and the file keeps its size, in logical
/// pixels, and its place, which a drag on the left or the top edge moves. The core's `save_size`
/// ends the following, so a new session does not resize what a hand has just sized. A press that
/// changed nothing writes nothing and gives the following back: Swift saves even then, and both
/// return to following through Reset Size in the settings window.
fn resize_ended(widget: &Widget, file: Option<&std::path::Path>) {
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
    let Some(file) = file else {
        return;
    };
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
    save_settings(file, &writes);
    write_settings(&[]);
}

/// Puts the widget where the core's `origin` says, given the place the file keeps (`place`) and
/// the widget's size, and answers where that is.
fn place_widget(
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
    let margin = place::MARGIN * scale;
    let at = place::opening_top_left(saved, size, &areas, primary_area(), margin);
    put_at(widget, at)
}

/// A widget whose height follows its rows has grown: its top left corner stays, unless the new
/// height reaches past the screen's end, and then the widget moves up. Off the screen the place
/// is the file's, where a drag wrote it.
fn keep_on_screen(app: &mut App) {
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
        place.and_then(|at| place::raised(at, height * scale, &areas, place::MARGIN * scale))
    {
        put_at(widget, (left, top));
    }
}

/// Puts the widget's corner there and answers with the whole pixels it stands at.
fn put_at(widget: &Widget, (left, top): (f64, f64)) -> (i32, i32) {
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

fn screen_area(((left, top, right, bottom), _): ((i32, i32, i32, i32), bool)) -> card::ScreenRect {
    card::ScreenRect {
        left: f64::from(left),
        top: f64::from(top),
        width: f64::from(right - left),
        height: f64::from(bottom - top),
    }
}

/// The main screen's work area in physical pixels; a common screen's when none answers.
fn primary_area() -> card::ScreenRect {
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
fn save_place(file: Option<&std::path::Path>, top_left: (i32, i32)) {
    if let Some(file) = file {
        save_settings(file, &place::moved_to(top_left));
    }
}

/// The icon: the core's sphere, painted for the notification area's size at the system's scale.
fn sphere(cells: &[IconCell], dark: bool, empty_ink: f64) -> Image {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sixteen logical pixels at a scale of a few times"
    )]
    let size = (16.0 * system::system_scale().max(1.0)).round() as u32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let painted = sphere::paint(cells, size, dark, empty_ink);
    for (pixel, [r, g, b, a]) in buffer.make_mut_slice().iter_mut().zip(painted) {
        *pixel = Rgba8Pixel { r, g, b, a };
    }
    Image::from_rgba8(buffer)
}
