//! One settings page, built from the system's own controls (comctl32 v6 through the manifest),
//! like the Rows page of the macOS settings window. Win32 has no toggle switch: check boxes
//! stand in for them.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, CreateFontIndirectW, DeleteObject, FW_SEMIBOLD, GetSysColorBrush, HDC, HFONT,
    HGDIOBJ, LOGFONTW, SetBkMode, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, DestroyWindow, ES_AUTOHSCROLL, ES_NUMBER, GetDlgItem, GetWindowTextW, HMENU,
    IDC_ARROW, LoadCursorW, NONCLIENTMETRICSW, RegisterClassExW, SPI_GETNONCLIENTMETRICS, SW_SHOW,
    SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW,
    ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

const ID_ELAPSED: i32 = 10;
const ID_EXTRAS: i32 = 11;
const ID_FOOTER: i32 = 12;
const ID_ON_TOP: i32 = 13;
const ID_MAX_ROWS: i32 = 20;
const EN_CHANGE: u32 = 0x0300;

// Layout in device-independent pixels.
const WIDTH: i32 = 460;
const HEIGHT: i32 = 330;

thread_local! {
    static FONTS: Cell<Option<(HFONT, HFONT)>> = const { Cell::new(None) };
    static CLASS: Cell<bool> = const { Cell::new(false) };
}

pub fn open() {
    if let Some(hwnd) = crate::app::SETTINGS_WINDOW.with(Cell::get) {
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    unsafe {
        let instance = GetModuleHandleW(None).expect("module").into();
        if !CLASS.with(Cell::get) {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: w!("AgentWatchProbeSettings"),
                hCursor: LoadCursorW(None, IDC_ARROW).expect("cursor"),
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                ..Default::default()
            };
            RegisterClassExW(&class);
            CLASS.with(|c| c.set(true));
        }
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AgentWatchProbeSettings"),
            w!("Agent Watch Settings \u{2014} Rows"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance),
            None,
        )
        .expect("settings window");
        crate::app::SETTINGS_WINDOW.with(|c| c.set(Some(hwnd)));

        // The window was created at 96 DPI sizes; size the client area for the monitor's DPI.
        let dpi = GetDpiForWindow(hwnd);
        let scale = |v: i32| v * dpi as i32 / 96;
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: scale(WIDTH),
            bottom: scale(HEIGHT),
        };
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(0), dpi);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            frame.right - frame.left,
            frame.bottom - frame.top,
            SWP_NOMOVE | SWP_NOZORDER,
        );

        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let _ = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut _),
            0,
            dpi,
        );
        let body: LOGFONTW = metrics.lfMessageFont;
        let mut heading = body;
        heading.lfHeight = body.lfHeight * 3 / 2;
        heading.lfWeight = FW_SEMIBOLD.0 as i32;
        let fonts = (CreateFontIndirectW(&body), CreateFontIndirectW(&heading));
        FONTS.with(|c| c.set(Some(fonts)));

        let s = crate::app::settings();
        let child =
            |class: PCWSTR, text: PCWSTR, style: u32, ex: u32, id: i32, x, y, w, h, font| {
                let c = CreateWindowExW(
                    WINDOW_EX_STYLE(ex),
                    class,
                    text,
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                    scale(x),
                    scale(y),
                    scale(w),
                    scale(h),
                    Some(hwnd),
                    Some(HMENU(id as isize as *mut _)),
                    Some(instance),
                    None,
                )
                .expect("control");
                SendMessageW(c, WM_SETFONT, Some(WPARAM(font as usize)), Some(LPARAM(1)));
                c
            };
        let (body_font, heading_font) = (fonts.0.0 as isize, fonts.1.0 as isize);
        child(
            w!("STATIC"),
            w!("Rows"),
            0,
            0,
            0,
            24,
            18,
            400,
            30,
            heading_font,
        );
        child(
            w!("STATIC"),
            w!("What each row of the widget shows. Changes apply at once."),
            0,
            0,
            0,
            24,
            54,
            420,
            20,
            body_font,
        );
        let check = |id: i32, text: PCWSTR, y: i32, on: bool| {
            let c = child(
                w!("BUTTON"),
                text,
                (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0,
                0,
                id,
                24,
                y,
                400,
                24,
                body_font,
            );
            let state = if on { BST_CHECKED } else { BST_UNCHECKED };
            SendMessageW(c, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None);
        };
        check(
            ID_ELAPSED,
            w!("Show the time since the last event"),
            90,
            s.show_elapsed,
        );
        check(
            ID_EXTRAS,
            w!("Show subagents, shells and context"),
            120,
            s.show_extras,
        );
        check(
            ID_FOOTER,
            w!("Show the usage limits line"),
            150,
            s.show_footer,
        );
        check(
            ID_ON_TOP,
            w!("Keep the widget above other windows"),
            180,
            s.on_top,
        );
        child(
            w!("STATIC"),
            w!("Rows shown at most:"),
            0,
            0,
            0,
            24,
            226,
            150,
            22,
            body_font,
        );
        let field = child(
            w!("EDIT"),
            w!(""),
            (ES_NUMBER | ES_AUTOHSCROLL) as u32 | WS_TABSTOP.0,
            WS_EX_CLIENTEDGE.0,
            ID_MAX_ROWS,
            178,
            222,
            60,
            26,
            body_font,
        );
        let value: Vec<u16> = s
            .max_rows
            .to_string()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let _ = SetWindowTextW(field, PCWSTR(value.as_ptr()));
        child(
            w!("STATIC"),
            w!("From 1 to 7."),
            0,
            0,
            0,
            248,
            226,
            150,
            22,
            body_font,
        );

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if let Ok(first) = GetDlgItem(Some(hwnd), ID_ELAPSED) {
            let _ = SetFocus(Some(first));
        }
    }
}

fn checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        let Ok(c) = GetDlgItem(Some(hwnd), id) else {
            return false;
        };
        SendMessageW(c, BM_GETCHECK, None, None).0 as u32 == BST_CHECKED.0
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (id, code) {
                (ID_ELAPSED..=ID_ON_TOP, BN_CLICKED) => {
                    let on = checked(hwnd, id);
                    crate::app::update_settings(|s| match id {
                        ID_ELAPSED => s.show_elapsed = on,
                        ID_EXTRAS => s.show_extras = on,
                        ID_FOOTER => s.show_footer = on,
                        _ => s.on_top = on,
                    });
                }
                (ID_MAX_ROWS, EN_CHANGE) => unsafe {
                    let mut buf = [0u16; 8];
                    let field = GetDlgItem(Some(hwnd), ID_MAX_ROWS).expect("field");
                    let n = GetWindowTextW(field, &mut buf) as usize;
                    if let Ok(v) = String::from_utf16_lossy(&buf[..n]).parse::<usize>()
                        && (1..=7).contains(&v)
                    {
                        crate::app::update_settings(|s| s.max_rows = v);
                    }
                },
                _ => {}
            }
            LRESULT(0)
        }
        // Static text on the window colour, not on the dialog grey.
        WM_CTLCOLORSTATIC => unsafe {
            SetBkMode(HDC(wparam.0 as *mut _), TRANSPARENT);
            LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
        },
        WM_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        },
        WM_DESTROY => {
            crate::app::SETTINGS_WINDOW.with(|c| c.set(None));
            if let Some((a, b)) = FONTS.with(|c| c.take()) {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(a.0));
                    let _ = DeleteObject(HGDIOBJ(b.0));
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
