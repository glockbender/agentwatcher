//! The widget: a layered, topmost, non-activating popup that draws its rows with Direct2D into a
//! 32-bit DIB and hands the pixels to `UpdateLayeredWindow`.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HDC, HGDIOBJ,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowRect, HTCLIENT, HWND_NOTOPMOST,
    HWND_TOPMOST, IDC_SIZEALL, IsWindowVisible, LoadCursorW, MA_NOACTIVATE, RegisterClassExW,
    SPI_GETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursor, SetWindowPos, ShowWindow,
    SystemParametersInfoW, ULW_ALPHA, UpdateLayeredWindow, WM_DPICHANGED, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::rows::{FOOTER, ROWS};

// Layout in device-independent pixels.
const WIDTH: f32 = 380.0;
const PAD: f32 = 10.0;
const ROW_H: f32 = 26.0;
const FOOTER_H: f32 = 30.0;
const RADIUS: f32 = 12.0;

struct Renderer {
    factory: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    title: IDWriteTextFormat,
    mono: IDWriteTextFormat,
    extras: IDWriteTextFormat,
    footer: IDWriteTextFormat,
}

#[derive(Clone, Copy, Default)]
struct Pointer {
    /// Cursor in screen pixels when the button went down, and the window's origin then.
    press: Option<(POINT, POINT)>,
    dragging: bool,
    hover: Option<usize>,
    selected: Option<usize>,
    tracking: bool,
}

thread_local! {
    static HWND_CELL: Cell<Option<HWND>> = const { Cell::new(None) };
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static POINTER: Cell<Pointer> = Cell::new(Pointer::default());
}

fn hwnd() -> HWND {
    HWND_CELL.with(Cell::get).expect("widget window")
}

pub fn create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module").into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: w!("AgentWatchProbeWidget"),
            hCursor: LoadCursorW(None, IDC_SIZEALL).expect("cursor"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let ex = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(
            ex,
            w!("AgentWatchProbeWidget"),
            w!("Agent Watch widget"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
        .expect("widget window");
        HWND_CELL.with(|c| c.set(Some(hwnd)));

        let factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).expect("d2d");
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 0.0,
            dpiY: 0.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = factory.CreateDCRenderTarget(&props).expect("dc target");
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("dwrite");
        let format = |family: PCWSTR, weight: DWRITE_FONT_WEIGHT, size: f32, align| {
            let f = dw
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .expect("text format");
            f.SetTextAlignment(align).expect("align");
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                .expect("paragraph");
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)
                .expect("wrap");
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let sign = dw.CreateEllipsisTrimmingSign(&f).expect("ellipsis");
            f.SetTrimming(&trimming, &sign).expect("trimming");
            f
        };
        let leading: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_LEADING;
        let renderer = Renderer {
            title: format(
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                15.0,
                leading,
            ),
            mono: format(
                w!("Cascadia Mono"),
                DWRITE_FONT_WEIGHT_MEDIUM,
                13.0,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            ),
            extras: format(
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.0,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            ),
            footer: format(
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                13.0,
                leading,
            ),
            factory,
            target,
        };
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));

        // Top right of the work area of the primary monitor.
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .expect("work area");
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let x = work.right - ((WIDTH + 24.0) * scale) as i32;
        let y = work.top + (24.0 * scale) as i32;
        render(Some(POINT { x, y }));
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub fn is_visible() -> bool {
    unsafe { IsWindowVisible(hwnd()).as_bool() }
}

