//! The confirmation window on Windows: the texts of `crate::window::Prompt` in a window of its
//! own, with a field for the repository name when the prompt has one. It plays the part the
//! `NSAlert` plays on macOS, and keeps its keys:
//!
//! - only a press of the button that names the permission accepts. Enter presses the button that
//!   has the focus and nothing else (measured on Windows 10.0.22621);
//! - Escape, the close box, Alt+F4 and the stop button decline, and so does anything that ends
//!   the window without that press;
//! - the window opens with the focus on the field or on the stop button, never on the permission;
//! - keys and clicks a program made reach nothing, and only a press from a device accepts
//!   (ADR-0035), unless the rules file turned on program input: then any press of the
//!   permission button accepts, as in a window without that guard (ADR-0037).
//!
//! The window lives in the job of the executor that asked for it, which ends it when the
//! executor ends (ADR-0031), and leaves on its own after `LIFETIME` like the macOS window.

use crate::window::{Choice, Prompt};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_WINDOW, CreateFontIndirectW, DT_CALCRECT, DT_EDITCONTROL, DT_EXPANDTABS,
    DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DeleteObject, DrawTextW, FW_SEMIBOLD, FillRect,
    GetDC, GetMonitorInfoW, GetSysColor, GetSysColorBrush, HDC, HFONT, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, ReleaseDC, SelectObject, SetBkColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    EDITWORDBREAKPROCW, EM_SETCUEBANNER, EM_SETMARGINS, EM_SETWORDBREAKPROC, ShowScrollBar,
    WB_ISDELIMITER, WB_LEFT, WORD_BREAK_ACTION,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    GetSystemMetricsForDpi, SetProcessDpiAwarenessContext, SystemParametersInfoForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_UNAVAILABLE, IMO_HARDWARE, IMO_UNAVAILABLE,
    INPUT_MESSAGE_SOURCE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, ES_AUTOHSCROLL, ES_MULTILINE, ES_READONLY,
    FLASHW_ALL, FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx, GetCursorPos, GetMessageW,
    GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IDCANCEL, IDI_WARNING, IsDialogMessageW,
    LoadCursorW, LoadIconW, MSG, NONCLIENTMETRICSW, PostQuitMessage, RegisterClassExW, SB_VERT,
    SM_CXVSCROLL, SPI_GETNONCLIENTMETRICS, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER,
    SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage, WM_CHAR,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DEADCHAR, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYFIRST, WM_KEYLAST, WM_MOUSEFIRST, WM_MOUSELAST,
    WM_SETFONT, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WNDCLASSEXW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_KILLFOCUS, BN_SETFOCUS, BS_NOTIFY, WA_INACTIVE, WM_ACTIVATE, WM_MOUSEMOVE,
};
use windows_sys::core::PCWSTR;

/// The button that names the permission. Enter sends `IDOK`, which is not this.
const PROCEED: usize = 100;
/// The name field, so that its changes can be told apart.
const FIELD: usize = 101;
/// The stop button carries the identifier Escape and the close box send.
const STOP: usize = IDCANCEL.cast_unsigned() as usize;
/// As on macOS: far past any deadline of the executor, so a window nobody ends still goes.
const LIFETIME: Duration = Duration::from_secs(300);
const STATIC_NO_PREFIX: u32 = 0x80;

#[derive(Clone, Copy)]
struct Controls {
    heading: HWND,
    detail: HWND,
    label: Option<HWND>,
    field: Option<HWND>,
    proceed: HWND,
    stop: HWND,
}

/// How the input being handled reaches the permission button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Pointer,
    Key,
}

/// The texts the layout measures, NUL-terminated.
#[derive(Clone)]
struct Texts {
    heading: Vec<u16>,
    detail: Vec<u16>,
    label: Option<Vec<u16>>,
    proceed: Vec<u16>,
    stop: Vec<u16>,
}

