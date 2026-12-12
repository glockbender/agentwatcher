//! The Win32 half of `run_ending`: one handle, asked and then used.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use agent_watch_core::Moment;
use windows_sys::Win32::Foundation::{FALSE, FILETIME};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
};

use crate::run_ending::RunEnding;

/// The exit code a terminated run is left with.
const EXIT_CODE: u32 = 1;

pub fn terminate(process_id: u32, not_started_after: Moment) -> RunEnding {
    // SAFETY: a plain call; a number no process holds answers a null handle.
    let raw = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            FALSE,
            process_id,
        )
    };
    if raw.is_null() {
        return RunEnding::Gone;
    }
    // SAFETY: the handle was just opened and is owned here alone.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    match started(&handle) {
        Some(started) if started <= not_started_after => {}
        Some(_) => return RunEnding::Younger,
        None => return RunEnding::Failed,
    }
    // SAFETY: the handle is open and holds `PROCESS_TERMINATE`.
    if unsafe { TerminateProcess(handle.as_raw_handle(), EXIT_CODE) } == 0 {
        RunEnding::Failed
    } else {
        RunEnding::Ended
    }
}

/// When the handle's process started, counted as `agent_watch_lookup::start_time` counts it.
fn started(handle: &OwnedHandle) -> Option<Moment> {
    const AT_UNIX_EPOCH: i64 = 116_444_736_000_000_000;
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: four live `FILETIME`s; the handle is open.
    let answered = unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if answered == 0 {
        return None;
    }
    let count = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    let since_unix = i64::try_from(count).ok()?.checked_sub(AT_UNIX_EPOCH)?;
    Some(Moment::from_unix_nanoseconds(since_unix.checked_mul(100)?))
}
