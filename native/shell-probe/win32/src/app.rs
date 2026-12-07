//! Process start, shared state, the message loop and the startup measurement.

use std::cell::{Cell, RefCell};
use std::io::Write as _;

use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, IsDialogMessageW, MSG, PostQuitMessage, TranslateMessage,
};

/// What the settings page changes and the widget reads.
#[derive(Clone, Copy)]
pub struct Settings {
    pub show_elapsed: bool,
    pub show_extras: bool,
    pub show_footer: bool,
    pub on_top: bool,
    pub max_rows: usize,
}

thread_local! {
    pub static SETTINGS: Cell<Settings> = const { Cell::new(Settings {
        show_elapsed: true,
        show_extras: true,
        show_footer: true,
        on_top: true,
        max_rows: 7,
    }) };
    pub static SETTINGS_WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static EXIT_AFTER_PAINT: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn settings() -> Settings {
    SETTINGS.with(Cell::get)
}

pub fn update_settings(change: impl FnOnce(&mut Settings)) {
    let mut s = settings();
    change(&mut s);
    SETTINGS.with(|c| c.set(s));
    crate::widget::settings_changed();
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let exit_file = args
        .iter()
        .position(|a| a == "--exit-after-paint")
        .and_then(|i| args.get(i + 1).cloned());
    EXIT_AFTER_PAINT.with(|e| *e.borrow_mut() = exit_file);
    let open_settings = args.iter().any(|a| a == "--settings");
    let show_menu = args.iter().any(|a| a == "--show-menu");

    unsafe {
        // Fails only when a manifest already set the same awareness; both are fine.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .expect("COM init");
    }

    crate::widget::create();
    crate::tray::create();
    if open_settings {
        crate::settings::open();
    }
    first_frame_done();
    if show_menu {
        crate::tray::open_menu_later();
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if let Some(dialog) = SETTINGS_WINDOW.with(Cell::get)
                && IsDialogMessageW(dialog, &msg).as_bool()
            {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    crate::tray::remove();
}

pub fn quit() {
    unsafe { PostQuitMessage(0) };
}

/// With `--exit-after-paint <file>`, appends the milliseconds from process creation to the
/// moment the widget is on screen and the icon is in the notification area, then quits.
fn first_frame_done() {
    let Some(path) = EXIT_AFTER_PAINT.with(|e| e.borrow().clone()) else {
        return;
    };
    let ms = millis_since_process_start();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{ms:.1}");
    }
    quit();
}

fn millis_since_process_start() -> f64 {
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
        .expect("process times");
        let now = GetSystemTimePreciseAsFileTime();
        (ticks(now) - ticks(created)) as f64 / 10_000.0
    }
}