thread_local! {
    /// The person turned on program input in the rules file (ADR-0037): every key and click
    /// counts as a device's, and every press of the permission button as the person's.
    static PROGRAM_INPUT: Cell<bool> = const { Cell::new(false) };
    static CONTROLS: Cell<Option<Controls>> = const { Cell::new(None) };
    static TEXTS: RefCell<Option<Texts>> = const { RefCell::new(None) };
    static FONTS: Cell<Option<(HFONT, HFONT)>> = const { Cell::new(None) };
    /// Where the button strip starts, in client coordinates.
    static FOOTER: Cell<i32> = const { Cell::new(0) };
    /// While any key or click from a device is handled.
    static DEVICE: Cell<bool> = const { Cell::new(false) };
    /// While a device's key or click aimed at the permission button is handled.
    static PRESSING: Cell<Press> = const { Cell::new(Press::None) };
    /// While a device's key or click aimed at the name field is handled.
    static TYPING: Cell<bool> = const { Cell::new(false) };
    /// The control a key from a device went to, while it is translated into characters: the
    /// characters count as that key's, and only for that control.
    static TRANSLATED: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// The pointer last moved by a device, not by a program or by the window moving under it.
    static POINTER_BY_DEVICE: Cell<bool> = const { Cell::new(false) };
    /// The permission button last took the focus while a device's input was handled.
    static FOCUS_BY_DEVICE: Cell<bool> = const { Cell::new(false) };
    /// The field changed while no device typed into it: a program wrote the name.
    static TAINTED: Cell<bool> = const { Cell::new(false) };
    /// Set only by a press of the permission button: the name in the field, if there is one.
    static ACCEPTED: RefCell<Choice> = const { RefCell::new(Choice::Stop) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|&unit| unit != 0)
        .chain(std::iter::once(0))
        .collect()
}

fn scale(value: i32, dpi: u32) -> i32 {
    let dpi = i32::try_from(dpi).unwrap_or(96);
    (value * dpi + 48) / 96
}

fn low_word(value: usize) -> usize {
    value & 0xffff
}

fn high_word(value: usize) -> usize {
    (value >> 16) & 0xffff
}

/// Shows the window and waits for the person. With `program_input` the window keeps its keys
/// and buttons but no longer asks where a press came from (ADR-0037).
pub fn confirmation_dialog(prompt: &Prompt, program_input: bool) -> Result<Choice, String> {
    PROGRAM_INPUT.set(program_input);
    std::thread::spawn(|| {
        std::thread::sleep(LIFETIME);
        std::process::exit(1);
    });
    let window = open(prompt.title)?;
    let controls = build(window, prompt);
    present(window, controls, &wide(prompt.placeholder));
    run(window)?;
    Ok(ACCEPTED.replace(Choice::Stop))
}

/// Creates the hidden top-level window on the monitor under the pointer.
fn open(title: &str) -> Result<HWND, String> {
    let class = wide("AgentWatchConfirmation");
    let title = wide(title);
    // SAFETY: Every pointer handed over below points at a live local or a NUL-terminated UTF-16
    // buffer that outlives the call; the class procedure is `procedure`, which matches
    // `WNDPROC`. A refused DPI context only leaves the window scaled by the system.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(std::ptr::null());
        let description = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(std::ptr::null_mut(), IDI_WARNING),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassExW(&raw const description) == 0 {
            return Err("The graphical session is unavailable.".into());
        }
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&raw mut cursor);
        let work = work_area(cursor);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            class.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU,
            work.left,
            work.top,
            100,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return Err("The graphical session is unavailable.".into());
        }
        Ok(window)
    }
}

/// Creates the controls in tab order: the field, the permission, then the stop button.
fn build(window: HWND, prompt: &Prompt) -> Controls {
    let detail = prompt.detail.replace("\r\n", "\n").replace('\n', "\r\n");
    let texts = Texts {
        heading: wide(&prompt.heading),
        detail: wide(&detail),
        label: prompt.field.as_deref().map(wide),
        proceed: wide(&prompt.proceed),
        stop: wide(prompt.stop),
    };
    let controls = Controls {
        heading: child(window, "STATIC", &texts.heading, STATIC_NO_PREFIX, 0),
        detail: child(
            window,
            "EDIT",
            &texts.detail,
            (ES_MULTILINE | ES_READONLY).cast_unsigned(),
            0,
        ),
        label: texts
            .label
            .as_ref()
            // Read-only text, not a label, so the name can be selected and copied into the
            // field, as on macOS.
            .map(|label| {
                child(
                    window,
                    "EDIT",
                    label,
                    (ES_READONLY | ES_AUTOHSCROLL).cast_unsigned(),
                    0,
                )
            }),
        field: texts.label.as_ref().map(|_| {
            child(
                window,
                "EDIT",
                &wide(""),
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL.cast_unsigned(),
                FIELD,
            )
        }),
        proceed: child(
            window,
            "BUTTON",
            &texts.proceed,
            WS_TABSTOP | (BS_PUSHBUTTON | BS_NOTIFY).cast_unsigned(),
            PROCEED,
        ),
        stop: child(
            window,
            "BUTTON",
            &texts.stop,
            WS_TABSTOP | BS_PUSHBUTTON.cast_unsigned(),
            STOP,
        ),
    };
    CONTROLS.set(Some(controls));
    TEXTS.replace(Some(texts));
    controls
}

