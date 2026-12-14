//! What the resource sampler asks Windows: the numbers of every process, each process's account,
//! start, memory and processor time, and the machine's memory and processor time. Only documented
//! calls; a call that fails answers nothing.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use agent_watch_core::resources::{MachineMemory, ProcessorTicks};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE};
use windows_sys::Win32::Security::{GetLengthSid, GetTokenInformation, TOKEN_QUERY, TokenUser};
use windows_sys::Win32::System::ProcessStatus::{
    EnumProcesses, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess, GetProcessTimes,
    GetSystemTimes, OpenProcessToken,
};

use super::{executable_path, open, parent};

/// What one process says about itself in one opening.
pub(crate) struct Basics {
    pub(crate) parent: u32,
    /// Hundreds of nanoseconds since 1601.
    pub(crate) created: u64,
    pub(crate) account: Option<String>,
    pub(crate) executable_path: Option<String>,
}

/// What a process costs.
pub(crate) struct Usage {
    /// `PrivateWorkingSetSize`: the process's private memory in RAM now, the number Task
    /// Manager's Memory column shows. Answered through a handle opened for limited information,
    /// equal to the performance counter `WorkingSetPrivate`: measured on Windows 10.0.22621. On a
    /// Windows that does not answer it, `PrivateUsage`, the private memory paged out included.
    pub(crate) private: u64,
    /// `WorkingSetSize`: the part of its memory in RAM now.
    pub(crate) working_set: u64,
    /// Kernel and user time, in seconds.
    pub(crate) cpu_seconds: f64,
}

/// The number of every process, as `EnumProcesses` lists them.
pub(crate) fn process_ids() -> Vec<u32> {
    let mut capacity = 1024_usize;
    loop {
        let mut ids = vec![0_u32; capacity];
        let Ok(byte_count) = u32::try_from(capacity * 4) else {
            return Vec::new();
        };
        let mut written = 0_u32;
        // SAFETY: `ids` holds `byte_count` bytes and outlives the call; `written` is a live `u32`.
        let answered = unsafe { EnumProcesses(ids.as_mut_ptr(), byte_count, &raw mut written) };
        if answered == 0 {
            return Vec::new();
        }
        // A full buffer may have cut the list short: ask again with a larger one.
        if written < byte_count {
            ids.truncate(written as usize / 4);
            return ids;
        }
        capacity *= 2;
    }
}

pub(crate) fn basics(process_id: u32) -> Option<Basics> {
    let handle = open(process_id)?;
    Some(Basics {
        parent: parent(&handle)?,
        created: times(&handle)?.0,
        account: account(&handle),
        executable_path: executable_path(&handle),
    })
}

pub(crate) fn usage(process_id: u32) -> Option<Usage> {
    let handle = open(process_id)?;
    usage_of(handle.as_raw_handle())
}

/// What this process costs, asked through its own pseudo handle.
pub(crate) fn own_usage() -> Option<Usage> {
    // SAFETY: no argument; the pseudo handle needs no closing.
    usage_of(unsafe { GetCurrentProcess() })
}

/// The account this program runs as, spelled as `basics` spells another process's.
pub(crate) fn own_account() -> Option<String> {
    // SAFETY: no argument; the pseudo handle needs no closing.
    let current = unsafe { GetCurrentProcess() };
    account_of(current)
}

fn usage_of(handle: HANDLE) -> Option<Usage> {
    let (private, working_set) = memory_of(handle)?;
    let (_, kernel, user) = times_of(handle)?;
    Some(Usage {
        private,
        working_set,
        cpu_seconds: seconds(kernel.saturating_add(user)),
    })
}

/// The process's memory as `Usage` counts it: the private working set where Windows answers it,
/// else `PrivateUsage` (ADR-0054), and the working set.
fn memory_of(handle: HANDLE) -> Option<(u64, u64)> {
    // SAFETY: plain data, for which all zeroes is a valid value.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { std::mem::zeroed() };
    if ask_memory(handle, &mut counters, size_of::<PROCESS_MEMORY_COUNTERS_EX2>())
        // A process in RAM has private pages there: a zero is a Windows that filled only the
        // older part of the structure.
        && (counters.PrivateWorkingSetSize != 0 || counters.WorkingSetSize == 0)
    {
        return Some((
            counters.PrivateWorkingSetSize as u64,
            counters.WorkingSetSize as u64,
        ));
    }
    // Windows answers the private working set only from Windows 10 22H2 and Windows 11 22H2 with
    // the update of September 2023, by Microsoft's page of the structure.
    // SAFETY: plain data, for which all zeroes is a valid value.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    if !ask_memory(
        handle,
        &mut counters,
        size_of::<PROCESS_MEMORY_COUNTERS_EX>(),
    ) {
        return None;
    }
    Some((counters.PrivateUsage as u64, counters.WorkingSetSize as u64))
}

