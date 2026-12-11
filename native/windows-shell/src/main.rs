//! Agent Watch on Windows: the shell on Slint (ADR-0034) over `agent_watch_core` and
//! `agent_watch_windows`. The rules stay in the core; this package draws and wires.
//!
//! So far: the hook channel feeds the core's session engine, the widget shows a row for each
//! session (step 5.3 of `docs/windows-plan.md`), and the icon in the notification area says how
//! many sessions are in which state and quits. The widget never takes focus. An agent's process
//! is watched, and its end closes the session.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("agent-watch-windows-shell builds on Windows only");

mod click;
mod rows;
mod system;

#[allow(
    clippy::all,
    clippy::pedantic,
    reason = "Slint generates this module; its lints are Slint's"
)]
mod ui {
    slint::include_modules!();
}

use std::cell::{Cell, RefCell};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_watch_core::event::normalize_request;
use agent_watch_core::menu::NO_ACTIVE_SESSIONS;
use agent_watch_core::widget_row::RowLayout;
use agent_watch_core::widget_settings::DEFAULT_CLOSED_SESSION_RETENTION;
use agent_watch_core::wire::{AgentSource, HookIngressRequest, SessionClientKind, control};
use agent_watch_core::{Moment, SessionOrdering, SessionSnapshot, SessionStateEngine};
use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};
use agent_watch_windows::channel::{ListenError, Received, Server, channel_endpoint};
use slint::winit_030::winit;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, VecModel};

use ui::{Row, Tray, Widget};

/// A debug build listens on the channel of `AGENT_WATCH_SUPPORT_DIR`, as the sender does, so it
/// runs beside an installed copy.
const DEBUG: bool = cfg!(debug_assertions);

thread_local! {
    /// Set while the widget is constructed: the attribute hook is global, and it runs when the
    /// component creates its window adapter, not when the window is shown.
    static CREATING_WIDGET: Cell<bool> = const { Cell::new(false) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

struct App {
    engine: SessionStateEngine,
    ordering: SessionOrdering,
    layout: RowLayout,
    widget: Widget,
    tray: Tray,
    /// Ticks once a second while a row shows a time; stopped when there is none.
    clock: Timer,
    styled: bool,
    /// Asked for by the icon's menu or a second copy: the widget then stays when it has no
    /// rows, saying so, as the widget on macOS does once it is shown.
    revealed: bool,
    /// The agents' processes, watched for their end by session.
    exits: ExitWatcher,
    /// The sessions of the rows on the screen, in their order: what a click's index names.
    ids: Vec<String>,
}

/// A click on the row at `index`, as the row stood when it was drawn. No borrow of the app is
/// held while the window is raised: Windows may send this thread's windows messages meanwhile.
fn click_row(index: i32) {
    let session = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        let id = app.ids.get(usize::try_from(index).ok()?)?;
        app.engine.snapshot(id).cloned()
    });
    let Some(session) = session else {
        return;
    };
    let mut clicker = click::Clicker::new(|session_id: &str| {
        APP.with(|app| {
            app.borrow_mut()
                .as_mut()?
                .engine
                .mark_terminal_closed(session_id)
        })
    });
    // The core's question about ending an agent has no dialog to go to yet: nothing is done.
    let _ = clicker.click(&session);
    refresh();
}

/// Shows the widget, with no rows too: Swift's `revealExistingInstance`.
fn reveal() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().as_mut() {
            app.revealed = true;
        }
    });
    refresh();
}

fn main() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes| {
            if CREATING_WIDGET.with(Cell::get) {
                use winit::platform::windows::WindowAttributesExtWindows;
                // `with_active(false)` covers only the first show; `system::never_activate`
                // covers every later one and every click.
                attributes.with_active(false).with_skip_taskbar(true)
            } else {
                attributes
            }
        })
        .select()?;

    // The channel first, so a second copy leaves before it has made a window or an icon: it asks
    // the copy holding the channel to show its widget (ADR-0047). The channel's thread hands each
    // request to the event loop, which runs them once the app below exists; the engine lives
    // there alone.
    let Some(name) = channel_endpoint(DEBUG) else {
        return Ok(());
    };
    let server = Server::start(&name, |received| {
        if let Received::Message(bytes) = received {
            let _ = slint::invoke_from_event_loop(move || receive(&bytes));
        }
    });
    let _server = match server {
        Ok(server) => server,
        Err(ListenError::NameTaken) => {
            agent_watch_sender::request_reveal_existing_instance(&name);
            return Ok(());
        }
        Err(_) => return Ok(()),
    };

    CREATING_WIDGET.with(|creating| creating.set(true));
    let widget = Widget::new();
    CREATING_WIDGET.with(|creating| creating.set(false));
    let widget = widget?;
    widget.set_empty_text(NO_ACTIVE_SESSIONS.into());
    let moved = widget.as_weak();
    widget.on_drag_by(move |dx, dy| {
        let Some(widget) = moved.upgrade() else {
            return;
        };
        let window = widget.window();
        let scale = window.scale_factor();
        let at = window.position();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a drag of a few pixels, rounded to whole pixels"
        )]
        window.set_position(slint::PhysicalPosition::new(
            at.x + (dx * scale).round() as i32,
            at.y + (dy * scale).round() as i32,
        ));
    });
    widget.on_row_clicked(click_row);
    place_top_right(&widget);

    let tray = Tray::new()?;
    tray.set_sphere(sphere());
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    tray.on_show_widget(reveal);
    tray.show()?;

    APP.with(|app| {
        *app.borrow_mut() = Some(App {
            engine: SessionStateEngine::new(),
            ordering: SessionOrdering::new(),
            layout: RowLayout::standard(),
            widget,
            tray,
            clock: Timer::default(),
            styled: false,
            revealed: false,
            // Each end is told on a thread of the system's pool and handed to the event loop,
            // where the engine lives.
            exits: ExitWatcher::new(|session_id| {
                let session_id = session_id.to_owned();
                let _ = slint::invoke_from_event_loop(move || agent_exited(&session_id));
            }),
            ids: Vec::new(),
        });
    });
    refresh();
    slint::run_event_loop_until_quit()
}