/// Lays the window out, centres it on its monitor, shows it and puts the focus where no key
/// can accept.
fn present(window: HWND, controls: Controls, placeholder: &[u16]) {
    // SAFETY: `window` and its controls were created on this thread and are destroyed only by
    // its message loop; `placeholder` outlives the synchronous `SendMessageW`.
    unsafe {
        if let Some(field) = controls.field {
            SendMessageW(field, EM_SETCUEBANNER, 1, placeholder.as_ptr() as LPARAM);
        }
        for text in std::iter::once(controls.detail).chain(controls.label) {
            SendMessageW(
                text,
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM,
                0,
            );
        }
        if let Some(label) = controls.label {
            let rule: EDITWORDBREAKPROCW = Some(word_break);
            let rule = rule.map_or(0, |rule| (rule as usize).cast_signed());
            SendMessageW(label, EM_SETWORDBREAKPROC, 0, rule);
        }
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&raw mut cursor);
        let work = work_area(cursor);
        let (width, height) = layout(window, GetDpiForWindow(window));
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 3,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ShowWindow(window, SW_SHOWNORMAL);
        // A window started by a background process may not take the foreground; it stays on
        // top and flashes in the taskbar instead, and the keys typed elsewhere do not reach it.
        if SetForegroundWindow(window) == 0 {
            let flash = FLASHWINFO {
                cbSize: u32::try_from(size_of::<FLASHWINFO>()).unwrap_or(0),
                hwnd: window,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 0,
                dwTimeout: 0,
            };
            FlashWindowEx(&raw const flash);
        }
        SetFocus(controls.field.unwrap_or(controls.stop));
    }
}

/// Runs the window's messages until it is destroyed.
fn run(window: HWND) -> Result<(), String> {
    loop {
        // SAFETY: `message` is a live local the calls read and write; `window` belongs to this
        // thread, and the calls accept it after it is destroyed.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            match GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) {
                0 => return Ok(()),
                -1 => return Err("The confirmation window stopped answering.".into()),
                _ => {}
            }
            // Keys and clicks a program made reach nothing, and only a press from a device can
            // accept (ADR-0035).
            let Some(device) = admitted(&message) else {
                continue;
            };
            let controls = CONTROLS.get();
            let key = (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message);
            let aimed = device && controls.is_some_and(|c| message.hwnd == c.proceed);
            DEVICE.set(device);
            PRESSING.set(match (aimed, key) {
                (false, _) => Press::None,
                (true, true) => Press::Key,
                (true, false) => Press::Pointer,
            });
            TYPING.set(device && controls.and_then(|c| c.field) == Some(message.hwnd));
            if IsDialogMessageW(window, &raw const message) == 0 {
                TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
            DEVICE.set(false);
            PRESSING.set(Press::None);
            TYPING.set(false);
        }
    }
}

/// Whether a message may be handled: `Some(true)` for a key or click from a device,
/// `Some(false)` for a message that is no input, `None` for input a program made.
fn admitted(message: &MSG) -> Option<bool> {
    let kind = message.message;
    let key = (WM_KEYFIRST..=WM_KEYLAST).contains(&kind);
    if !key && !(WM_MOUSEFIRST..=WM_MOUSELAST).contains(&kind) {
        return Some(false);
    }
    if PROGRAM_INPUT.get() {
        return Some(true);
    }
    // A character is posted by the translation of a key and names no origin of its own,
    // whatever the key's (measured on Windows 10.0.22621): it counts as the key's, for the
    // control the key went to.
    if matches!(kind, WM_CHAR | WM_DEADCHAR | WM_SYSCHAR | WM_SYSDEADCHAR) {
        let translated = TRANSLATED.get();
        return (!translated.is_null() && translated == message.hwnd).then_some(true);
    }
    let source = source();
    let device = source.originId == IMO_HARDWARE;
    // A debug build says what it refused, so a press that does not take can be explained.
    #[cfg(debug_assertions)]
    eprintln!(
        "input {kind:#x}: origin {} device {}{}",
        source.originId,
        source.deviceType,
        if device { "" } else { " refused" }
    );
    if key {
        let down = device && matches!(kind, WM_KEYDOWN | WM_SYSKEYDOWN);
        TRANSLATED.set(if down {
            message.hwnd
        } else {
            std::ptr::null_mut()
        });
    }
    // A program that moves the pointer, or the window under it, makes the system report the
    // move (measured on Windows 10.0.22621): a click then counts only after a device moved it.
    if kind == WM_MOUSEMOVE {
        POINTER_BY_DEVICE.set(device);
    }
    device.then_some(true)
}
/// Where the input message being handled came from; unknown when the system cannot say.
fn source() -> INPUT_MESSAGE_SOURCE {
    let unknown = INPUT_MESSAGE_SOURCE {
        deviceType: IMDT_UNAVAILABLE,
        originId: IMO_UNAVAILABLE,
    };
    let mut source = unknown;
    // SAFETY: `source` is a live local the call writes.
    if unsafe { GetCurrentInputMessageSource(&raw mut source) } == 0 {
        return unknown;
    }
    source
}

