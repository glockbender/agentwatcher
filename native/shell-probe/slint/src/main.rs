//! Shell probe, variant 2: Slint 1.19 on its winit backend. The widget, the notification-area
//! icon and the settings page are in `ui/probe.slint`; this file wires them together and adds
//! what Slint does not say: a widget window that never takes focus. See
//! `docs/windows-shell-probe.md` for what is measured and how.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("shell-probe-slint runs on Windows only");

use std::cell::Cell;
use std::io::Write as _;
use std::rc::Rc;

use slint::winit_030::winit;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

slint::include_modules!();

thread_local! {
    /// Set while the widget is constructed: the attribute hook is global, and it runs when the
    /// component creates its window adapter, not when the window is shown.
    static CREATING_WIDGET: Cell<bool> = const { Cell::new(false) };
}

fn rows() -> ModelRc<Row> {
    let row = |elapsed: &str, lamp: u32, hollow, title: &str, extras: &str| Row {
        elapsed: elapsed.into(),
        lamp: slint::Color::from_argb_encoded(0xFF00_0000 | lamp),
        hollow,
        title: title.into(),
        extras: extras.into(),
    };
    ModelRc::new(VecModel::from(vec![
        row("1m", 0xF2A33A, false, "Review the release notes", ""),
        row("6m", 0xE5534B, false, "Refactor the ingress", ""),
        row(
            "12s",
            0x7EE35F,
            false,
            "Fix the flaky login test",
            "1  1  82k",
        ),
        row("30s", 0x5FE3E0, false, "Plan the search index", ""),
        row("2m", 0x8EC5E0, false, "Migrate billing to v2", "1"),
        row("4m", 0xD0D0D0, false, "Update dependencies", "63%"),
        row("1h", 0xB0857A, true, "Tidy the changelog", ""),
    ]))
}

const FOOTER: &str = "Claude  \u{b7}  5h 23% till 07:46  \u{b7}  7d 41% till Tue";
const SUMMARY: &str = "4 working \u{b7} 2 waiting \u{b7} 1 idle";