/// One request off the channel: a second copy asking for the widget, or a hook's request, read,
/// made an event by the core and given to the engine. A request the core does not take changes
/// nothing.
fn receive(bytes: &[u8]) {
    let Ok(request) = HookIngressRequest::from_message(bytes) else {
        return;
    };
    if control::is_reveal_existing_instance(&request) {
        reveal();
        return;
    }
    let Ok(event) = normalize_request(&request, now()) else {
        return;
    };
    let changed = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return false;
        };
        let Ok(change) = app.engine.receive(&event) else {
            return false;
        };
        for departure in &change.rows_that_left {
            app.exits.unwatch(departure.row.id());
        }
        if let Some(row) = &change.row {
            app.watch_agent(row);
        }
        true
    });
    if changed {
        refresh();
    }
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
        if self.exits.watch(row.id(), process_id) == Watch::Gone {
            self.engine.mark_session_closed(row.id(), now());
        }
    }
}

/// The agent's process ended: its session is closed, and its row leaves after the retention.
/// A refusal to watch is no end, so only a real one comes here (`ExitWatcher`).
fn agent_exited(session_id: &str) {
    let changed = APP.with(|app| {
        app.borrow_mut()
            .as_mut()
            .is_some_and(|app| app.engine.mark_session_closed(session_id, now()).is_some())
    });
    if changed {
        refresh();
    }
}

/// Puts the engine's sessions on the screen: the rows, the icon's summary, whether the widget
/// shows at all and whether the clock ticks.
fn refresh() {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        let now = now();
        // A closed session's row goes after the retention, as on macOS; the settings' choice
        // comes with the settings, until then the default.
        for gone in app.engine.remove_expired_closed_sessions(
            now,
            Duration::from_secs_f64(DEFAULT_CLOSED_SESSION_RETENTION),
        ) {
            app.exits.unwatch(&gone);
        }
        let sessions = app.engine.snapshots().values();
        let views = rows::rows(sessions, &mut app.ordering, &app.layout, now);
        app.tray
            .set_summary(rows::summary(app.engine.snapshots().values()).into());
        let model: Vec<Row> = views
            .iter()
            .map(|view| Row {
                elapsed: view.elapsed.as_str().into(),
                lamp: slint::Color::from_argb_encoded(0xFF00_0000 | view.lamp),
                title: view.title.as_str().into(),
                spoken: view.spoken.as_str().into(),
            })
            .collect();
        app.widget.set_rows(ModelRc::new(VecModel::from(model)));
        app.ids = views.iter().map(|view| view.id.clone()).collect();
        if views.is_empty() {
            app.clock.stop();
            if !app.revealed {
                let _ = app.widget.hide();
                return;
            }
        }
        if !app.widget.window().is_visible() {
            let _ = app.widget.show();
        }
        if !app.styled {
            app.styled = system::never_activate(app.widget.window());
        }
        if !views.is_empty() && !app.clock.running() {
            app.clock
                .start(slint::TimerMode::Repeated, Duration::from_secs(1), refresh);
        }
    });
}

fn now() -> Moment {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Moment::from_unix_nanoseconds(i64::try_from(since.as_nanos()).unwrap_or(i64::MAX))
}

/// Top right of the primary work area, 24 logical pixels in from the corner.
fn place_top_right(widget: &Widget) {
    let (right, top) = system::work_area_top_right();
    let scale = system::system_scale().max(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a margin and the widget's width in whole pixels"
    )]
    widget.window().set_position(slint::PhysicalPosition::new(
        right - ((380.0 + 24.0) * scale).round() as i32,
        top + (24.0 * scale).round() as i32,
    ));
}

/// The icon: a lit sphere, until the core's icon is drawn here (step 5.4).
fn sphere() -> Image {
    const SIZE: u32 = 32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(SIZE, SIZE);
    let radius = 16.0_f32;
    for (index, pixel) in (0_u16..).zip(buffer.make_mut_slice().iter_mut()) {
        let x = f32::from(index % 32) + 0.5 - radius;
        let y = f32::from(index / 32) + 0.5 - radius;
        let coverage = (radius - x.hypot(y)).clamp(0.0, 1.0);
        let light =
            (1.0 - (x + radius * 0.35).hypot(y + radius * 0.35) / (radius * 1.6)).clamp(0.0, 1.0);
        let byte = |value: f32| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to a byte's range first"
            )]
            let byte = value.clamp(0.0, 255.0) as u8;
            byte
        };
        *pixel = Rgba8Pixel {
            r: byte(60.0 + 140.0 * light),
            g: byte(190.0 + 60.0 * light),
            b: byte(90.0 + 120.0 * light),
            a: byte(coverage * 255.0),
        };
    }
    Image::from_rgba8(buffer)
}
