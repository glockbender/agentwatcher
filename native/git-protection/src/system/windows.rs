//! The Windows half ([ADR-0031](../../../../docs/adr/0031-git-protection-runs-on-every-system-behind-one-module.md)).
//! Every handle this file opens is held by an `OwnedHandle`, which closes it.
#![expect(
    unsafe_code,
    reason = "Win32 is reached only through unsafe calls; ADR-0031 keeps them in this module"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_PIPE_CONNECTED_STATE, FILE_PIPE_LOCAL_INFORMATION, FilePipeLocalInformation,
    NtQueryInformationFile,
};
use windows_sys::Win32::Foundation::{
    FALSE, FILETIME, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, TRUE,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, FILE_TYPE_UNKNOWN, GetFileType};
use windows_sys::Win32::System::Console::{
    CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, GetStdHandle, STD_ERROR_HANDLE,
    STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentProcess, GetProcessIdOfThread, GetProcessTimes,
    OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, ResumeThread,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};
use windows_sys::core::BOOL;

mod dialog;
pub use dialog::confirmation_dialog;

/// The name `git` is found under in a folder of `PATH`.
pub const GIT_EXECUTABLE: &str = "git.exe";

const GONE: &str = "The calling process is no longer available.";

/// A program that cannot start is an error to answer with, not a window. Without this Windows says
/// so in a window of its own and the call waits until a person closes it: a damaged `git.exe`
/// first on `PATH` left the agent without an answer (measured on Windows 10.0.22621). The programs
/// started from here inherit it.
pub fn answer_errors_without_windows() {
    // SAFETY: takes a set of flags and no pointer; called before another thread starts a program.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
}

/// The path with every link resolved, in the form a person reads and Git accepts. Windows
/// resolves a path into the form `\\?\C:\…`, which PowerShell and a person do not expect; it is
/// dropped where the plain path names the same file.
pub fn canonical(path: &std::path::Path) -> io::Result<std::path::PathBuf> {
    let resolved = std::fs::canonicalize(path)?;
    Ok(resolved
        .to_str()
        .and_then(plain)
        .map_or(resolved.clone(), std::path::PathBuf::from))
}

/// `\\?\C:\…` without its prefix, when Windows reads the rest as the same path: under the old
/// length limit, and without a component that the plain form changes.
fn plain(verbatim: &str) -> Option<&str> {
    let rest = verbatim.strip_prefix(r"\\?\")?;
    let bytes = rest.as_bytes();
    if !matches!(bytes, [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic())
        || rest.len() >= 260
        || rest.contains('/')
    {
        return None;
    }
    let changed = rest[3..].split('\\').any(|name| {
        (name.is_empty() && rest.len() > 3) || crate::domain::windows_changes_name(name)
    });
    (!changed).then_some(rest)
}

/// The form a repository path takes as a key of the rules table. Windows reads `C:\Work`,
/// `c:/work/` and `\\?\C:\Work` as one folder, so the key ignores letter case, the slash, a
/// trailing separator and the verbatim prefix; a rule written under another spelling still holds.
pub fn repository_key(path: &str) -> String {
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(path)
        .replace('/', "\\");
    path.trim_end_matches('\\').to_lowercase()
}

/// The account's roaming application data folder, as the shell names it. Asked of the system,
/// not read from `APPDATA`: the agent that runs the executor chooses its environment.
pub fn account_data_folder() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };

    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the folder identifier is a static GUID, the token is null for the current user,
    // and `raw` is a valid place for the returned pointer.
    let status = unsafe {
        SHGetKnownFolderPath(
            std::ptr::from_ref(&FOLDERID_RoamingAppData),
            KF_FLAG_DEFAULT as u32,
            std::ptr::null_mut(),
            std::ptr::from_mut(&mut raw),
        )
    };
    let path = (status == 0 && !raw.is_null()).then(|| {
        let mut length = 0;
        // SAFETY: on success `raw` is a NUL-terminated wide string the call allocated; every
        // index read is at or before its terminator.
        while unsafe { *raw.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: `length` characters starting at `raw` were just read one by one.
        let wide = unsafe { std::slice::from_raw_parts(raw, length) };
        std::path::PathBuf::from(std::ffi::OsString::from_wide(wide))
    });
    // SAFETY: the string is freed once, with the allocator the call documents; null is allowed.
    unsafe { CoTaskMemFree(raw.cast()) };
    path.filter(|path| path.is_absolute())
}

/// Set by the console handler: Ctrl+C, Ctrl+Break, the console closing, logoff or shutdown.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// How many such events came, for the test server; events close together count as one.
static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn on_console(event: u32) -> BOOL {
    INTERRUPTED.store(true, Ordering::Release);
    INTERRUPTS.fetch_add(1, Ordering::AcqRel);
    // After a closing console, a logoff or a shutdown the system ends the process as soon as
    // this returns. Waiting here gives the main thread the time to see the flag and answer
    // with a refusal; its exit ends this wait too. After Ctrl+C and Ctrl+Break the process
    // stops on its own, the way it does after a Unix signal.
    if matches!(
        event,
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        thread::sleep(Duration::from_secs(4));
    }
    TRUE
}

/// The console handler, for as long as this value lives.
struct Console;

impl Console {
    fn register() -> Result<Self, String> {
        // SAFETY: `on_console` matches `PHANDLER_ROUTINE` and touches only atomics.
        if unsafe { SetConsoleCtrlHandler(Some(on_console), TRUE) } == 0 {
            return Err("Signal handling could not start.".into());
        }
        Ok(Self)
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: removes the registration made in `register`.
        unsafe { SetConsoleCtrlHandler(Some(on_console), FALSE) };
    }
}

/// Takes ownership of a handle a Win32 call has just returned, or says why there is none.
fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a valid handle that nothing else owns or closes.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw as RawHandle) })
}

