//! Shell probe, variant 1: plain Win32 with drawing of its own (Direct2D and DirectWrite).
//!
//! Three things the Windows shell needs most: a widget window that stays on top and never takes
//! focus, a notification-area icon with a menu, and one settings page. See
//! `docs/windows-shell-probe.md` for what is measured and how.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod rows;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod widget;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("shell-probe-win32 runs on Windows only");
    std::process::exit(2);
}