pub fn set_visible(visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd(), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

pub fn settings_changed() {
    let s = crate::app::settings();
    unsafe {
        let after = if s.on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            hwnd(),
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    render(None);
}

fn visible_rows() -> usize {
    crate::app::settings().max_rows.clamp(1, ROWS.len())
}

fn height_dip() -> f32 {
    let footer = if crate::app::settings().show_footer {
        FOOTER_H
    } else {
        0.0
    };
    PAD * 2.0 + ROW_H * visible_rows() as f32 + footer
}

fn rgb(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Draws the widget and puts it on screen. `origin` moves the window; `None` keeps its place.
fn render(origin: Option<POINT>) {
    let hwnd = hwnd();
    let s = crate::app::settings();
    let pointer = POINTER.with(Cell::get);
    unsafe {
        let dpi = GetDpiForWindow(hwnd) as f32;
        let scale = dpi / 96.0;
        let w = (WIDTH * scale).ceil() as i32;
        let h = (height_dip() * scale).ceil() as i32;

        let screen_dc = HDC::default();
        let mem = CreateCompatibleDC(Some(screen_dc));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap =
            CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib");
        let old = SelectObject(mem, HGDIOBJ(bitmap.0));

        RENDERER.with(|r| {
            let r = r.borrow();
            let r = r.as_ref().expect("renderer");
            let t = &r.target;
            t.BindDC(
                mem,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
            )
            .expect("bind");
            t.SetDpi(dpi, dpi);
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            t.BeginDraw();
            t.Clear(Some(&rgb(0, 0.0)));
            let brush = |c: u32, a: f32| t.CreateSolidColorBrush(&rgb(c, a), None).expect("brush");

            let bg = brush(0x1F3549, 0.90);
            let full = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: WIDTH,
                bottom: height_dip(),
            };
            t.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: full,
                    radiusX: RADIUS,
                    radiusY: RADIUS,
                },
                &bg,
            );

            let text = brush(0xF4F6F8, 1.0);
            let dim = brush(0xB8C4CF, 1.0);
            let hover = brush(0xFFFFFF, 0.10);
            let selected = brush(0x5FA8FF, 0.28);
            for (i, row) in ROWS.iter().take(visible_rows()).enumerate() {
                let top = PAD + ROW_H * i as f32;
                let mid = top + ROW_H / 2.0;
                let band = D2D_RECT_F {
                    left: 4.0,
                    top,
                    right: WIDTH - 4.0,
                    bottom: top + ROW_H,
                };
                if pointer.selected == Some(i) {
                    t.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: band,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &selected,
                    );
                } else if pointer.hover == Some(i) {
                    t.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: band,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &hover,
                    );
                }
                let mut x = 12.0;
                if s.show_elapsed {
                    let label: Vec<u16> = row.elapsed.encode_utf16().collect();
                    t.DrawText(
                        &label,
                        &r.mono,
                        &D2D_RECT_F {
                            left: x,
                            top,
                            right: x + 32.0,
                            bottom: top + ROW_H,
                        },
                        &dim,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    x += 40.0;
                }
                let lamp = brush(row.lamp, 1.0);
                let ellipse = D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 { X: x + 6.0, Y: mid },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                if row.hollow {
                    t.DrawEllipse(&ellipse, &lamp, 2.5, None);
                } else {
                    t.FillEllipse(&ellipse, &lamp);
                }
                x += 22.0;
                let right = if s.show_extras && !row.extras.is_empty() {
                    let label: Vec<u16> = row.extras.encode_utf16().collect();
                    t.DrawText(
                        &label,
                        &r.extras,
                        &D2D_RECT_F {
                            left: WIDTH - 110.0,
                            top,
                            right: WIDTH - 14.0,
                            bottom: top + ROW_H,
                        },
                        &text,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    WIDTH - 116.0
                } else {
                    WIDTH - 14.0
                };
                let label: Vec<u16> = row.title.encode_utf16().collect();
                t.DrawText(
                    &label,
                    &r.title,
                    &D2D_RECT_F {
                        left: x,
                        top,
                        right,
                        bottom: top + ROW_H,
                    },
                    &text,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if s.show_footer {
                let top = PAD + ROW_H * visible_rows() as f32;
                let line = brush(0xFFFFFF, 0.18);
                t.FillRectangle(
                    &D2D_RECT_F {
                        left: 10.0,
                        top: top + 3.0,
                        right: WIDTH - 10.0,
                        bottom: top + 4.0,
                    },
                    &line,
                );
                let label: Vec<u16> = FOOTER.encode_utf16().collect();
                t.DrawText(
                    &label,
                    &r.footer,
                    &D2D_RECT_F {
                        left: 12.0,
                        top: top + 4.0,
                        right: WIDTH - 12.0,
                        bottom: top + FOOTER_H,
                    },
                    &dim,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            t.EndDraw(None, None).expect("end draw");
            let _ = &r.factory;
        });

        let mut place = RECT::default();
        let _ = GetWindowRect(hwnd, &mut place);
        let dst = origin.unwrap_or(POINT {
            x: place.left,
            y: place.top,
        });
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&dst),
            Some(&size),
            Some(mem),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .expect("update layered window");

        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem);
    }
}

fn row_at(y_px: i32) -> Option<usize> {
    let scale = unsafe { GetDpiForWindow(hwnd()) } as f32 / 96.0;
    let y = y_px as f32 / scale - PAD;
    if y < 0.0 {
        return None;
    }
    let i = (y / ROW_H) as usize;
    (i < visible_rows()).then_some(i)
}

fn y_of(lparam: LPARAM) -> i32 {
    ((lparam.0 >> 16) & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // A click must never take focus from whatever the person is typing into.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => unsafe {
            let _ = SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
            LRESULT(1)
        },
        WM_LBUTTONDOWN => unsafe {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let mut place = RECT::default();
            let _ = GetWindowRect(hwnd, &mut place);
            POINTER.with(|p| {
                let mut v = p.get();
                v.press = Some((
                    cursor,
                    POINT {
                        x: place.left,
                        y: place.top,
                    },
                ));
                v.dragging = false;
                p.set(v);
            });
            SetCapture(hwnd);
            LRESULT(0)
        },
        WM_MOUSEMOVE => unsafe {
            let mut v = POINTER.with(Cell::get);
            if let Some((start, origin)) = v.press {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                let (dx, dy) = (cursor.x - start.x, cursor.y - start.y);
                let slop = (4 * GetDpiForWindow(hwnd) / 96) as i32;
                if v.dragging || dx.abs() > slop || dy.abs() > slop {
                    v.dragging = true;
                    POINTER.with(|p| p.set(v));
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        origin.x + dx,
                        origin.y + dy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return LRESULT(0);
            }
            if !v.tracking {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                v.tracking = true;
            }
            let hover = row_at(y_of(lparam));
            let changed = hover != v.hover;
            v.hover = hover;
            POINTER.with(|p| p.set(v));
            if changed {
                render(None);
            }
            LRESULT(0)
        },
        WM_MOUSELEAVE => {
            POINTER.with(|p| {
                let mut v = p.get();
                v.hover = None;
                v.tracking = false;
                p.set(v);
            });
            render(None);
            LRESULT(0)
        }
        WM_LBUTTONUP => unsafe {
            let v = POINTER.with(Cell::get);
            let _ = ReleaseCapture();
            let clicked = v.press.is_some() && !v.dragging;
            POINTER.with(|p| {
                let mut v = p.get();
                v.press = None;
                v.dragging = false;
                if clicked {
                    let row = row_at(y_of(lparam));
                    v.selected = if v.selected == row { None } else { row };
                }
                p.set(v);
            });
            if clicked {
                render(None);
            }
            LRESULT(0)
        },
        WM_DPICHANGED => {
            let suggested = unsafe { *(lparam.0 as *const RECT) };
            render(Some(POINT {
                x: suggested.left,
                y: suggested.top,
            }));
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
