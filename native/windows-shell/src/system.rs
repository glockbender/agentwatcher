//! What Slint does not say about the widget's window, asked of Win32: the one place of the
//! package allowed `unsafe`, as in `windows-app`.
//!
//! winit recomputes the extended style whenever one of its window flags changes (topmost,
//! visibility), which drops any bit it does not know. So the widget's window is subclassed: the
//! bits that keep it from taking focus are put back on every `WM_STYLECHANGING`, and a click
//! answers `MA_NOACTIVATE` (measured in the probe, `docs/research/windows-shell-probe.md`).
#![expect(
    unsafe_code,
    reason = "Win32 is reached only through unsafe calls; this module keeps them in one place"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, REG_SZ, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegDeleteKeyW,
    RegDeleteTreeW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DEVICE_NOTIFY_CALLBACK, GWL_EXSTYLE, GetForegroundWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow,
    MA_NOACTIVATE, PBT_APMRESUMEAUTOMATIC, STYLESTRUCT, SW_RESTORE, SW_SHOWNORMAL,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_KEYDOWN, WM_MOUSEACTIVATE, WM_STYLECHANGING,
    WM_SYSKEYDOWN, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use agent_watch_windows::global_shortcut::{Shortcut, held_modifiers};

/// Where the account keeps whether the taskbar is light, and where its accent colour.
const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const DWM_KEY: &str = "Software\\Microsoft\\Windows\\DWM";

const SUBCLASS_ID: usize = 0x4157;
const KEYS_SUBCLASS_ID: usize = 0x4158;

thread_local! {
    /// Who hears the keys that go down in a watched window.
    static KEY_HEARER: std::cell::Cell<Option<fn(Shortcut)>> = const { std::cell::Cell::new(None) };
}

/// A damaged `git.exe`, `claude.exe` or `codex.exe` is a failed read, not a window of Windows' own
/// that holds the read until a person closes it. The programs started from here inherit it.
pub fn answer_errors_without_windows() {
    // SAFETY: takes a set of flags and no pointer; called before another thread starts a program.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
}

/// Lets the menus Windows draws for this program, the icon's first of all, be dark while the
/// account's apps are; without it they stay white. Asked before the first menu, and again by
/// `refresh_menu_colours` after a change.
///
/// Windows has no documented call for it. `uxtheme.dll` exports this one by number alone, as
/// Explorer uses it. A Windows without it leaves the menus white: nothing else depends on it.
pub fn let_menus_be_dark() {
    // `SetPreferredAppMode(AllowDark)`: dark when the account asks for dark apps, never forced.
    const SET_PREFERRED_APP_MODE: u16 = 135;
    const ALLOW_DARK: i32 = 1;
    if let Some(set) = uxtheme_function(SET_PREFERRED_APP_MODE) {
        // SAFETY: under this number uxtheme.dll keeps a function of one number that returns one.
        unsafe {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(ALLOW_DARK);
        }
    }
    refresh_menu_colours();
}

/// Has the next menu read the account's light or dark setting again: Windows keeps both the
/// setting and a menu's colours for the life of a program.
pub fn refresh_menu_colours() {
    const REFRESH_IMMERSIVE_COLOR_POLICY_STATE: u16 = 104;
    const FLUSH_MENU_THEMES: u16 = 136;
    for number in [REFRESH_IMMERSIVE_COLOR_POLICY_STATE, FLUSH_MENU_THEMES] {
        if let Some(refresh) = uxtheme_function(number) {
            // SAFETY: both functions take nothing and return nothing.
            unsafe {
                let refresh: unsafe extern "system" fn() = std::mem::transmute(refresh);
                refresh();
            }
        }
    }
}

/// What `uxtheme.dll` exports under `number`, without a name.
fn uxtheme_function(number: u16) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let name = wide("uxtheme.dll");
    // SAFETY: the name ends in a zero, and the library, taken from System32 alone, is never freed.
    // A function asked for by number is a pointer whose low word is that number and no more.
    unsafe {
        let library = LoadLibraryExW(
            name.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if library.is_null() {
            return None;
        }
        GetProcAddress(library, std::ptr::without_provenance(usize::from(number)))
    }
}

