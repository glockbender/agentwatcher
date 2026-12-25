//! Agent Watch on Windows: the shell on Slint (ADR-0034) over `agent_watch_core` and
//! `agent_watch_windows`. The rules stay in the core; this package draws and wires.
//!
//! The hook channel feeds the core's session engine, and `refresh` puts what the engine holds on
//! the screen: the widget's rows, the icon and its menu, and the windows that are open. The widget
//! never takes focus. An agent's process is watched, and its end closes the session; a working
//! session's transcript is read on the core's schedule, so a turn the hooks never end — an
//! interruption — ends all the same; one whose process nobody watches says "no signal" after half
//! an hour of silence. `docs/widget-windows.md` and the documents it links say what each part does.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("agent-watch-windows-shell builds on Windows only");

mod agent_icons;
#[cfg(test)]
mod app_icon;
mod background;
mod beacon;
mod card;
mod click;
mod codex_trust;
mod desktop_app;
mod discovery;
mod edges;
mod fit;
mod git_protection;
mod hovered_card;
mod links;
mod live_rows;
mod login;
mod memory;
mod models;
mod overflow;
mod place;
mod projects;
mod projects_window;
mod question;
mod reads;
mod records;
mod resources;
mod row_view;
mod rows;
mod settings;
mod settings_pages;
mod settings_window;
mod shortcut;
mod silence;
mod sphere;
mod style;
mod system;
#[cfg(test)]
mod test_folders;
mod theme_editor;
mod themes_page;
mod tooling;
mod tooling_page;
mod transcripts;
mod update;
mod usage;
mod widget_frame;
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
use agent_watch_core::menu::{NO_ACTIVE_SESSIONS, widget_line_title};
use agent_watch_core::ordering::{SessionBlock, SessionOrder};
use agent_watch_core::presence::{self, RowDismissal};
use agent_watch_core::project_catalog::WatchDestination;
use agent_watch_core::session;
use agent_watch_core::session_reach::{self, SessionClick};
use agent_watch_core::settings_pages::SettingsHistory;
use agent_watch_core::settings_window::{OrderDemo, listed_parts};
use agent_watch_core::setup_guide;
use agent_watch_core::theme::Look;
use agent_watch_core::theme_editor::ThemeScope;
use agent_watch_core::theme_look::IconCell;
use agent_watch_core::waiting_chats::WaitingChats;
use agent_watch_core::widget_row::RowPart;
use agent_watch_core::widget_settings::{ClosedSessionRetention, SettingWrite, set_flag};
use agent_watch_core::wire::{AgentSource, HookIngressRequest, control};
use agent_watch_core::{
    Moment, SessionOrdering, SessionSnapshot, SessionStateEngine, event_log, supervisor_log,
    virtual_key_shortcut,
};
use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};
use agent_watch_windows::agent_processes::codex_desktop_process;
use agent_watch_windows::channel::{
    ListenError, Received, Server, channel_endpoint, support_folder,
};
use agent_watch_windows::event_log_file::EventLogFile;
use agent_watch_windows::settings_file::SaveError;
use agent_watch_windows::transcript_files::{self, TranscriptRoots};
use agent_watch_windows::{home_folder, local_time_of_day};
use slint::winit_030::winit;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, VecModel};

use settings::Settings;
use ui::{
    Band, Beacon, Card, EventLogWindow, MenuLine, ProjectsWindow, SettingsWindow, Tray, Widget,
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
    /// The last write of the settings file failed: said in place of that note until one goes
    /// through.
    static NOT_WRITTEN: Cell<bool> = const { Cell::new(false) };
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
    /// What those rows say in full: a widget made wider shows more of it (`src/fit.rs`).
    views: Vec<rows::RowView>,
    widths: fit::Widths,
    /// How high the widget's window was when it was last kept on its screen.
    kept_height: Option<f64>,
    tray: Tray,
    clock: Clock,
    styled: bool,
    style_tries: u8,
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
    question: Option<question::Question>,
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

/// The transcript a click needs: the watcher's, or one looked for now, once for this click.
fn transcript_of_session(session: &SessionSnapshot) -> Option<PathBuf> {
    let (found, roots) = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let roots = app.transcripts.roots()?.of(session.source()).to_vec();
        Some((app.transcripts.file_of(session.id()).cloned(), roots))
    })?;
    found.or_else(|| {
        transcript_files::find_with_archive(session.transcript_label(), session.source(), &roots)
    })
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
        transcript_of_session,
    );
    let click = click(&mut clicker);
    let asks = matches!(click, SessionClick::AsksToEndAgent(_));
    for note in &clicker.notes {
        log_event(note);
    }
    if asks {
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                question::ask(app, session_id);
            }
        });
    }
    refresh();
    click
}

