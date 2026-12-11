//! The desktop's top-level windows, through `EnumWindows`: for each, its class, the process the
//! system names for it and its owner. A title is never read.

use std::panic::{AssertUnwindSafe, catch_unwind};

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowThreadProcessId,
};
use windows_sys::core::BOOL;

use crate::console_window::TopWindow;

/// The longest class name Windows keeps is 256 units.
const CLASS_UNIT_COUNT: usize = 257;

/// Every top-level window the system lists now. A window it says nothing about is left out.
pub(crate) fn top_windows() -> Vec<TopWindow> {
    let mut found: Vec<TopWindow> = Vec::new();
    // SAFETY: the parameter is the address of `found`, which outlives the call; `EnumWindows`
    // calls `collect` only before it returns, on this thread, and `collect` reads the address as
    // the `Vec<TopWindow>` it is.
    unsafe {
        EnumWindows(
            Some(collect),
            (&raw mut found).expose_provenance().cast_signed(),
        )
    };
    found
}

/// Adds one window to the list `found` points at and asks for the next.
///
/// # Safety
///
/// `found` is the address of a live `Vec<TopWindow>` that nothing else uses during the call.
unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
    // Nothing may unwind into Windows: a panic here ends the listing instead.
    let added = catch_unwind(AssertUnwindSafe(|| {
        let Some(described) = describe(window) else {
            return;
        };
        let list = std::ptr::with_exposed_provenance_mut::<Vec<TopWindow>>(found.cast_unsigned());
        // SAFETY: the caller hands the address of a live list nobody else touches meanwhile.
        if let Some(list) = unsafe { list.as_mut() } {
            list.push(described);
        }
    }));
    BOOL::from(added.is_ok())
}

/// One window's class, process and owner, or `None` when the system names no process or class.
fn describe(window: HWND) -> Option<TopWindow> {
    let mut process_id = 0_u32;
    // SAFETY: `process_id` is a live `u32`; a window that is gone answers 0.
    let thread = unsafe { GetWindowThreadProcessId(window, &raw mut process_id) };
    if thread == 0 {
        return None;
    }
    let mut class = [0_u16; CLASS_UNIT_COUNT];
    // SAFETY: the buffer holds `CLASS_UNIT_COUNT` units, which the call is told and never
    // exceeds; it answers how many it wrote, without the closing zero.
    let written = unsafe {
        GetClassNameW(
            window,
            class.as_mut_ptr(),
            i32::try_from(CLASS_UNIT_COUNT).ok()?,
        )
    };
    let class = String::from_utf16(class.get(..usize::try_from(written).ok()?)?).ok()?;
    if class.is_empty() {
        return None;
    }
    // SAFETY: no pointer is passed; a window without an owner answers null.
    let owner = unsafe { GetWindow(window, GW_OWNER) };
    Some(TopWindow {
        handle: window.addr().cast_signed(),
        process_id,
        class,
        owner: (!owner.is_null()).then(|| owner.addr().cast_signed()),
    })
}
