//! Windows, asked one process at a time through one handle (ADR-0039): the parent from
//! `NtQueryInformationProcess` with `ProcessBasicInformation`, the path from
//! `QueryFullProcessImageNameW`, the creation time from `GetProcessTimes`, and the command line
//! from `NtQueryInformationProcess` with `ProcessCommandLineInformation`, which Microsoft does not
//! document and which works with `PROCESS_QUERY_LIMITED_INFORMATION` (measured on Windows
//! 10.0.22621). A call that fails answers nothing.
#![expect(
    unsafe_code,
    reason = "Win32 is reached only through unsafe calls; ADR-0039 keeps them in this module"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use agent_watch_core::Moment;
use agent_watch_core::process::{PathSpelling, command_line_arguments};
use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{FILETIME, UNICODE_STRING};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use crate::Process;

pub(crate) mod machine;
pub(crate) mod process_wait;

pub(crate) const PATH_SPELLING: PathSpelling = PathSpelling {
    backslash_separates: true,
    program_suffix: ".exe",
};

/// A process keeps the number of the process that started it, which Windows may since have handed
/// to another: a parent created after its child is not its parent.
pub(crate) const PARENT_NUMBER_MAY_BE_STALE: bool = true;

/// A process's start in hundreds of nanoseconds since 1601, as a moment.
pub(crate) fn moment(created: u64) -> Option<Moment> {
    const AT_UNIX_EPOCH: i64 = 116_444_736_000_000_000;
    let since_unix = i64::try_from(created).ok()?.checked_sub(AT_UNIX_EPOCH)?;
    Some(Moment::from_unix_nanoseconds(since_unix.checked_mul(100)?))
}

pub(crate) fn process(process_id: u32) -> Option<Process> {
    let handle = open(process_id)?;
    Some(Process {
        parent: parent(&handle),
        executable_path: executable_path(&handle),
        created: created(&handle),
        // Every process Windows opens has a path; a name of its own it does not keep.
        command_name: None,
    })
}

/// The words the process was started with: its command line, split by the core as a C program
/// splits its own.
pub(crate) fn arguments(process_id: u32) -> Option<Vec<String>> {
    command_line(process_id).map(|line| command_line_arguments(&line))
}

/// The command line the process was started with, as one string.
fn command_line(process_id: u32) -> Option<String> {
    // The header, then at most 32 767 units of text: the longest command line Windows takes.
    const HEADER: usize = size_of::<UNICODE_STRING>();
    let handle = open(process_id)?;
    // Whole `u64`s, so the header at its start is aligned as `UNICODE_STRING` needs.
    let mut buffer = vec![0_u64; (HEADER + 32_768 * 2).div_ceil(8)];
    let byte_count = buffer.len() * 8;
    let mut written = 0_u32;
    // SAFETY: the buffer holds `byte_count` bytes and lives until the end of this function; the
    // handle is open; `written` is a live `u32`.
    let status = unsafe {
        NtQueryInformationProcess(
            handle.as_raw_handle(),
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            u32::try_from(byte_count).ok()?,
            &raw mut written,
        )
    };
    if status < 0 {
        return None;
    }
    // SAFETY: the call succeeded, so the buffer starts with a `UNICODE_STRING`, and a `u64`
    // buffer is aligned for it.
    let text: UNICODE_STRING = unsafe { buffer.as_ptr().cast::<UNICODE_STRING>().read() };
    // The text has to lie in the buffer, after the header, or it is not read at all.
    let offset = text.Buffer.addr().checked_sub(buffer.as_ptr().addr())?;
    let length = usize::from(text.Length);
    if offset < HEADER || offset % 2 != 0 || offset.checked_add(length)? > byte_count {
        return None;
    }
    // SAFETY: checked above: `length / 2` units at `text.Buffer` lie inside the live buffer, at
    // an even offset from its aligned start.
    let units = unsafe { std::slice::from_raw_parts(text.Buffer, length / 2) };
    String::from_utf16(units).ok()
}

fn open(process_id: u32) -> Option<OwnedHandle> {
    // SAFETY: no pointer is passed; the result is checked before it is used.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is an open process handle nobody else owns; `OwnedHandle` closes it.
    Some(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn parent(handle: &OwnedHandle) -> Option<u32> {
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut information: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let mut written = 0_u32;
    // SAFETY: `information` is a live `PROCESS_BASIC_INFORMATION` of the size passed; the handle
    // is open.
    let status = unsafe {
        NtQueryInformationProcess(
            handle.as_raw_handle(),
            ProcessBasicInformation,
            (&raw mut information).cast(),
            u32::try_from(size_of::<PROCESS_BASIC_INFORMATION>()).ok()?,
            &raw mut written,
        )
    };
    if status < 0 {
        return None;
    }
    u32::try_from(information.InheritedFromUniqueProcessId).ok()
}

fn executable_path(handle: &OwnedHandle) -> Option<String> {
    let mut buffer = vec![0_u16; 32_768];
    let mut size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: the buffer holds `size` units and outlives the call, which writes at most that many
    // and says how many it wrote; the handle is open.
    let written = unsafe {
        QueryFullProcessImageNameW(
            handle.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &raw mut size,
        )
    };
    if written == 0 {
        return None;
    }
    String::from_utf16(buffer.get(..usize::try_from(size).ok()?)?).ok()
}

fn created(handle: &OwnedHandle) -> Option<u64> {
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
    (answered != 0)
        .then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}