/// Shows `window` over the others, a minimized one too, and gives it the keyboard.
fn bring_forward<W: ComponentHandle>(window: &W) {
    use slint::winit_030::WinitWindowAccessor;
    let _ = window.show();
    let _ = window.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
}

/// Shows the widget and writes `showsWidget` on: Swift's `revealExistingInstance`.
fn reveal() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.hidden = false;
            question::keep_widget(app);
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

/// Shows a widget the person had switched off, as a reset of its place or size does on macOS.
fn reveal_if_off() {
    let is_off = APP.with(|app| {
        app.borrow()
            .as_ref()
            .is_some_and(|app| app.hidden || !app.settings.shows_widget)
    });
    if is_off {
        reveal();
    }
}

/// Hides the widget until it is shown again, and writes `showsWidget` off. A question it asks
/// closes with it: one about ending a process should not come back later.
fn hide_widget() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            question::close_question(app);
            app.hidden = true;
        }
    });
    write_settings(&[set_flag(
        agent_watch_core::widget_settings::key::SHOWS_WIDGET,
        false,
    )]);
}

/// `writes` put into the settings file `file`, which starts again from the settings `in_force` when
/// it does not read. A failed write leaves the app as it is: the next one tries again. With nothing
/// to write only a file that does not read is dealt with.
fn save_settings(
    file: &std::path::Path,
    writes: &[SettingWrite],
    in_force: &std::collections::BTreeMap<String, agent_watch_core::JsonValue>,
) {
    use agent_watch_windows::settings_file::{keep_aside_if_unreadable, save};
    note_written(if writes.is_empty() {
        keep_aside_if_unreadable(file, in_force)
    } else {
        save(file, writes, in_force)
    });
}

/// What a write of the settings file came to, for the settings window: a file that did not read
/// and was moved aside, or a write that failed, until one goes through or the person comes to the
/// settings and the file opens.
fn note_written(written: Result<Option<std::path::PathBuf>, SaveError>) {
    match written {
        Ok(kept) => {
            NOT_WRITTEN.set(false);
            note_kept(kept.as_deref());
        }
        Err(error) => {
            NOT_WRITTEN.set(true);
            let line = format!("Settings · the settings file was not written: {error:?}");
            Timer::single_shot(Duration::ZERO, move || log_event(&line));
        }
    }
}

/// Keeps where a settings file that did not read was moved, for the settings window to say.
fn note_kept(kept: Option<&std::path::Path>) {
    let Some(name) = kept.and_then(std::path::Path::file_name) else {
        return;
    };
    let name = name.to_string_lossy();
    let text = agent_watch_core::settings_pages::general::kept_aside(&name);
    SETTINGS_NOTE.with(|note| *note.borrow_mut() = text);
    // Said once the app is free: a write runs with the app borrowed, or before it is made.
    let line = supervisor_log::settings_kept_note(&name);
    Timer::single_shot(Duration::ZERO, move || log_event(&line));
}

