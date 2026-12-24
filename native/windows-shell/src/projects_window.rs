//! The Projects & Recent window on the screen: opening it from the icon's menu, the beacon or a
//! link, its clicks, and the threads its reads run on. What it shows is `src/projects.rs`'s.

use std::time::Duration;

use agent_watch_core::Moment;
use agent_watch_core::project_catalog::CatalogFilter;
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::session_reach::{self, SessionClick};
use agent_watch_core::supervisor_log;
use agent_watch_core::wire::AgentSource;
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};

use crate::projects::{self, CatalogRead, OpenChat, ProfilesRead, Source};
use crate::settings_pages::open_settings;
use crate::ui::ProjectsWindow;
use crate::{APP, App, click_session, log_event, now, refresh, system};

/// The reads a drawing of the window asked for, started once the app is free again.
#[derive(Default)]
pub struct Reads {
    catalog: Option<CatalogRead>,
    profiles: Option<ProfilesRead>,
}

/// The icon's `Projects & Recent…`: every recent chat.
pub fn show_projects() {
    open(CatalogFilter::All, None);
}

/// The chats waiting for a reply, on the screen that holds the point `at` when there is one: the
/// beacon's own. The window then stands over every other until it loses the foreground, as
/// Swift's floats, since a full-screen window may cover that screen.
pub fn show_waiting(at: Option<(i32, i32)>) {
    open(CatalogFilter::Waiting, at);
}

fn open(filter: CatalogFilter, at: Option<(i32, i32)>) {
    let made = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        if app.projects_window.is_none() {
            let window = ProjectsWindow::new().ok()?;
            projects::label(&window);
            wire(&window);
            app.projects_window = Some(window);
        }
        app.projects.show_recent(filter);
        app.projects.ask_refresh();
        app.projects_window.as_ref().map(ComponentHandle::as_weak)
    });
    let Some(window) = made.and_then(|weak| weak.upgrade()) else {
        return;
    };
    let _ = window.show();
    refresh();
    bring_forward(
        &window,
        filter == CatalogFilter::Waiting,
        at,
        MAKING_ATTEMPTS,
    );
}

/// How many times, 20 ms apart, a window not made yet is looked at again: two seconds.
const MAKING_ATTEMPTS: u8 = 100;

/// Gives the window the foreground, on the screen that holds `at`, over every other window when it
/// `floats`. Slint makes the system's window at the event loop's next turn after the first `show`,
/// not in it (Measured on Windows 10.0.22621): until then there is nothing to put anywhere.
fn bring_forward(window: &ProjectsWindow, floats: bool, at: Option<(i32, i32)>, attempts: u8) {
    if !window.window().has_winit_window() {
        let weak = window.as_weak();
        if attempts > 0 {
            slint::Timer::single_shot(Duration::from_millis(20), move || {
                if let Some(window) = weak.upgrade() {
                    bring_forward(&window, floats, at, attempts - 1);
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

fn wire(window: &ProjectsWindow) {
    window.on_open_settings(open_settings);
    window.on_refresh(|| {
        change(|app| {
            app.projects.ask_refresh();
            app.projects.reload_profiles();
        });
    });
    window.on_place_chosen(|index| {
        with_index(index, |app, index| app.projects.choose_place(index));
    });
    window.on_filter_chosen(|index| {
        with_index(index, |app, index| app.projects.choose_filter(index));
    });
    window.on_searched(|text| change(|app| app.projects.search(&text)));
    window.on_chat_chosen(chat_chosen);
    window.on_chat_reset(|index| {
        let mut reset = None;
        with_index(index, |app, index| {
            let Some(id) = app.projects.chat_at(index).map(str::to_owned) else {
                return;
            };
            let engine = &mut app.engine;
            app.waiting.reset_beacon(&id, |id| {
                reset = engine.reset_codex_question_beacon(id, now());
            });
        });
        if let Some(session) = reset {
            log_event(&supervisor_log::beacon_reset_note(&session));
        }
    });
    window.window().on_close_requested(|| {
        APP.with(|app| {
            if let Some(app) = app.borrow_mut().as_mut() {
                app.projects.close();
            }
        });
        slint::CloseRequestResponse::HideWindow
    });
    // Coming forward it reads the disk again, as Swift's `windowDidBecomeKey`; losing the
    // foreground it stands among the other windows again. Handed to the event loop: Windows may
    // tell of either while the app is being changed.
    let sinking = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::Focused(is_focused) = event {
            let is_focused = *is_focused;
            let window = sinking.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if is_focused {
                    change(|app| app.projects.ask_refresh());
                } else if let Some(window) = window.upgrade() {
                    system::sink_window(window.window());
                }
            });
        }
        EventResult::Propagate
    });
}

/// `Reset Beacon` in the beacon's own menu: forgets the open Codex questions of every waiting chat.
/// Any other wait stays.
pub fn reset_every_beacon() {
    let mut reset = Vec::new();
    change(|app| {
        for id in app.waiting.resettable_ids() {
            reset.extend(app.engine.reset_codex_question_beacon(&id, now()));
        }
    });
    for session in &reset {
        log_event(&supervisor_log::beacon_reset_note(session));
    }
}

/// Changes the app and draws it again.
fn change(act: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            act(app);
        }
    });
    refresh();
}