/// Hands each key that goes down in `window`, with the modifiers held as Windows hands over its
/// message, to `hear` on the event loop. The shortcut's recorder listens here, not to Slint's key
/// event, which carries the typed text and no virtual key: a `Ц` would say nothing of the `W` key
/// it is. False while the window does not exist yet.
pub fn hear_key_presses(window: &slint::Window, hear: fn(Shortcut)) -> bool {
    let Some(number) = window_number(window) else {
        return false;
    };
    let hwnd = number as HWND;
    KEY_HEARER.with(|hearer| hearer.set(Some(hear)));
    // SAFETY: `hwnd` is the live window Slint handed out, on the thread that owns it; the
    // subclass procedure lives for the whole program.
    unsafe { SetWindowSubclass(hwnd, Some(key_subclass), KEYS_SUBCLASS_ID, 0) != 0 }
}

unsafe extern "system" fn key_subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_KEYDOWN || message == WM_SYSKEYDOWN {
        // The virtual key is the low word of `WPARAM`; Ctrl with Alt arrives as `WM_KEYDOWN`,
        // Alt alone as `WM_SYSKEYDOWN`.
        let key = Shortcut {
            modifiers: held_modifiers(),
            virtual_key: u32::try_from(wparam & 0xFFFF).unwrap_or(0),
        };
        // Heard after the message is handled, on the event loop, so the hearer may borrow
        // whatever this message's handling holds.
        if let Some(hear) = KEY_HEARER.with(std::cell::Cell::get) {
            let _ = slint::invoke_from_event_loop(move || hear(key));
        }
    }
    // SAFETY: the arguments are the ones the system gave this procedure.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Calls `woken` whenever Windows comes back from sleep, for the rest of the program and on a
/// thread of the system's. Asked without a window: the widget's exists only once it has been shown.
pub fn on_wake(woken: fn()) {
    static WOKEN: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
    unsafe extern "system" fn power_changed(
        _context: *const c_void,
        change: u32,
        _setting: *const c_void,
    ) -> u32 {
        if change == PBT_APMRESUMEAUTOMATIC
            && let Some(woken) = WOKEN.get()
        {
            woken();
        }
        ERROR_SUCCESS
    }
    if WOKEN.set(woken).is_err() {
        return;
    }
    // Windows keeps the address it is given for as long as it calls back: the program's life.
    let recipient = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_changed),
        Context: std::ptr::null_mut(),
    }));
    let mut registration = std::ptr::null_mut();
    // SAFETY: `recipient` lives for the whole program, as the callback does, and `registration`
    // for the call; the registration is never taken back.
    unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            std::ptr::from_mut(recipient).cast(),
            &raw mut registration,
        );
    }
}

/// Calls `changed` whenever the account's light and dark setting or its accent colour is written,
/// for the rest of the program and on a thread of its own per key, which sleeps in Windows
/// meanwhile. Not `WM_SETTINGCHANGE`: that goes to windows, and the widget may have none yet.
pub fn on_colours_change(changed: fn()) {
    for key in [PERSONALIZE_KEY, DWM_KEY] {
        // A thread that does not start leaves the colours to the next refresh, as before.
        let _ = std::thread::Builder::new()
            .name("colours".into())
            .spawn(move || follow_key(key, changed));
    }
}

/// Calls `changed` after each write under the account's `key`; returns when Windows will not say.
fn follow_key(key: &str, changed: fn()) {
    let name = wide(key);
    let mut opened = std::ptr::null_mut();
    // SAFETY: the name ends in a zero, and `opened` is written before the call returns.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            name.as_ptr(),
            0,
            KEY_NOTIFY,
            &raw mut opened,
        )
    };
    if status != ERROR_SUCCESS {
        return;
    }
    // SAFETY: `opened` is this thread's own key; without an event the call returns after a write.
    while unsafe {
        RegNotifyChangeKeyValue(
            opened,
            0,
            REG_NOTIFY_CHANGE_LAST_SET,
            std::ptr::null_mut(),
            0,
        )
    } == ERROR_SUCCESS
    {
        changed();
    }
    // SAFETY: opened above and used by no one else.
    unsafe { RegCloseKey(opened) };
}

/// Keeps the window from ever taking focus. False while the window does not exist yet.
pub fn never_activate(window: &slint::Window) -> bool {
    let Some(number) = window_number(window) else {
        return false;
    };
    let hwnd = number as HWND;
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

/// Puts the window over every other, a full-screen one too, until `sink_window`.
pub fn float_window(window: &slint::Window) {
    if let Some(hwnd) = window_number(window) {
        put_after(hwnd as HWND, HWND_TOPMOST);
    }
}

/// Puts a floating window among the others again, under the one now in the foreground: Windows
/// would put it on top of them all otherwise, over the window just chosen.
pub fn sink_window(window: &slint::Window) {
    let Some(hwnd) = window_number(window).map(|number| number as HWND) else {
        return;
    };
    // SAFETY: both calls take or give a handle by value and check it themselves.
    let (floats, front) = unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        (
            style & isize::try_from(WS_EX_TOPMOST).unwrap_or(0) != 0,
            GetForegroundWindow(),
        )
    };
    if floats && front != hwnd {
        put_after(hwnd, HWND_NOTOPMOST);
        if !front.is_null() {
            put_after(hwnd, front);
        }
    }
}

