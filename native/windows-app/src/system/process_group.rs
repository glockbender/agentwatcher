//! A started program together with every process it starts, in one job: stopping the job stops
//! them all. Git for Windows needs it: the `git.exe` on `PATH` is a launcher that runs the real
//! Git as its child (measured on Windows 10.0.22621), and ending the launcher alone would leave
//! that child holding the output pipe.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{FALSE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, GetProcessIdOfThread, OpenThread, ResumeThread,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};

/// A started command and the job that holds it and everything it starts. Dropping the group
/// stops them all, and so does the end of this process: the job is closed with it.
pub struct ProcessGroup {
    child: Child,
    job: OwnedHandle,
}

impl ProcessGroup {
    /// Starts the command with no console window, inside a new job, before it runs a single
    /// instruction.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        let job = new_job()?;
        command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        let mut child = command.spawn()?;
        // SAFETY: both handles are open; the child's has `PROCESS_ALL_ACCESS`.
        let joined = if unsafe {
            AssignProcessToJobObject(
                job.as_raw_handle() as HANDLE,
                child.as_raw_handle() as HANDLE,
            )
        } == 0
        {
            Err(io::Error::last_os_error())
        } else {
            resume(child.id())
        };
        if let Err(error) = joined {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(Self { child, job })
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Waits for the command itself to end, no longer than `deadline`: its status, or nothing when
    /// it still runs then.
    pub fn wait_until(&mut self, deadline: Instant) -> io::Result<Option<ExitStatus>> {
        loop {
            let ended = self.child.try_wait()?;
            if ended.is_some() || Instant::now() >= deadline {
                return Ok(ended);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // SAFETY: the job handle is open; its processes may already have ended.
        if unsafe { TerminateJobObject(self.job.as_raw_handle() as HANDLE, 1) } == 0 {
            let _ = self.child.kill();
        }
        // Bounded: a process stuck in the kernel must not hold the caller. Closing the job's
        // handle right after this stops whatever is left.
        // SAFETY: the child's handle is open; the wait gives up after two seconds.
        unsafe { WaitForSingleObject(self.child.as_raw_handle() as HANDLE, 2000) };
        let _ = self.child.try_wait();
    }
}

fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: no security attributes and no name: an unnamed job nothing inherits.
    let job = owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) })?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` is live and the length is its own.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle() as HANDLE,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                .map_err(io::Error::other)?,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

/// Lets the suspended process `id` run.
fn resume(id: u32) -> io::Result<()> {
    // SAFETY: no preconditions; the result is checked by `owned`.
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(size_of::<THREADENTRY32>()).map_err(io::Error::other)?,
        ..THREADENTRY32::default()
    };
    let mut resumed = 0;
    // SAFETY: `entry` is a live, writable `THREADENTRY32` whose size is set.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &raw mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == id {
            // SAFETY: no preconditions; the result is checked by `owned`.
            let thread = owned(unsafe {
                OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    FALSE,
                    entry.th32ThreadID,
                )
            })?;
            // A number names a thread only while it runs: check it still belongs to `id`.
            // SAFETY: the handle is open with `THREAD_QUERY_LIMITED_INFORMATION`.
            if unsafe { GetProcessIdOfThread(thread.as_raw_handle() as HANDLE) } != id {
                return Err(io::Error::other("A thread of the started process changed."));
            }
            // SAFETY: the handle is open with `THREAD_SUSPEND_RESUME`.
            if unsafe { ResumeThread(thread.as_raw_handle() as HANDLE) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            resumed += 1;
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &raw mut entry) } != 0;
    }
    if resumed == 0 {
        return Err(io::Error::other(
            "The started process has no thread to resume.",
        ));
    }
    Ok(())
}

/// A handle a call returned, owned, or the system's error when the call failed.
fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is an open handle nobody else owns; `OwnedHandle` closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}
