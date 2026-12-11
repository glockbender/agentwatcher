//! macOS, asked one process at a time (ADR-0039): the parent, the start and the name the kernel
//! keeps from `proc_pidinfo` with `PROC_PIDTBSDINFO`, the path from `proc_pidpath`, the arguments
//! from `sysctl` with `KERN_PROCARGS2`. Swift reads the first three from `sysctl` with
//! `KERN_PROC_PID` instead; `libc` describes `proc_bsdinfo` and not `kinfo_proc`, so this module
//! lays out no kernel structure by hand. A call that fails answers nothing.
#![expect(
    unsafe_code,
    reason = "the kernel is reached only through unsafe calls; ADR-0039 keeps them in this module"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::{c_char, c_int, c_uint};

use agent_watch_core::Moment;
use agent_watch_core::process::PathSpelling;

use super::start_buffer;
use crate::Process;

pub(crate) const PATH_SPELLING: PathSpelling = PathSpelling {
    backslash_separates: false,
    program_suffix: "",
};

/// The kernel answers with a process's live parent: one whose parent ended is handed to
/// `launchd`, so the number is never somebody else's.
pub(crate) const PARENT_NUMBER_MAY_BE_STALE: bool = false;

/// A process's start in microseconds since 1970, as a moment.
pub(crate) fn moment(created: u64) -> Option<Moment> {
    Some(Moment::from_unix_nanoseconds(
        i64::try_from(created).ok()?.checked_mul(1_000)?,
    ))
}

/// The process, from its full record, or from its short one when the full one is refused: the
/// kernel may keep the full record of another account's process — root's `login` above a Terminal
/// shell — from this one. The short record has no start.
pub(crate) fn process(process_id: u32) -> Option<Process> {
    let process_id = c_int::try_from(process_id).ok()?;
    if let Some(info) = bsd_info(process_id) {
        return Some(Process {
            parent: Some(info.pbi_ppid),
            executable_path: executable_path(process_id),
            created: info
                .pbi_start_tvsec
                .checked_mul(1_000_000)
                .and_then(|microseconds| microseconds.checked_add(info.pbi_start_tvusec)),
            command_name: command_name(&info.pbi_comm),
        });
    }
    let info = bsd_short_info(process_id)?;
    Some(Process {
        parent: Some(info.pbsi_ppid),
        executable_path: executable_path(process_id),
        created: None,
        command_name: command_name(&info.pbsi_comm),
    })
}

/// The words the process was started with, the program first.
pub(crate) fn arguments(process_id: u32) -> Option<Vec<String>> {
    let mut name: [c_int; 3] = [
        libc::CTL_KERN,
        libc::KERN_PROCARGS2,
        c_int::try_from(process_id).ok()?,
    ];
    let name_length = c_uint::try_from(name.len()).ok()?;
    let mut size = 0_usize;
    // SAFETY: `name` holds `name_length` live integers; with no buffer the call only writes the
    // size it needs into the live `size`.
    let asked = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name_length,
            std::ptr::null_mut(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if asked != 0 || size <= size_of::<i32>() {
        return None;
    }
    let mut buffer = vec![0_u8; size];
    // SAFETY: `buffer` holds `size` bytes and the call writes at most `size`, then says in `size`
    // how many it wrote.
    let read = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name_length,
            buffer.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 || size <= size_of::<i32>() {
        return None;
    }
    buffer.truncate(size);
    Some(start_buffer::arguments(&buffer))
}

/// The kernel's record of the process, or `None` when there is no such process or the call did
/// not fill the whole record about it.
fn bsd_info(process_id: c_int) -> Option<libc::proc_bsdinfo> {
    let size = c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `proc_bsdinfo` holds integers and arrays of them, for which all zeros is a value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a live `proc_bsdinfo` of `size` bytes, and the call writes at most `size`.
    let written = unsafe {
        libc::proc_pidinfo(
            process_id,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (written == size && i64::from(info.pbi_pid) == i64::from(process_id)).then_some(info)
}

/// The kernel's short record of the process, under the same checks as the full one.
fn bsd_short_info(process_id: c_int) -> Option<libc::proc_bsdshortinfo> {
    let size = c_int::try_from(size_of::<libc::proc_bsdshortinfo>()).ok()?;
    // SAFETY: `proc_bsdshortinfo` holds integers and arrays of them, for which all zeros is a
    // value.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a live `proc_bsdshortinfo` of `size` bytes, and the call writes at most
    // `size`.
    let written = unsafe {
        libc::proc_pidinfo(
            process_id,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (written == size && i64::from(info.pbsi_pid) == i64::from(process_id)).then_some(info)
}

/// The executable behind the process, or `None` when the kernel will not say.
fn executable_path(process_id: c_int) -> Option<String> {
    let mut buffer = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let capacity = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` holds `capacity` bytes, and the call writes at most that many.
    let written = unsafe { libc::proc_pidpath(process_id, buffer.as_mut_ptr().cast(), capacity) };
    let written = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)?;
    let path = buffer.get(..written)?;
    let path = path.split(|byte| *byte == 0).next().unwrap_or(path);
    (!path.is_empty()).then(|| String::from_utf8_lossy(path).into_owned())
}

/// The name the process runs under, at most 16 bytes, as Swift reads `p_comm`.
fn command_name(name: &[c_char]) -> Option<String> {
    let bytes: Vec<u8> = name
        .iter()
        .map(|character| u8::from_ne_bytes(character.to_ne_bytes()))
        .take_while(|byte| *byte != 0)
        .collect();
    (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{bsd_info, process};

    /// `launchd` is process 1 and root's, so a test run by anybody else asks about another
    /// account's process. It prints which record answered, for the Mac session to report.
    #[test]
    fn another_accounts_process_is_answered_for() {
        println!(
            "the full record of launchd answered: {}",
            bsd_info(1).is_some()
        );
        let launchd = process(1).expect("launchd answers");
        assert_eq!(launchd.parent, Some(0));
        assert_eq!(launchd.command_name.as_deref(), Some("launchd"));
        assert_eq!(launchd.executable_path.as_deref(), Some("/sbin/launchd"));
    }
}