/// `GetProcessMemoryInfo` into `counters`, one of the structures that start as
/// `PROCESS_MEMORY_COUNTERS` with `cb` first, of `size` bytes.
fn ask_memory<T>(handle: HANDLE, counters: &mut T, size: usize) -> bool {
    let Ok(size) = u32::try_from(size) else {
        return false;
    };
    let counters = std::ptr::from_mut(counters).cast::<PROCESS_MEMORY_COUNTERS>();
    // SAFETY: `counters` points at a live structure of `size` bytes that starts as the
    // `PROCESS_MEMORY_COUNTERS` the signature names, its `cb` first; the handle is open.
    unsafe {
        (*counters).cb = size;
        GetProcessMemoryInfo(handle, counters, size) != 0
    }
}

fn times(handle: &OwnedHandle) -> Option<(u64, u64, u64)> {
    times_of(handle.as_raw_handle())
}

/// Creation, kernel and user time of a process.
fn times_of(handle: HANDLE) -> Option<(u64, u64, u64)> {
    let (mut creation, mut exit, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    // SAFETY: four live `FILETIME`s; the handle is open.
    let answered = unsafe {
        GetProcessTimes(
            handle,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    };
    (answered != 0).then(|| (count(creation), count(kernel), count(user)))
}

fn account(handle: &OwnedHandle) -> Option<String> {
    account_of(handle.as_raw_handle())
}

/// The process's account as the bytes of its security identifier, in hexadecimal: two processes
/// of one account give the same text.
fn account_of(process: HANDLE) -> Option<String> {
    let mut raw: HANDLE = std::ptr::null_mut();
    // SAFETY: the process handle is open; `raw` is a live `HANDLE` to write to.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw) } == 0 {
        return None;
    }
    // SAFETY: `raw` is an open token handle nobody else owns; `OwnedHandle` closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    // Whole `u64`s, so the `TOKEN_USER` at its start is aligned; a user's entry and its
    // identifier fit in far less.
    let mut buffer = vec![0_u64; 64];
    let byte_count = u32::try_from(buffer.len() * 8).ok()?;
    let mut written = 0_u32;
    // SAFETY: the buffer holds `byte_count` bytes and outlives the call; the token is open.
    let answered = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            byte_count,
            &raw mut written,
        )
    };
    if answered == 0 {
        return None;
    }
    // SAFETY: the call succeeded, so the buffer starts with a `TOKEN_USER`, whose identifier
    // points into the same buffer, which is still alive.
    let sid = unsafe {
        buffer
            .as_ptr()
            .cast::<windows_sys::Win32::Security::TOKEN_USER>()
            .read()
    }
    .User
    .Sid;
    let start = sid.addr().checked_sub(buffer.as_ptr().addr())?;
    // SAFETY: `sid` is the valid identifier the call wrote.
    let length = unsafe { GetLengthSid(sid) } as usize;
    if start.checked_add(length)? > buffer.len() * 8 {
        return None;
    }
    // SAFETY: checked above: `length` bytes at `sid` lie inside the live buffer.
    let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), length) };
    Some(bytes.iter().fold(String::new(), |mut text, byte| {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// The machine's memory. Windows names no pressure level beside the counts.
pub(crate) fn machine_memory() -> Option<MachineMemory> {
    // SAFETY: plain data, for which all zeroes is a valid value.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?;
    // SAFETY: `status` is a live `MEMORYSTATUSEX` whose length field says its size.
    if unsafe { GlobalMemoryStatusEx(&raw mut status) } == 0 {
        return None;
    }
    let physical_used = status.ullTotalPhys.saturating_sub(status.ullAvailPhys);
    // The commit limit is the RAM and the page files together; what is committed past the RAM in
    // use is counted as the page files' share.
    let swap_total = status.ullTotalPageFile.saturating_sub(status.ullTotalPhys);
    let committed = status
        .ullTotalPageFile
        .saturating_sub(status.ullAvailPageFile);
    Some(MachineMemory {
        physical: status.ullTotalPhys,
        used: Some(physical_used),
        swap_used: committed.saturating_sub(physical_used).min(swap_total),
        swap_total,
        pressure: None,
    })
}

/// The processor time of the whole machine since it started, in hundreds of nanoseconds. The
/// kernel time Windows gives includes the idle time.
pub(crate) fn processor_ticks() -> Option<ProcessorTicks> {
    let (mut idle, mut kernel, mut user) = (zero(), zero(), zero());
    // SAFETY: three live `FILETIME`s.
    if unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) } == 0 {
        return None;
    }
    let total = count(kernel).saturating_add(count(user));
    // SAFETY: no pointer is passed.
    let cores = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    (cores > 0).then(|| ProcessorTicks {
        busy: total.saturating_sub(count(idle)),
        total,
        cores,
    })
}

const fn zero() -> FILETIME {
    FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    }
}

fn count(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a process's processor time stays far below 2^53 hundreds of nanoseconds"
)]
fn seconds(hundreds_of_nanoseconds: u64) -> f64 {
    hundreds_of_nanoseconds as f64 / 10_000_000.0
}