/// Moves the window in the order of windows, and neither its place, its size nor the focus.
fn put_after(hwnd: HWND, after: HWND) {
    // SAFETY: Windows checks both handles itself; a stale one makes the call fail.
    unsafe {
        SetWindowPos(
            hwnd,
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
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

/// Whether Segoe Fluent Icons is installed: Windows 11 ships it, Windows 10 only its
/// predecessor, Segoe MDL2 Assets, which keeps the same code points for the symbols a row draws.
pub fn has_fluent_icons() -> bool {
    std::env::var_os("WINDIR").is_some_and(|windows| {
        std::path::Path::new(&windows)
            .join("Fonts")
            .join("SegoeIcons.ttf")
            .exists()
    })
}

/// Opens `address` with the program Windows has for its scheme — `claude://` goes to Claude
/// Desktop — and lets that program take the foreground: the widget never takes focus, so without
/// leave the window it raises would only flash on the taskbar. True when Windows started the
/// opening; whether the program found what the address names is not said.
pub fn open_address(address: &str) -> bool {
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = address.encode_utf16().chain(Some(0)).collect();
    // SAFETY: both strings end in a zero and live across the call; the rest are null or flags.
    let started = unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Above 32 is success, by the function's own convention.
    started as isize > 32
}

/// Lets any program take the foreground once: a copy started by a click on a link has that right,
/// and the running copy it hands the link to has not.
pub fn give_foreground_away() {
    // SAFETY: takes a number and touches no memory of ours.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Whether the taskbar is dark: `SystemUsesLightTheme` under the account's personalization is
/// zero, or missing, as it is on a system that never offered the choice.
pub fn taskbar_is_dark() -> bool {
    let key = wide(PERSONALIZE_KEY);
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

/// Tells the person something in a message box and waits for its `OK`: for a copy that leaves
/// before it has a window of its own.
pub fn tell(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let (text, title) = (wide(text), wide("Agent Watch"));
    // SAFETY: both texts end in a zero and live through the call; no window owns the box.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The raw bytes of a value under the current account's `key`, of `kind`.
fn registry_value(key: &str, name: &str, kind: u32) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(name));
    let mut size = 0_u32;
    // SAFETY: both names end in a zero; a null buffer asks only for the size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kind,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut bytes = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: the buffer is `size` bytes long and `size` says so.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kind,
            std::ptr::null_mut(),
            bytes.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    (status == ERROR_SUCCESS).then(|| {
        bytes.truncate(usize::try_from(size).unwrap_or(0));
        bytes
    })
}

/// A string value under the current account's `key`, or `None` when there is none.
pub fn registry_string(key: &str, name: &str) -> Option<String> {
    let bytes = registry_value(key, name, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}

/// The accent colour the account chose, as `0xRRGGBB`, or `None` when the registry names none:
/// DWM's `AccentColor`, a DWORD of `0xAABBGGRR`.
pub fn accent_colour() -> Option<u32> {
    let bytes = registry_value(DWM_KEY, "AccentColor", RRF_RT_REG_DWORD)?;
    let [red, green, blue, _] = <[u8; 4]>::try_from(bytes.as_slice()).ok()?;
    Some(u32::from_be_bytes([0, red, green, blue]))
}

/// A binary value under the current account's `key`.
pub fn registry_bytes(key: &str, name: &str) -> Option<Vec<u8>> {
    registry_value(key, name, RRF_RT_REG_BINARY)
}

/// Writes a string value, creating `key` when it is missing. False when Windows refused.
pub fn registry_set_string(key: &str, name: &str, value: &str) -> bool {
    let data = wide(value);
    let bytes: Vec<u8> = data.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    registry_set(key, name, REG_SZ, &bytes)
}

/// Writes a binary value, creating `key` when it is missing: what Task Manager writes, so only a
/// test writes it here.
#[cfg(test)]
pub fn registry_set_bytes(key: &str, name: &str, value: &[u8]) -> bool {
    registry_set(
        key,
        name,
        windows_sys::Win32::System::Registry::REG_BINARY,
        value,
    )
}

fn registry_set(key: &str, name: &str, kind: u32, bytes: &[u8]) -> bool {
    let (key, name) = (wide(key), wide(name));
    let Ok(size) = u32::try_from(bytes.len()) else {
        return false;
    };
    // SAFETY: both names end in a zero, and `size` is the length of `bytes`.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kind,
            bytes.as_ptr().cast(),
            size,
        ) == ERROR_SUCCESS
    }
}

/// Removes a value; a value or key that is not there is no failure.
pub fn registry_delete(key: &str, name: &str) {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both names end in a zero.
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
    }
}

/// Removes a key and everything under it; a key that is not there is no failure.
pub fn registry_delete_key(key: &str) {
    let key = wide(key);
    // SAFETY: the name ends in a zero.
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr());
        RegDeleteKeyW(HKEY_CURRENT_USER, key.as_ptr());
    }
}