fn work_area(point: POINT) -> RECT {
    // SAFETY: `info` is a live local whose size field is set as the call requires.
    unsafe {
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
            ..std::mem::zeroed()
        };
        GetMonitorInfoW(
            MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST),
            &raw mut info,
        );
        info.rcWork
    }
}

fn space(unit: u16) -> bool {
    unit == u16::from(b' ') || unit == u16::from(b'\t')
}

/// Where the word left of `current` starts: past the spaces before it, as the edit control's
/// own rule goes, but only spaces part words.
fn word_start(text: &[u16], current: usize) -> usize {
    let mut index = current.min(text.len()).saturating_sub(1);
    while index > 0 && text.get(index).copied().is_some_and(space) {
        index -= 1;
    }
    while index > 0 && text.get(index - 1).is_some_and(|&unit| !space(unit)) {
        index -= 1;
    }
    index
}

/// Where the next word starts right of `current`: past the rest of this one and the spaces
/// after it.
fn word_end(text: &[u16], current: usize) -> usize {
    let mut index = current.min(text.len());
    while text.get(index).is_some_and(|&unit| !space(unit)) {
        index += 1;
    }
    while text.get(index).copied().is_some_and(space) {
        index += 1;
    }
    index
}

/// The word rule of the line with the repository name. The edit control parts words at hyphens
/// too, so a double-click took `app` out of `example-app`; with spaces alone it takes the name.
unsafe extern "system" fn word_break(
    text: PCWSTR,
    current: i32,
    length: i32,
    action: WORD_BREAK_ACTION,
) -> i32 {
    let length = usize::try_from(length).unwrap_or(0);
    if text.is_null() || length == 0 {
        return 0;
    }
    // SAFETY: The edit control hands over its text and the number of its UTF-16 units.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    let current = usize::try_from(current).unwrap_or(0);
    let answer = match action {
        WB_ISDELIMITER => usize::from(text.get(current).copied().is_some_and(space)),
        WB_LEFT => word_start(text, current),
        _ => word_end(text, current),
    };
    i32::try_from(answer).unwrap_or(0)
}

fn child(parent: HWND, class: &str, text: &[u16], style: u32, id: usize) -> HWND {
    let class = wide(class);
    // SAFETY: `class` and `text` are NUL-terminated and outlive the call; a child identifier is
    // passed in the menu argument, as Win32 defines for child windows.
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            parent,
            std::ptr::without_provenance_mut(id),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    }
}

/// The size `text` takes in `font`: wrapped at `width`, or on one line when `width` is 0.
fn measure(context: HDC, font: HFONT, text: &[u16], width: i32) -> (i32, i32) {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    let format = if width == 0 {
        DT_SINGLELINE
    } else {
        DT_WORDBREAK | DT_EDITCONTROL | DT_EXPANDTABS
    };
    // SAFETY: `context` is a live device context of this thread, `text` is NUL-terminated and
    // `area` is a live local the call writes.
    unsafe {
        let previous = SelectObject(context, font);
        DrawTextW(
            context,
            text.as_ptr(),
            -1,
            &raw mut area,
            format | DT_CALCRECT | DT_NOPREFIX,
        );
        SelectObject(context, previous);
    }
    (area.right - area.left, area.bottom - area.top)
}