fn with_index(index: i32, act: impl FnOnce(&mut App, usize)) {
    if let Ok(index) = usize::try_from(index) {
        change(|app| act(app, index));
    }
}

/// A click on the chat drawn at `index`: a waiting chat is reached as a line of the icon's menu
/// is, any other by its desktop client's link.
fn chat_chosen(index: i32) {
    let picked = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let id = app
            .projects
            .chat_at(usize::try_from(index).ok()?)?
            .to_owned();
        Some((id, app.projects.shows_waiting_chats()))
    });
    match picked {
        Some((id, true)) => open_waiting(&id),
        Some((id, false)) => open_chat(&id),
        None => {}
    }
}

fn open_waiting(id: &str) {
    let session = APP.with(|app| {
        let app = app.borrow();
        app.as_ref()?.engine.snapshot(id).cloned()
    });
    // With no borrow held: raising a window may send this thread's windows messages.
    let was_raised = click_session(id, |clicker| {
        session_reach::menu_click(session.as_ref(), clicker)
    }) == SessionClick::Raised;
    change(|app| app.waiting.open(id, |_| was_raised));
}

fn open_chat(id: &str) {
    let chat = APP.with(|app| app.borrow().as_ref()?.projects.open(id));
    if let Some(chat) = chat {
        find_link(chat);
    }
}

/// Asks where the chat is now, on a thread of its own.
fn find_link(chat: OpenChat) {
    let started = std::thread::Builder::new()
        .name("chat link".into())
        .spawn(move || {
            let link = chat.link();
            let _ = slint::invoke_from_event_loop(move || link_found(&chat, link.as_deref()));
        });
    drop(started);
}

/// The chat's link was asked again after the click: it is opened, unless the window has closed. A
/// chat that got a new process meanwhile is looked for once more under that one.
fn link_found(chat: &OpenChat, link: Option<&str>) {
    let is_open = APP.with(|app| {
        app.borrow()
            .as_ref()
            .is_some_and(|app| app.projects.still_open(chat))
    });
    if !is_open {
        return;
    }
    let was_opened = link.map(system::open_address);
    let mut again = None;
    change(|app| again = app.projects.finish_open(chat, was_opened));
    if let Some(chat) = again {
        find_link(chat);
    }
}

/// The window, while it is open, as the app now is.
pub fn fill(app: &mut App, now: Moment) -> Reads {
    let Some(window) = app
        .projects_window
        .as_ref()
        .filter(|window| window.window().is_visible())
    else {
        return Reads::default();
    };
    let sessions: Vec<SessionSnapshot> = app.engine.snapshots().values().cloned().collect();
    let folders = app.tooling.folders(app.settings.values());
    let source = Source {
        claude: folders.folders(AgentSource::Claude).cloned().collect(),
        codex: folders.folders(AgentSource::Codex).cloned().collect(),
        reads_transcripts: app.settings.transcript_poll.is_some(),
    };
    let reads = Reads {
        catalog: app.projects.update(&sessions, source),
        profiles: app.projects.due_profiles(&sessions),
    };
    app.projects.draw(
        window,
        &sessions,
        &app.waiting,
        app.engine.usage_limits(AgentSource::Claude),
        now,
    );
    reads
}

/// Starts the reads on threads of their own.
pub fn start(reads: Reads) {
    if let Some(read) = reads.catalog {
        let not_run = read.not_run();
        let started = std::thread::Builder::new()
            .name("project folders".into())
            .spawn(move || {
                let found = read.run();
                let _ = slint::invoke_from_event_loop(move || {
                    finish(|app| app.projects.finish_read(&found));
                });
            });
        if started.is_err() {
            finish(|app| app.projects.finish_read(&not_run));
        }
    }
    if let Some(read) = reads.profiles {
        let started = std::thread::Builder::new()
            .name("codex quotas".into())
            .spawn(move || {
                let found = read.run();
                let _ = slint::invoke_from_event_loop(move || {
                    finish(|app| app.projects.finish_profiles(found));
                });
            });
        if started.is_err() {
            finish(|app| app.projects.profiles_not_run());
        }
    }
}

fn finish(take: impl FnOnce(&mut App) -> bool) {
    let changed = APP.with(|app| app.borrow_mut().as_mut().is_some_and(take));
    if changed {
        refresh();
    }
}