/// Removes a test's own key and everything under it, and then `Software\AgentWatch` if that is
/// left empty: a test leaves the account's registry as it found it.
#[cfg(test)]
pub fn registry_delete_tree(key: &str) {
    registry_delete_key(key);
    let parent = wide(r"Software\AgentWatch");
    // SAFETY: the name ends in a zero; `RegDeleteKeyW` removes only a key with no subkeys.
    unsafe {
        RegDeleteKeyW(HKEY_CURRENT_USER, parent.as_ptr());
    }
}

/// The work area of the screen nearest the point `(x, y)`, in physical pixels, as left, top,
/// right and bottom: the screen without the taskbar.
pub fn work_area_at(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    // SAFETY: the point is passed by value; the call only reads.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return None;
    }
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0);
    // SAFETY: `monitor` is the live handle just returned, and `info` says its own size.
    if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
        return None;
    }
    let work = info.rcWork;
    Some((work.left, work.top, work.right, work.bottom))
}

/// Where the pointer is on the screen, in physical pixels.
pub fn cursor() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: the call writes one `POINT` into the structure it is given.
    (unsafe { GetCursorPos(&raw mut point) } != 0).then_some((point.x, point.y))
}

/// The work area of every screen, in physical pixels as left, top, right and bottom, and which
/// of them is the primary screen's.
pub fn work_areas() -> Vec<((i32, i32, i32, i32), bool)> {
    screens()
        .into_iter()
        .map(|screen| (screen.work, screen.primary))
        .collect()
}

/// A screen, in physical pixels as left, top, right and bottom: the whole of it, and its work
/// area, without the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub bounds: (i32, i32, i32, i32),
    pub work: (i32, i32, i32, i32),
    pub primary: bool,
}

/// Every screen.
pub fn screens() -> Vec<Screen> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows_sys::core::BOOL;
    const MONITORINFOF_PRIMARY: u32 = 1;
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the address of the vector below, alive for the whole enumeration
        // and touched by nothing else meanwhile.
        let found = unsafe { &mut *(found as *mut Vec<Screen>) };
        // SAFETY: the structure is plain data, for which all zeroes is a valid value.
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0);
        // SAFETY: `monitor` is the handle Windows is enumerating, and `info` says its own size.
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) } != 0 {
            let (whole, work) = (info.rcMonitor, info.rcWork);
            found.push(Screen {
                bounds: (whole.left, whole.top, whole.right, whole.bottom),
                work: (work.left, work.top, work.right, work.bottom),
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        1
    }
    let mut found: Vec<Screen> = Vec::new();
    // SAFETY: no device context and no clip: every screen; the callback writes only `found`,
    // whose address it is given and which outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            (&raw mut found) as LPARAM,
        );
    }
    found
}

/// Whether a menu Windows draws for this thread is on the screen: the icon's, or the beacon's,
/// during which the icon's may wait too.
pub fn menu_is_open() -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO, GetGUIThreadInfo,
    };
    // SAFETY: a structure of numbers and handles, for which zeroes are valid.
    let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
    info.cbSize = u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0);
    // SAFETY: `info` is a live structure with its size set; the thread is this one.
    let answered = unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &raw mut info) } != 0;
    answered && info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE) != 0
}

/// The window's number, for a dialog it is to own; nothing while it does not exist.
pub fn window_number(window: &slint::Window) -> Option<isize> {
    let handle = window.window_handle();
    let handle = handle.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(win32.hwnd.get())
}