/// Creates the fonts of the system's message text for `dpi`, gives them to the controls and
/// deletes the fonts they replace. Returns the body font and the heading font.
fn fonts(controls: Controls, dpi: u32) -> (HFONT, HFONT) {
    // SAFETY: `metrics` is a live local with its size field set; a font is deleted only after
    // every control has been given its replacement.
    unsafe {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: u32::try_from(size_of::<NONCLIENTMETRICSW>()).unwrap_or(0),
            ..std::mem::zeroed()
        };
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&raw mut metrics).cast(),
            0,
            dpi,
        );
        let mut heading_font = metrics.lfMessageFont;
        heading_font.lfHeight = heading_font.lfHeight * 5 / 4;
        heading_font.lfWeight = i32::try_from(FW_SEMIBOLD).unwrap_or(600);
        let body = CreateFontIndirectW(&raw const metrics.lfMessageFont);
        let heading = CreateFontIndirectW(&raw const heading_font);
        for control in [controls.detail, controls.proceed, controls.stop]
            .into_iter()
            .chain(controls.label)
            .chain(controls.field)
        {
            SendMessageW(control, WM_SETFONT, body as WPARAM, 1);
        }
        SendMessageW(controls.heading, WM_SETFONT, heading as WPARAM, 1);
        if let Some((old_body, old_heading)) = FONTS.replace(Some((body, heading))) {
            DeleteObject(old_body);
            DeleteObject(old_heading);
        }
        (body, heading)
    }
}

