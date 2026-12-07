//! The notification-area icon and its menu. It has a hidden window of its own: the shell sends
//! the icon's clicks there, and the menu needs a foreground window to close properly.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    HICON, HMENU, ICONINFO, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW,
    RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SystemParametersInfoW, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_NULL,
    WNDCLASSEXW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::rows::{ROWS, SUMMARY};

const CALLBACK: u32 = WM_APP + 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
/// Opens the menu at the icon, for screenshots.
const OPEN_MENU: u32 = WM_APP + 2;
const ID_TOGGLE: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_QUIT: usize = 3;
const ID_SESSION: usize = 100;

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static ICON: Cell<Option<HICON>> = const { Cell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

pub fn create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module").into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: w!("AgentWatchProbeTray"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        // A top-level window that is never shown: message-only windows miss "TaskbarCreated".
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AgentWatchProbeTray"),
            w!("Agent Watch tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .expect("tray window");
        WINDOW.with(|c| c.set(Some(hwnd)));
        TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(w!("TaskbarCreated"))));
        ICON.with(|c| c.set(Some(sphere_icon())));
        add();
    }
}

fn data() -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: WINDOW.with(Cell::get).expect("tray window"),
        uID: 1,
        ..Default::default()
    };
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    nid
}

fn add() {
    let mut nid = data();
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = CALLBACK;
    nid.hIcon = ICON.with(Cell::get).expect("icon");
    let tip: Vec<u16> = format!("Agent Watch \u{2014} {SUMMARY}")
        .encode_utf16()
        .collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

pub fn open_menu_later() {
    let hwnd = WINDOW.with(Cell::get).expect("tray window");
    unsafe {
        let _ = PostMessageW(Some(hwnd), OPEN_MENU, WPARAM(0), LPARAM(0));
    }
}

pub fn remove() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data());
    }
}

/// A small orb, drawn pixel by pixel into a 32-bit DIB with premultiplied alpha.
fn sphere_icon() -> HICON {
    unsafe {
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib");
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let r = size as f32 / 2.0;
        for y in 0..size {
            for x in 0..size {
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                let d = (dx * dx + dy * dy).sqrt();
                let coverage = (r - 0.5 - d + 0.5).clamp(0.0, 1.0);
                // Light from the top left: a lighter green towards the highlight.
                let light = (1.0
                    - ((dx + r * 0.35).powi(2) + (dy + r * 0.35).powi(2)).sqrt() / (r * 1.6))
                    .clamp(0.0, 1.0);
                let (cr, cg, cb) = (
                    60.0 + 140.0 * light,
                    190.0 + 60.0 * light,
                    90.0 + 120.0 * light,
                );
                let a = coverage;
                pixels[(y * size + x) as usize] = ((a * 255.0) as u32) << 24
                    | ((cr * a) as u32) << 16
                    | ((cg * a) as u32) << 8
                    | (cb * a) as u32;
            }
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .expect("icon");
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));
        icon
    }
}

fn show_menu(hwnd: HWND, at: POINT) {
    unsafe {
        let menu: HMENU = CreatePopupMenu().expect("menu");
        let text = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
        let summary = text(SUMMARY);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(summary.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let items: Vec<Vec<u16>> = ROWS
            .iter()
            .map(|r| text(&format!("{}\t{}", r.title, r.elapsed)))
            .collect();
        for (i, item) in items.iter().enumerate() {
            let _ = AppendMenuW(menu, MF_STRING, ID_SESSION + i, PCWSTR(item.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let shown = if crate::widget::is_visible() {
            MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(menu, MF_STRING | shown, ID_TOGGLE, w!("Show widget"));
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, w!("Settings\u{2026}"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Quit Agent Watch"));

        // Without this the menu does not close when the person clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(
            menu,
            (TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            at.x,
            at.y,
            hwnd,
            None,
        )
        .0 as usize;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match chosen {
            ID_TOGGLE => crate::widget::set_visible(!crate::widget::is_visible()),
            ID_SETTINGS => crate::settings::open(),
            ID_QUIT => crate::app::quit(),
            _ => {}
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == CALLBACK {
        // NOTIFYICON_VERSION_4: the event is in the low word of lParam, the anchor in wParam.
        let event = (lparam.0 & 0xFFFF) as u32;
        let at = POINT {
            x: (wparam.0 & 0xFFFF) as i16 as i32,
            y: ((wparam.0 >> 16) & 0xFFFF) as i16 as i32,
        };
        match event {
            WM_CONTEXTMENU => show_menu(hwnd, at),
            NIN_SELECT | NIN_KEYSELECT => {
                crate::widget::set_visible(!crate::widget::is_visible());
            }
            _ => {}
        }
        return LRESULT(0);
    }
    if msg == OPEN_MENU {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        // An icon in the overflow flyout has no place of its own: use the corner of the
        // work area, where the flyout opens.
        let at = match unsafe { Shell_NotifyIconGetRect(&id) } {
            Ok(rect) => POINT {
                x: rect.left,
                y: rect.top,
            },
            Err(_) => {
                let mut work = RECT::default();
                let _ = unsafe {
                    SystemParametersInfoW(
                        SPI_GETWORKAREA,
                        0,
                        Some(&mut work as *mut RECT as *mut _),
                        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                    )
                };
                POINT {
                    x: work.right - 16,
                    y: work.bottom - 8,
                }
            }
        };
        show_menu(hwnd, at);
        return LRESULT(0);
    }
    if msg == TASKBAR_CREATED.with(Cell::get) {
        // Explorer restarted: the icon is gone and must be added again.
        add();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
