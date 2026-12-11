//! What Slint does not say about the widget's window, asked of Win32: the one place of the
//! package allowed `unsafe`, as in `windows-app`.
//!
//! winit recomputes the extended style whenever one of its window flags changes (topmost,
//! visibility), which drops any bit it does not know. So the widget's window is subclassed: the
//! bits that keep it from taking focus are put back on every `WM_STYLECHANGING`, and a click
//! answers `MA_NOACTIVATE` (measured in the probe, `docs/windows-shell-probe.md`).
#![expect(
    unsafe_code,
    reason = "Win32 is reached only through unsafe calls; this module keeps them in one place"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindow, MA_NOACTIVATE,
    SPI_GETWORKAREA, STYLESTRUCT, SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, WM_MOUSEACTIVATE, WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

const SUBCLASS_ID: usize = 0x4157;

/// Keeps the window from ever taking focus. False while the window does not exist yet.
pub fn never_activate(window: &slint::Window) -> bool {
    let handle = window.window_handle();
    let Ok(handle) = handle.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as HWND;
    // SAFETY: `hwnd` is the live window Slint just handed out, on the thread that owns it; the
    // subclass procedure lives for the whole program.
    unsafe {
        if SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) == 0 {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, never_active_style(style));
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    true
}

/// The extended style with the bits that keep a window from taking focus and off the taskbar.
fn never_active_style(style: isize) -> isize {
    let add = isize::try_from(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).unwrap_or(0);
    let remove = isize::try_from(WS_EX_APPWINDOW).unwrap_or(0);
    (style | add) & !remove
}

/// The `int` index of `WM_STYLECHANGING`, from the low 32 bits of its `WPARAM`.
fn style_index(wparam: WPARAM) -> i32 {
    u32::try_from(wparam & 0xFFFF_FFFF)
        .unwrap_or(0)
        .cast_signed()
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => return LRESULT::try_from(MA_NOACTIVATE).unwrap_or(3),
        // `GWL_EXSTYLE` is negative (-20), and a `WPARAM` is wider than the `int` it was: only
        // the low 32 bits are compared, whichever way the rest was filled.
        WM_STYLECHANGING if style_index(wparam) == GWL_EXSTYLE && lparam != 0 => {
            // SAFETY: for `GWL_EXSTYLE` the system passes a valid `STYLESTRUCT` to change.
            let style = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
            style.styleNew =
                (style.styleNew | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        }
        _ => {}
    }
    // SAFETY: the arguments are the ones the system gave this procedure.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Brings `window` to the front, restored if it was minimized, when it is still the window of
/// `process_id`: a handle is a fact of the moment, and another window may have it now. False when
/// it is not, or when Windows keeps the foreground from this process. Windows gives the
/// foreground only to the process that received the last input, which a click on the widget is;
/// nothing here works around a refusal.
pub fn raise_window(window: isize, process_id: u32) -> bool {
    let hwnd = window as HWND;
    let mut owner = 0_u32;
    // SAFETY: the calls take a handle by value and check it themselves; a stale one answers zero.
    unsafe {
        if IsWindow(hwnd) == 0
            || GetWindowThreadProcessId(hwnd, &raw mut owner) == 0
            || owner != process_id
        {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd) != 0
    }
}

/// Whether the taskbar is dark: `SystemUsesLightTheme` under the account's personalization is
/// zero, or missing, as it is on a system that never offered the choice.
pub fn taskbar_is_dark() -> bool {
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "SystemUsesLightTheme\0".encode_utf16().collect();
    let mut light = 0_u32;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
    // SAFETY: both names end in a zero, and the buffer is one `u32` whose size is passed.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &raw mut size,
        )
    };
    status != ERROR_SUCCESS || light == 0
}

/// The right and top edges of the primary screen's work area, in physical pixels.
pub fn work_area_top_right() -> (i32, i32) {
    let mut work = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `SPI_GETWORKAREA` writes one `RECT` into the buffer it is given.
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
    }
    (work.right, work.top)
}

/// The system's scale, 1.0 at 96 dots per inch.
pub fn system_scale() -> f32 {
    // SAFETY: no arguments; the call only reads.
    let dpi = unsafe { GetDpiForSystem() };
    f32::from(u16::try_from(dpi).unwrap_or(96)) / 96.0
}