/// Fills in the settings file's missing keys, before anything reads it: Swift's `seed` at every
/// launch, which is what makes the file name everything the app is going to do.
fn seed_settings(folder: &std::path::Path) {
    let defaults = settings::default_values(DEBUG);
    note_written(agent_watch_windows::settings_file::seed(
        &folder.join("settings.json"),
        &defaults,
    ));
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

/// `writes` put into the settings file, and the app read again from the
/// support folder: the settings file and the themes.
fn write_settings(writes: &[SettingWrite]) {
    let steps = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let folder = app.support.clone()?;
        save_settings(&folder.join("settings.json"), writes, app.settings.values());
        let settings = app.settings.reloaded(&folder);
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
            widget_frame::fit_size(&app.widget, &app.settings);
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
        reads::run_transcript_steps(reading);
        reads::run_resource_steps(watching);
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

/// The agent of `--connect claude` or `--connect codex`.
fn connect_argument() -> Option<AgentSource> {
    let arguments: Vec<String> = std::env::args().collect();
    let at = arguments
        .iter()
        .position(|argument| argument == "--connect")?;
    let name = arguments.get(at + 1)?;
    AgentSource::ALL
        .into_iter()
        .find(|source| source.short_name().eq_ignore_ascii_case(name))
}

/// A debug copy started with `--connect <agent>` installs that agent's hooks into its home with
/// the Tooling page's own press, and leaves: how `check.ps1` gives its scratch home an agent
/// that can report, as a person has one after the guide. Answers the exit code.
fn connect_and_leave(source: AgentSource) -> i32 {
    let support = support_folder(DEBUG);
    let values = support
        .as_deref()
        .and_then(|folder| Settings::read(folder).0)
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
        .and_then(|folder| Settings::read(folder).0)
        .unwrap_or_default();
    let tooling = tooling::Tooling::new(home, support.as_deref());
    tooling.remove_everything(&values);
    git_protection::take_out_every_hook(tooling.agent_profiles(&values));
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

/// winit, with the widget's own window attributes, and Windows' menus in the account's colours.
fn select_backend() -> Result<(), slint::PlatformError> {
    system::let_menus_be_dark();
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(window_attributes)
        .select()
}

fn main() -> Result<(), slint::PlatformError> {
    system::answer_errors_without_windows();
    update::run_installer_hooks(links::register, leave_on_uninstall);
    if DEBUG && let Some(source) = connect_argument() {
        std::process::exit(connect_and_leave(source));
    }
    select_backend()?;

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
    let opened_at = widget_frame::size_widget(&widget, &settings);
    // Swift's first placement too: the file then says where the widget is rather than leaving it
    // to an absence only the source explains. Only the copy holding the channel gets this far.
    if settings.saved_place().is_none() {
        widget_frame::save_place(settings_file.as_deref(), opened_at, settings.values());
    }
    widget_frame::keep_dragged_place(&widget);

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
            views: Vec::new(),
            widths: fit::Widths::default(),
            kept_height: None,
            widget,
            tray,
            clock: Clock::default(),
            styled: false,
            style_tries: 0,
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
    // The windows go while this thread is whole. Left to the end of its thread-local values, a
    // window a screen reader had read sent messages into values already gone, and the app ended
    // in a crash.
    update::close();
    drop(APP.take());
    result
}

/// The app made: what is read once, the updater, the log's first line and the first drawing.
fn started(listening: bool) {
    // Read once at the start: the empty widget's sentence needs it before the page is opened.
    tooling_page::with_tooling(tooling::Tooling::reread);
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
        let _ = slint::invoke_from_event_loop(|| {
            // The menu's limits as well: a timer does not count the time the PC slept.
            refresh();
            discovery::search();
        });
    });
    // With no session open nothing else would draw the widget in the colours just chosen.
    system::on_colours_change(|| {
        let _ = slint::invoke_from_event_loop(|| {
            system::refresh_menu_colours();
            refresh();
        });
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
        settings_pages::open_settings();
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
        WatchDestination::Settings => settings_pages::open_settings(),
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
        // Asked once, and only when a thread of Codex Desktop is among them.
        let codex_desktop = std::cell::LazyCell::new(|| codex_desktop_process().is_some());
        let alive: Vec<SessionSnapshot> = remembered
            .iter()
            .filter(|session| memory::Memory::is_host_alive(session, || *codex_desktop))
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
        app.engine.give_up_unread_waits(&asked);
        Some(steps)
    });
    log_event(&supervisor_log::restored_note(restored.len(), remembered));
    if let Some(steps) = steps {
        reads::run_transcript_steps(steps);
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

    widget.set_connect_text(setup_guide::CONNECT_AGENT.into());
    widget.set_connect_spoken(setup_guide::CONNECT_AGENT_SPOKEN.into());
    widget.set_question_cancel(end_agent_question::CANCEL.into());
    widget.set_question_end(end_agent_question::END.into());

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
    widget_frame::wire_drag(&widget);
    widget.on_row_clicked(click_row);
    widget.on_projects_clicked(projects_window::show_projects);
    widget.on_settings_clicked(settings_pages::open_settings);
    // The guide at its first step, wherever it was left, as Swift's `showSetupGuide`.
    widget.on_connect_clicked(|| {
        settings_pages::open_settings();
        settings_pages::walk(|history| {
            history.go(agent_watch_core::settings_pages::SettingsPage::Tooling);
        });
        tooling_page::with_tooling(|tooling, _| tooling.start_setup());
    });
    widget.on_row_dismissed(dismiss_row);
    widget.on_answered(question::answered);
    widget.on_hover_changed(hovered_card::hover_changed);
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
    widget.on_badges_of(|rows, row, offset, view| row_view::badges_of(&rows, row, offset, view));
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
    tray.on_open_settings(settings_pages::open_settings);
    // Starting at login is the registry's, read once here and after each change.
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

/// The number `build.rs` gives the app's icon in the executable.
const APP_ICON: u16 = 1;

/// How a window of this app is made: the widget's, the card's and a beacon's never activated and
/// off the taskbar, any other with the app's icon on its title bar and taskbar button. winit makes
/// a window without one, and Windows then draws a stand-in, whatever the executable holds. Slint
/// asks it when a component is built, not when its window is first shown.
fn window_attributes(
    attributes: winit::window::WindowAttributes,
) -> winit::window::WindowAttributes {
    use winit::dpi::LogicalSize;
    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    use winit::window::Icon;
    if !CREATING_WIDGET.with(Cell::get) {
        let small = LogicalSize::new(16.0, 16.0).to_physical(system::system_scale().into());
        return attributes
            .with_window_icon(Icon::from_resource(APP_ICON, Some(small)).ok())
            .with_taskbar_icon(Icon::from_resource(APP_ICON, None).ok());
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
    beacon.on_reset_asked(projects_window::reset_every_beacon);
    beacon.on_settings_asked(|| {
        settings_pages::open_settings();
        settings_pages::walk(|history| {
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
                tooling_page::with_tooling(tooling::Tooling::reread);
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
        reads::run_transcript_steps(steps);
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
    /// Claude row, or a Codex one in a terminal or without a window: its own process, or the server
    /// the terminals share, with whose end every thread in it ends (ADR-0069). The desktop
    /// application, whose one process holds every chat, is watched itself (`desktop_app`). The
    /// watch changes only when the process does.
    fn watch_agent(&mut self, row: &SessionSnapshot) {
        if session_reach::lives_in_its_app(row) {
            // A thread taken up from a terminal does not end with the terminal's `codex`.
            self.exits.unwatch(row.id());
            desktop_app::watch(self);
        }
        let Some(process_id) = session_reach::watched_process(row) else {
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
    if desktop_app::is_watch(session_id) {
        desktop_app::quit();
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

/// Draws the rows as far as they fit the widget's width.
fn show_rows(app: &mut App, dark: bool, pixels: u32) {
    let style = widget_frame::widget_style(&app.widget);
    let width = f64::from(app.widget.get_fixed_width()) - 2.0 * style.row_inset();
    let fitted = fit::fit_all(&app.views, width, style, &app.widget, &mut app.widths);
    app.rows.show(row_view::ui_rows(
        &fitted,
        &mut app.agent_icons,
        dark,
        pixels,
    ));
}

/// The rows again at the width the widget now has: a resize brings nothing else new.
fn refit_rows() {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut()
            && let Some(app) = app.as_mut()
        {
            let dark = app.settings.is_dark(system::taskbar_is_dark());
            let screen = app.widget.window().scale_factor();
            let pixels = agent_icons::pixels(screen, app.settings.style().scale());
            show_rows(app, dark, pixels);
        }
    });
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
        notes.extend(question::settle_the_question(app));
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
        let colours = row_view::paint_widget(&app.widget, &look, &app.settings, &snapshots);
        let dark = app.settings.is_dark(taskbar_dark);
        // The widget's logos at its size, the settings window's samples at the standard one.
        let screen = app.widget.window().scale_factor();
        let pixels = agent_icons::pixels(screen, app.settings.style().scale());
        let sample_pixels = agent_icons::pixels(screen, style::WidgetStyle::STANDARD.scale());
        let resources = reads::widget_resources(app);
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
        settings_pages::fill_samples(app, &look, &colours, dark, sample_pixels);
        app.ids = views.iter().map(|view| view.id.clone()).collect();
        app.views = views;
        show_rows(app, dark, pixels);
        if app.held.is_some() {
            app.held = Some(app.ids.clone());
        }
        reads::show_limits(app, now);
        let ordered = ordered_sessions(app);
        paint_icon(app, &ordered, &look, taskbar_dark);

        run_the_clock(app, now);
        // The beacon of the chats waiting for a reply, on the clock's tick too: a window going
        // full screen tells nothing, and the clock runs while anyone waits.
        app.waiting.update(&snapshots);
        app.beacons
            .show(&app.waiting, &app.settings, make_beacon, refresh);
        if app.views.is_empty() {
            fill_empty_widget(app);
        }
        // With no rows too, saying so, as on macOS.
        let shows = !app.hidden;
        widget_frame::keep_on_screen(app);
        hovered_card::sync_card(app, now, shows);
        if system::menu_is_open() {
            app.clock.menu_closed.start(
                slint::TimerMode::SingleShot,
                MENU_LOOKED_AT_AGAIN,
                refresh,
            );
        } else {
            fill_menu(app, &ordered, rows::summary(&snapshots), shows, now);
        }
        settings_pages::fill_settings_window(app);
        let listed = projects_window::fill(app, now);
        show_widget(app, shows);
        (heard, reads::due_usage_read(app, now), listed)
    });
    let (heard, usage_read, listed) = steps;
    for note in &heard.notes {
        log_event(note);
    }
    projects_window::start(listed);
    reads::run_transcript_steps(heard.transcripts);
    reads::run_resource_steps(heard.resources);
    if heard.reads_records {
        records::read();
    }
    reads::run_sweep(usage_read);
}

#[derive(Default)]
struct Clock {
    /// Ticks once a second while a row shows a time; stopped when there is none.
    seconds: Timer,
    /// With that stopped, wakes once for the moment the menu's limits say something else.
    limits_change: Timer,
    /// Looks again whether the icon's menu has closed, to bring its lines up to date.
    menu_closed: Timer,
}

/// How soon a menu found open is looked at again.
const MENU_LOOKED_AT_AGAIN: Duration = Duration::from_millis(250);

/// The clock runs while a row shows a time, shown or not, and while a hidden run has a row: it
/// also retires closed rows.
///
/// Without it the limits in the icon's menu are looked at once more, when their words change.
fn run_the_clock(app: &App, now: Moment) {
    app.clock.limits_change.stop();
    if app.engine.snapshots().is_empty() {
        app.clock.seconds.stop();
        if let Some(wait) = reads::limits_change_in(app, now) {
            app.clock
                .limits_change
                .start(slint::TimerMode::SingleShot, wait, refresh);
        }
    } else if !app.clock.seconds.running() {
        app.clock
            .seconds
            .start(slint::TimerMode::Repeated, Duration::from_secs(1), refresh);
    }
}

/// What the widget says with no rows: that there are no sessions, or, when nothing can report to
/// the app, the sentence that says so and the button to connect an agent. The hooks' files are
/// read again each time: another program may have changed them, and this is the one time the
/// sentence shows.
fn fill_empty_widget(app: &App) {
    let asks = app.tooling.complaint(app.settings.values());
    app.widget
        .set_empty_text(asks.unwrap_or(NO_ACTIVE_SESSIONS).into());
    app.widget.set_asks_to_connect(asks.is_some());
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

/// The sessions where the widget has their rows.
fn ordered_sessions(app: &App) -> Vec<SessionSnapshot> {
    app.ids
        .iter()
        .filter_map(|id| app.engine.snapshot(id).cloned())
        .collect()
}

/// The icon's menu, which lists `ordered`, and its tooltip, `summary`.
///
/// Not called while the menu is on the screen. Any change here makes Slint build the menu anew,
/// and it looks the chosen line up by its place in the menu as it is then: a session that came
/// meanwhile would turn a click on Quit into one on the line above it.
fn fill_menu(
    app: &mut App,
    ordered: &[SessionSnapshot],
    summary: String,
    shows: bool,
    now: Moment,
) {
    app.tray.set_summary(summary.into());
    app.tray
        .set_usage_line(rows::menu_text(&reads::menu_limits(app, now)).into());
    app.tray.set_widget_line(
        virtual_key_shortcut::menu_line(widget_line_title(shows), app.shortcuts.active().as_ref())
            .into(),
    );
    let lines = rows::menu_lines(ordered, &app.settings, click::can_end);
    app.menu_ids = lines.iter().map(|line| line.session_id.clone()).collect();
    let menu: Vec<MenuLine> = lines
        .iter()
        .map(|line| MenuLine {
            title: rows::menu_text(&line.title).into(),
            enabled: line.is_enabled,
        })
        .collect();
    app.tray.set_sessions(ModelRc::new(VecModel::from(menu)));
    let (figure, machine) = reads::tray_resources(&app.settings, app.resources.report());
    app.tray.set_figure(figure.into());
    app.tray.set_machine_line(machine.into());
}

/// The icon's sphere, painted again only when its marks or the taskbar's shade changed.
fn paint_icon(app: &mut App, ordered: &[SessionSnapshot], look: &Look, taskbar_dark: bool) {
    let cells = rows::icon_cells(ordered, &app.settings, look);
    if app.painted.as_ref() != Some(&(cells.clone(), taskbar_dark)) {
        let ink = app.settings.theme.timing.menu_bar.empty_mark;
        app.tray.set_sphere(sphere(&cells, taskbar_dark, ink));
        app.painted = Some((cells, taskbar_dark));
    }
}

fn now() -> Moment {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Moment::from_unix_nanoseconds(i64::try_from(since.as_nanos()).unwrap_or(i64::MAX))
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