/// The same orb as the Win32 variant, as straight RGBA.
fn sphere() -> Image {
    let size = 32u32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let r = size as f32 / 2.0;
    for (i, px) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % size) as f32, (i as u32 / size) as f32);
        let (dx, dy) = (x + 0.5 - r, y + 0.5 - r);
        let d = (dx * dx + dy * dy).sqrt();
        let coverage = (r - d).clamp(0.0, 1.0);
        let light = (1.0 - ((dx + r * 0.35).powi(2) + (dy + r * 0.35).powi(2)).sqrt() / (r * 1.6))
            .clamp(0.0, 1.0);
        *px = Rgba8Pixel {
            r: (60.0 + 140.0 * light) as u8,
            g: (190.0 + 60.0 * light) as u8,
            b: (90.0 + 120.0 * light) as u8,
            a: (coverage * 255.0) as u8,
        };
    }
    Image::from_rgba8(buffer)
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    let exit_file = args
        .iter()
        .position(|a| a == "--exit-after-paint")
        .and_then(|i| args.get(i + 1).cloned());
    let open_settings = args.iter().any(|a| a == "--settings");

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes| {
            if CREATING_WIDGET.with(Cell::get) {
                use winit::platform::windows::WindowAttributesExtWindows;
                // `with_active(false)` makes only the first show non-activating; the style
                // below covers every later show and every click.
                attributes.with_active(false).with_skip_taskbar(true)
            } else {
                attributes
            }
        })
        .select()?;

    let rows = rows();
    CREATING_WIDGET.with(|c| c.set(true));
    let widget = Widget::new();
    CREATING_WIDGET.with(|c| c.set(false));
    let widget = widget?;
    widget.set_rows(rows.clone());
    widget.set_footer(FOOTER.into());

    let weak = widget.as_weak();
    widget.on_drag_by(move |dx, dy| {
        let Some(widget) = weak.upgrade() else { return };
        let window = widget.window();
        let scale = window.scale_factor();
        let at = window.position();
        window.set_position(slint::PhysicalPosition::new(
            at.x + (dx * scale) as i32,
            at.y + (dy * scale) as i32,
        ));
    });

    // The window exists only once the event loop runs; style it as soon as it is set up.
    // The software renderer has no rendering notifier: there the first turn of the event loop
    // stands in for it, and the startup it reports is the window shown, not the frame drawn.
    let styled = Rc::new(Cell::new(false));
    let weak = widget.as_weak();
    let first_setup = {
        let styled = styled.clone();
        move |widget: &Widget| {
            if !styled.get() && no_activate::apply(widget.window()) {
                styled.set(true);
            }
            styled.get()
        }
    };
    let exit = exit_file.clone();
    let setup = first_setup.clone();
    let notifier = widget
        .window()
        .set_rendering_notifier(move |state, _| match state {
            slint::RenderingState::RenderingSetup => {
                if let Some(widget) = weak.upgrade() {
                    setup(&widget);
                }
            }
            slint::RenderingState::AfterRendering => {
                if let Some(path) = &exit {
                    first_frame_done(path);
                }
            }
            _ => {}
        });
    let fallback = Rc::new(slint::Timer::default());
    if notifier.is_err() {
        let weak = widget.as_weak();
        let timer = Rc::downgrade(&fallback);
        fallback.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(1),
            move || {
                let Some(widget) = weak.upgrade() else { return };
                if first_setup(&widget) {
                    // Nothing may tick while the widget rests.
                    if let Some(timer) = timer.upgrade() {
                        timer.stop();
                    }
                    if let Some(path) = &exit_file {
                        first_frame_done(path);
                    }
                }
            },
        );
    }

    // Top right of the primary work area.
    let work = no_activate::work_area();
    let scale = 1.0_f32.max(no_activate::system_scale());
    widget.window().set_position(slint::PhysicalPosition::new(
        work.0 - ((380.0 + 24.0) * scale) as i32,
        work.1 + (24.0 * scale) as i32,
    ));
    widget.show()?;

    let settings: Rc<Cell<Option<SettingsWindow>>> = Rc::new(Cell::new(None));
    let tray = Tray::new()?;
    tray.set_sphere(sphere());
    tray.set_summary(SUMMARY.into());
    tray.set_rows(rows);

    let (w, t) = (widget.as_weak(), tray.as_weak());
    let toggle = move || {
        let (Some(widget), Some(tray)) = (w.upgrade(), t.upgrade()) else {
            return;
        };
        let shown = widget.window().is_visible();
        if shown {
            let _ = widget.hide();
        } else {
            let _ = widget.show();
        }
        tray.set_widget_shown(!shown);
    };
    tray.on_toggle_widget(toggle);

    let open = {
        let settings = settings.clone();
        let w = widget.as_weak();
        move || {
            let window = match settings.take() {
                Some(window) => window,
                None => {
                    let Ok(window) = SettingsWindow::new() else {
                        return;
                    };
                    let w = w.clone();
                    let s = window.as_weak();
                    window.on_changed(move || {
                        let (Some(widget), Some(s)) = (w.upgrade(), s.upgrade()) else {
                            return;
                        };
                        widget.set_show_elapsed(s.get_show_elapsed());
                        widget.set_show_extras(s.get_show_extras());
                        widget.set_show_footer(s.get_show_footer());
                        widget.set_on_top(s.get_on_top());
                        if let Ok(n) = s.get_max_rows().parse::<i32>()
                            && (1..=7).contains(&n)
                        {
                            widget.set_max_rows(n);
                        }
                    });
                    window
                }
            };
            let _ = window.show();
            settings.set(Some(window));
        }
    };
    tray.on_open_settings(open.clone());
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    tray.show()?;

    if open_settings {
        open();
    }
    slint::run_event_loop_until_quit()
}

/// With `--exit-after-paint <file>`, appends the milliseconds from process creation to the
/// first frame of the widget, then quits.
fn first_frame_done(path: &str) {
    thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
    if DONE.with(|d| d.replace(true)) {
        return;
    }
    let ms = no_activate::millis_since_process_start();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{ms:.1}");
    }
    let _ = slint::quit_event_loop();
}

/// The part Slint does not cover: the window styles that keep the widget from taking focus.
#[cfg(windows)]
mod no_activate {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, MA_NOACTIVATE, SPI_GETWORKAREA, STYLESTRUCT,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowLongPtrW, SetWindowPos,
        SystemParametersInfoW, WM_MOUSEACTIVATE, WM_STYLECHANGING, WS_EX_APPWINDOW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    /// winit recomputes the extended style whenever one of its window flags changes (topmost,
    /// visibility, ...), which drops any bit it does not know. So the window is subclassed: the
    /// bits are put back on every `WM_STYLECHANGING`, and a click answers `MA_NOACTIVATE`.
    /// False while the window does not exist yet.
    pub fn apply(window: &slint::Window) -> bool {
        let slint_handle = window.window_handle();
        let Ok(handle) = slint_handle.window_handle() else {
            return false;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return false;
        };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            // Goes through WM_STYLECHANGING, which adds the bits.
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        true
    }

    const SUBCLASS_ID: usize = 0x4157;

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_STYLECHANGING if wparam.0 as i32 == GWL_EXSTYLE.0 => {
                let style = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
                style.styleNew =
                    (style.styleNew | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
            }
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    pub fn work_area() -> (i32, i32) {
        let mut work = RECT::default();
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        (work.right, work.top)
    }

    pub fn system_scale() -> f32 {
        unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0 }
    }

    pub fn millis_since_process_start() -> f64 {
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe {
            let _ = GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            );
            let now = GetSystemTimePreciseAsFileTime();
            (ticks(now) - ticks(created)) as f64 / 10_000.0
        }
    }
}