fn place(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: `control` is a window of this thread; the call only moves it.
    unsafe {
        SetWindowPos(
            control,
            std::ptr::null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Lays the controls out for `dpi` and returns the window's outer size.
fn layout(window: HWND, dpi: u32) -> (i32, i32) {
    let (Some(controls), Some(texts)) = (CONTROLS.get(), TEXTS.with_borrow(Clone::clone)) else {
        return (0, 0);
    };
    let s = |value| scale(value, dpi);
    let (margin, width, gap) = (s(16), s(460), s(10));
    let (body, heading) = fonts(controls, dpi);
    // SAFETY: The device context is this window's, released before the block ends.
    let (heading_height, detail_height, line, proceed_width, stop_width) = unsafe {
        let context = GetDC(window);
        let scrollbar = GetSystemMetricsForDpi(SM_CXVSCROLL, dpi);
        let sizes = (
            measure(context, heading, &texts.heading, width).1,
            measure(context, body, &texts.detail, width - scrollbar).1 + s(2),
            measure(context, body, &wide("Ag"), 0).1,
            measure(context, body, &texts.proceed, 0).0,
            measure(context, body, &texts.stop, 0).0,
        );
        ReleaseDC(window, context);
        sizes
    };
    let longest = s(320);
    let mut y = margin;
    place(controls.heading, margin, y, width, heading_height);
    y += heading_height + gap;
    place(
        controls.detail,
        margin,
        y,
        width,
        detail_height.min(longest),
    );
    // SAFETY: `controls.detail` is a control of this window.
    unsafe {
        ShowScrollBar(controls.detail, SB_VERT, i32::from(detail_height > longest));
    }
    y += detail_height.min(longest) + gap;
    if let (Some(label), Some(field)) = (controls.label, controls.field) {
        place(label, margin, y, width, line + s(2));
        y += line + s(6);
        place(field, margin, y, width, line + s(10));
        y += line + s(10) + gap;
    }
    let footer = y + s(4);
    FOOTER.set(footer);
    let button_height = (line + s(12)).max(s(30));
    let proceed_width = (proceed_width + s(24)).max(s(100));
    let stop_width = (stop_width + s(24)).max(s(100));
    let (right, button_top) = (margin + width, footer + s(12));
    place(
        controls.stop,
        right - stop_width,
        button_top,
        stop_width,
        button_height,
    );
    place(
        controls.proceed,
        right - stop_width - s(8) - proceed_width,
        button_top,
        proceed_width,
        button_height,
    );
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: width + 2 * margin,
        bottom: button_top + button_height + s(12),
    };
    // SAFETY: `outer` is a live local the call rewrites.
    unsafe {
        AdjustWindowRectExForDpi(
            &raw mut outer,
            WS_CAPTION | WS_SYSMENU,
            0,
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            dpi,
        );
    }
    (outer.right - outer.left, outer.bottom - outer.top)
}
/// Paints the white page and the grey strip under it, the way Windows draws its own dialogs.
fn paint_background(window: HWND, context: HDC) {
    // SAFETY: `context` is the device context the system handed over with the message, and
    // `area` is a live local.
    unsafe {
        let mut area: RECT = std::mem::zeroed();
        windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(window, &raw mut area);
        FillRect(context, &raw const area, GetSysColorBrush(COLOR_WINDOW));
        area.top = FOOTER.get();
        FillRect(context, &raw const area, GetSysColorBrush(COLOR_BTNFACE));
    }
}

/// Records a press of the permission button with what the field holds.
fn accept() {
    let field = CONTROLS.get().and_then(|controls| controls.field);
    let name = field.map(|field| {
        // SAFETY: `field` is a live control of this thread and `buffer` has room for the text
        // and its NUL.
        unsafe {
            let length = usize::try_from(GetWindowTextLengthW(field)).unwrap_or(0);
            let mut buffer = vec![0_u16; length + 1];
            let copied = GetWindowTextW(
                field,
                buffer.as_mut_ptr(),
                i32::try_from(buffer.len()).unwrap_or(0),
            );
            buffer.truncate(usize::try_from(copied).unwrap_or(0));
            String::from_utf16_lossy(&buffer)
        }
    });
    ACCEPTED.replace(Choice::Proceed { name });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Each call receives this window or a device context or rectangle the system passed
    // with the message, as the message defines.
    unsafe {
        match message {
            WM_COMMAND => {
                let from_button = lparam != 0;
                match low_word(wparam) {
                    // Only a press from a device, delivered to the button itself, accepts: a
                    // click after a device brought the pointer there, or a key after a device
                    // brought the focus there. A press a program sent is ignored. A name a
                    // program put into the field stops the operation. With program input on,
                    // any press accepts with the name the field holds (ADR-0037).
                    PROCEED if from_button && high_word(wparam) == BN_CLICKED as usize => {
                        let genuine = PROGRAM_INPUT.get()
                            || match PRESSING.get() {
                                Press::None => false,
                                Press::Pointer => POINTER_BY_DEVICE.get(),
                                Press::Key => FOCUS_BY_DEVICE.get(),
                            };
                        if !genuine {
                            return 0;
                        }
                        if !TAINTED.get() {
                            accept();
                        }
                        DestroyWindow(window);
                    }
                    // The focus can be moved from another process that attaches to this
                    // window's input (measured on Windows 10.0.22621).
                    PROCEED if high_word(wparam) == BN_SETFOCUS as usize => {
                        FOCUS_BY_DEVICE.set(DEVICE.get());
                    }
                    PROCEED if high_word(wparam) == BN_KILLFOCUS as usize => {
                        FOCUS_BY_DEVICE.set(false);
                    }
                    FIELD
                        if high_word(wparam) == EN_CHANGE as usize
                            && !TYPING.get()
                            && !PROGRAM_INPUT.get() =>
                    {
                        TAINTED.set(true);
                    }
                    STOP => {
                        DestroyWindow(window);
                    }
                    _ => {}
                }
                0
            }
            // A key released in another window leaves nothing to translate here.
            WM_ACTIVATE if low_word(wparam) == WA_INACTIVE as usize => {
                TRANSLATED.set(std::ptr::null_mut());
                POINTER_BY_DEVICE.set(false);
                0
            }
            WM_CLOSE => {
                DestroyWindow(window);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_ERASEBKGND => {
                paint_background(window, wparam as HDC);
                1
            }
            WM_CTLCOLORSTATIC => {
                SetBkColor(wparam as HDC, GetSysColor(COLOR_WINDOW));
                GetSysColorBrush(COLOR_WINDOW) as LRESULT
            }
            WM_CTLCOLORBTN => GetSysColorBrush(COLOR_BTNFACE) as LRESULT,
            WM_DPICHANGED => {
                let suggested = *(lparam as *const RECT);
                let (width, height) =
                    layout(window, u32::try_from(high_word(wparam)).unwrap_or(96));
                SetWindowPos(
                    window,
                    std::ptr::null_mut(),
                    suggested.left,
                    suggested.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{word_end, word_start};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn a_double_click_takes_the_whole_repository_name() {
        let line = units("Для выполнения введите: example-app.v2_x");
        let name = 24;
        for current in name..line.len() {
            assert_eq!(word_start(&line, current + 1), name, "at {current}");
            assert_eq!(word_end(&line, current), line.len(), "at {current}");
        }
        assert_eq!(
            word_start(&line, name),
            15,
            "Ctrl+Left from the name goes back a word"
        );
        assert_eq!(
            word_end(&line, 15),
            name,
            "the word before it ends where the name starts"
        );
        assert_eq!(word_start(&[], 0), 0);
        assert_eq!(word_end(&[], 0), 0);
    }
}