/// Lets the pointer through the window to whatever lies under it: winit marks it
/// `WS_EX_TRANSPARENT | WS_EX_LAYERED` and keeps the marks whenever it restyles the window. False
/// while the window does not exist yet.
///
/// winit sets the layered mark and nothing else, and Windows does not put a layered window on
/// the screen until it is given its attributes: the card reported none, flags 0, while a
/// `PrintWindow` picture of it still showed its text (Measured on Windows 10.0.22621). Fully
/// opaque here, so the window paints as any other.
pub fn ignore_pointer(window: &slint::Window) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    use windows_sys::Win32::UI::WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes};
    let through = window
        .with_winit_window(|window| window.set_cursor_hittest(false).is_ok())
        .unwrap_or(false);
    let Some(number) = window_number(window) else {
        return false;
    };
    let hwnd = number as HWND;
    // SAFETY: `hwnd` is the live window Slint handed out, on the thread that owns it.
    through && unsafe { SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) } != 0
}

/// The ordinary windows of other processes on the screen, uppermost first, each with its process
/// and its bounds in physical pixels as left, top, right and bottom: what `CGWindowListCopyWindowInfo`
/// at layer 0 gives Swift. Left out, as a window nobody sees or works in: hidden, minimized and
/// cloaked windows (a desktop's or a store app's held off the screen by the compositor), tool
/// windows and windows that never take focus (overlays, this app's own kind), fully transparent
/// layered ones, and the shell's desktop. Measured on Windows 10.0.22621: with nothing in full
/// screen three windows of other processes spanned the screen — the shell's desktop, a cloaked
/// text-input host and a transparent tool window of a graphics overlay — and none passed.
pub fn ordinary_windows() -> Vec<(u32, (i32, i32, i32, i32))> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetLayeredWindowAttributes, GetShellWindow, GetWindowRect, IsWindowVisible,
        LWA_ALPHA,
    };
    use windows_sys::core::BOOL;
    struct Found {
        own: u32,
        shell: HWND,
        windows: Vec<(u32, (i32, i32, i32, i32))>,
    }
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the address of the structure below, alive for the whole enumeration
        // and touched by nothing else meanwhile.
        let found = unsafe { &mut *(found as *mut Found) };
        let mut owner = 0_u32;
        let mut cloaked = 0_u32;
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let (mut key, mut alpha, mut flags) = (0_u32, 0_u8, 0_u32);
        // SAFETY: `hwnd` is the window Windows is enumerating; each call writes only the local it
        // is given, of the size it expects.
        let ordinary = unsafe {
            let style =
                u32::try_from(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & 0xFFFF_FFFF).unwrap_or(0);
            hwnd != found.shell
                && IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0
                && GetWindowThreadProcessId(hwnd, &raw mut owner) != 0
                && owner != found.own
                && DwmGetWindowAttribute(
                    hwnd,
                    u32::try_from(DWMWA_CLOAKED).unwrap_or(14),
                    (&raw mut cloaked).cast(),
                    4,
                ) >= 0
                && cloaked == 0
                && !(GetLayeredWindowAttributes(hwnd, &raw mut key, &raw mut alpha, &raw mut flags)
                    != 0
                    && flags & LWA_ALPHA != 0
                    && alpha == 0)
                && GetWindowRect(hwnd, &raw mut bounds) != 0
        };
        if ordinary && bounds.right > bounds.left && bounds.bottom > bounds.top {
            found.windows.push((
                owner,
                (bounds.left, bounds.top, bounds.right, bounds.bottom),
            ));
        }
        1
    }
    let mut found = Found {
        own: std::process::id(),
        // SAFETY: no arguments; the call only reads.
        shell: unsafe { GetShellWindow() },
        windows: Vec::new(),
    };
    // SAFETY: the callback writes only `found`, whose address it is given and which outlives the
    // call; Windows enumerates top-level windows from the top down.
    unsafe {
        EnumWindows(Some(each), (&raw mut found) as LPARAM);
    }
    found.windows
}

/// Whether the account turned animations off: "Animation effects" in the accessibility settings,
/// `SPI_GETCLIENTAREAANIMATION`, Windows' Reduce Motion.
pub fn reduces_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animates: windows_sys::core::BOOL = 1;
    // SAFETY: the call writes one `BOOL` into the local it is given.
    let read = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animates).cast(), 0)
    };
    read != 0 && animates == 0
}

/// The system's scale, 1.0 at 96 dots per inch.
pub fn system_scale() -> f32 {
    // SAFETY: no arguments; the call only reads.
    let dpi = unsafe { GetDpiForSystem() };
    f32::from(u16::try_from(dpi).unwrap_or(96)) / 96.0
}