fn size_of<T>() -> u32 {
    u32::try_from(std::mem::size_of::<T>()).unwrap_or(u32::MAX)
}

/// The process that started this one, as the system's list of processes names it.
fn parent_id() -> Option<u32> {
    // SAFETY: no preconditions; the result is checked by `owned`.
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }).ok()?;
    let me = std::process::id();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>(),
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: `entry` is a live, writable `PROCESSENTRY32W` whose size is set.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &raw mut entry) } != 0;
    while more {
        if entry.th32ProcessID == me {
            return Some(entry.th32ParentProcessID);
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &raw mut entry) } != 0;
    }
    None
}

/// When the process behind `process` was created, in the system's ticks.
fn created(process: HANDLE) -> Option<u64> {
    let mut times = [FILETIME::default(); 4];
    let [creation, exit, kernel, user] = &mut times;
    // SAFETY: four live `FILETIME`s; `process` has `PROCESS_QUERY_LIMITED_INFORMATION`.
    let ok = unsafe { GetProcessTimes(process, creation, exit, kernel, user) } != 0;
    ok.then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn ended(process: &OwnedHandle) -> bool {
    // SAFETY: the handle is open with `PROCESS_SYNCHRONIZE`; a zero timeout never blocks.
    let state = unsafe { WaitForSingleObject(process.as_raw_handle(), 0) };
    // A failed wait counts as an ended process: doubt never keeps a consent alive.
    state != WAIT_TIMEOUT
}

/// Whether the reader of the pipe `output` writes to is still connected; `None` when the
/// system will not say.
fn connected(output: HANDLE) -> Option<bool> {
    let mut status = IO_STATUS_BLOCK::default();
    let mut local = FILE_PIPE_LOCAL_INFORMATION::default();
    // SAFETY: both buffers are live and writable, and the length is that of `local`.
    let result = unsafe {
        NtQueryInformationFile(
            output,
            &raw mut status,
            (&raw mut local).cast(),
            size_of::<FILE_PIPE_LOCAL_INFORMATION>(),
            FilePipeLocalInformation,
        )
    };
    (result == 0).then_some(local.NamedPipeState == FILE_PIPE_CONNECTED_STATE)
}

fn standard_output() -> HANDLE {
    std::io::stdout().as_raw_handle() as HANDLE
}

/// What the reader of the output last looked like.
const UNKNOWN: u8 = 0;
const CONNECTED: u8 = 1;
const DISCONNECTED: u8 = 2;
/// The system would not say. A state apart from UNKNOWN, no answer yet: the time of an answer is
/// stored before the answer, so it cannot tell the two apart.
const NO_ANSWER: u8 = 3;

/// How long an answer about the reader stays true. The question can block for as long as
/// another writer of the same output waits on a full pipe (measured on Windows 10.0.22621),
/// and an answer that does not come counts as a reader that is gone.
const READER_ANSWER: Duration = Duration::from_millis(500);

/// Asks about the reader of the output on a thread of its own, so the question never holds
/// the caller up.
struct Reader {
    started: Instant,
    state: AtomicU8,
    /// Milliseconds from `started` to the last answer.
    answered: AtomicU64,
    stop: AtomicBool,
}

impl Reader {
    fn watch(output: HANDLE) -> Result<Arc<Self>, String> {
        let reader = Arc::new(Self {
            started: Instant::now(),
            state: AtomicU8::new(UNKNOWN),
            answered: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let asking = reader.clone();
        // The handle is this process's own standard output, which lives as long as it does.
        let output = output as usize;
        thread::Builder::new()
            .spawn(move || {
                while !asking.stop.load(Ordering::Acquire) {
                    let state = match connected(output as HANDLE) {
                        Some(true) => CONNECTED,
                        Some(false) => DISCONNECTED,
                        None => NO_ANSWER,
                    };
                    asking.answered.store(asking.elapsed(), Ordering::Release);
                    asking.state.store(state, Ordering::Release);
                    if state != CONNECTED {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            })
            .map_err(|_| "The caller output cannot be watched.")?;
        while reader.state.load(Ordering::Acquire) == UNKNOWN {
            if reader.started.elapsed() > READER_ANSWER {
                return Err("The caller output cannot be watched.".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        if reader.state.load(Ordering::Acquire) == NO_ANSWER {
            return Err("The caller output cannot be watched.".into());
        }
        Ok(reader)
    }

    fn elapsed(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn connected(&self) -> bool {
        let since = self
            .elapsed()
            .saturating_sub(self.answered.load(Ordering::Acquire));
        self.state.load(Ordering::Acquire) == CONNECTED
            && u128::from(since) <= READER_ANSWER.as_millis()
    }
}

/// The process that asked for this command, and whether it still listens.
pub struct Caller {
    parent: OwnedHandle,
    reader: Option<Arc<Reader>>,
    _console: Console,
}

impl Drop for Caller {
    fn drop(&mut self) {
        if let Some(reader) = &self.reader {
            reader.stop.store(true, Ordering::Release);
        }
    }
}

impl Caller {
    pub fn watch() -> Result<Self, String> {
        let id = parent_id().filter(|id| *id != 0).ok_or(GONE)?;
        // SAFETY: no preconditions; the result is checked by `owned`.
        let parent = owned(unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                FALSE,
                id,
            )
        })
        .map_err(|_| GONE)?;
        // A number names a process only while it runs: a parent created after this process
        // is somebody else who got the number of the parent that ended.
        // SAFETY: the pseudo handle of this process needs no closing.
        let me = created(unsafe { GetCurrentProcess() });
        match (created(parent.as_raw_handle() as HANDLE), me) {
            (Some(born), Some(me)) if born <= me && !ended(&parent) => {}
            _ => return Err(GONE.into()),
        }
        let output = standard_output();
        // SAFETY: any handle value is accepted; an invalid one answers `FILE_TYPE_UNKNOWN`.
        let kind = unsafe { GetFileType(output) };
        // An output of a kind nobody can say anything about is not watched: it is refused.
        if output.is_null() || kind == FILE_TYPE_UNKNOWN {
            return Err("The caller output is unavailable.".into());
        }
        let reader = if kind == FILE_TYPE_PIPE {
            Some(Reader::watch(output)?)
        } else {
            None
        };
        Ok(Self {
            parent,
            reader,
            _console: Console::register()?,
        })
    }

    pub fn gone(&self) -> bool {
        INTERRUPTED.load(Ordering::Acquire)
            || ended(&self.parent)
            || self
                .reader
                .as_ref()
                .is_some_and(|reader| !reader.connected())
    }
}

/// A started command together with every process it starts: they all share one job, and
/// closing the job's handle stops them, even when this process is killed.
pub struct Group {
    child: Child,
    job: OwnedHandle,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        keep_standard_handles();
        let job = new_job()?;
        command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        let mut child = command.spawn()?;
        // The child has not run a single instruction yet: it never runs outside the job.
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
}

impl Drop for Group {
    fn drop(&mut self) {
        // SAFETY: the job handle is open; its processes may already have ended.
        if unsafe { TerminateJobObject(self.job.as_raw_handle() as HANDLE, 1) } == 0 {
            let _ = self.child.kill();
        }
        // Bounded: a process stuck in the kernel must not cost the hook its deadline. Closing
        // the job's handle right after this stops whatever is left.
        // SAFETY: the child's handle is open; the wait gives up after two seconds.
        unsafe { WaitForSingleObject(self.child.as_raw_handle() as HANDLE, 2000) };
        let _ = self.child.try_wait();
    }
}

/// Keeps this process's standard handles out of what Git inherits: Git gets pipes of its own,
/// and a Git that held the agent's input or output could keep the agent waiting for its end.
/// Children that ask to inherit them still get copies, which std makes for them.
fn keep_standard_handles() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: no preconditions; a missing handle answers null or invalid, and the call
        // below refuses those.
        let handle = unsafe { GetStdHandle(which) };
        // SAFETY: changes only this process's entry for the handle; errors are harmless.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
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
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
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
        dwSize: size_of::<THREADENTRY32>(),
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

/// Calls `notify` on every request to stop this process until it answers `false`.
#[cfg(feature = "mcp-fixture")]
pub struct Interrupts {
    stop: Arc<AtomicBool>,
    _console: Console,
}

#[cfg(feature = "mcp-fixture")]
impl Interrupts {
    pub fn forward(mut notify: impl FnMut() -> bool + Send + 'static) -> Result<Self, String> {
        // Counted before the handler is in place, so an event right after it is not lost.
        let mut seen = INTERRUPTS.load(Ordering::Acquire);
        let console = Console::register()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::Builder::new()
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    let now = INTERRUPTS.load(Ordering::Acquire);
                    if now != seen {
                        seen = now;
                        if !notify() {
                            return;
                        }
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            })
            .map_err(|_| "Signal handling could not start.")?;
        Ok(Self {
            stop,
            _console: console,
        })
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Starts the process `command` starts in a console group of its own, so `interrupt`
/// reaches it and nothing else.
#[cfg(test)]
pub fn interruptible(command: &mut Command) {
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP);
}

/// Sends Ctrl+Break to the group `interruptible` started as `id`, the way a console stops a
/// command. Only that group: an event for group 0 would also stop the tests.
#[cfg(test)]
pub fn interrupt(id: u32) {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: no preconditions; `id` names a group this test started.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, id) } != 0;
    assert!(
        sent,
        "Ctrl+Break was not sent: {}",
        io::Error::last_os_error()
    );
}

/// A copy of this process's standard output that fails when there is none.
#[cfg(feature = "mcp-fixture")]
pub fn output() -> std::io::Result<std::fs::File> {
    use std::fs::File;
    use std::os::windows::io::AsHandle;
    std::io::stdout()
        .as_handle()
        .try_clone_to_owned()
        .map(File::from)
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_verbatim_path_loses_its_prefix_only_where_it_names_the_same_file() {
        for (verbatim, expected) in [
            (
                r"\\?\C:\Users\me\working tree",
                Some(r"C:\Users\me\working tree"),
            ),
            (r"\\?\d:\repo.git", Some(r"d:\repo.git")),
            (r"\\?\C:\", Some(r"C:\")),
            (r"\\?\C:\work\nul", None),
            (r"\\?\C:\work\NUL.txt", None),
            (r"\\?\C:\work\com1", None),
            (r"\\?\C:\work\LPT9.log", None),
            (r"\\?\C:\work\COM¹", None),
            (r"\\?\C:\work\name.", None),
            (r"\\?\C:\work\name ", None),
            (r"\\?\C:\work\\twice", None),
            (r"\\?\UNC\server\share\repo", None),
            (r"C:\already\plain", None),
        ] {
            assert_eq!(plain(verbatim), expected, "{verbatim}");
        }
        let long = format!(r"\\?\C:\{}", "x".repeat(260));
        assert_eq!(plain(&long), None);
        for name in ["console", "nullish", "com10", "aux_", "lpt"] {
            let verbatim = format!(r"\\?\C:\work\{name}");
            assert_eq!(plain(&verbatim), Some(&verbatim[4..]), "{name}");
        }
    }
}
