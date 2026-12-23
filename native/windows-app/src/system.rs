//! Windows, asked through Win32: with its submodules, the one place of the package allowed
//! `unsafe` (ADR-0036, «Решение», the last point).
//!
//! The server keeps one instance waiting for a connection at every moment: it creates the next
//! one before it reads the client that took the last (ADR-0036). Every instance reads through
//! overlapped calls, so a connection that says nothing is dropped at `READ_TIMEOUT` and stopping
//! the server does not wait for a client.
#![expect(
    unsafe_code,
    reason = "Win32 is reached only through unsafe calls; ADR-0036 keeps them in this module"
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, READ_CONTROL,
    ReadFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, INFINITE, OpenProcessToken, ReleaseMutex,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

use crate::channel::{READ_TIMEOUT, Reading, Received};

mod clock_text;
mod colour_dialog;
mod file_dialog;
mod file_facts;
pub mod global_shortcut;
mod new_console;
mod packages;
mod process_group;
mod recycle_bin;
mod short_name;
mod terminate;
mod top_windows;
pub use clock_text::{clock_text, date_and_time_text};
pub use colour_dialog::choose_colour;
pub use file_dialog::{choose_file_to_open, choose_file_to_save, choose_folder};
pub use file_facts::{FileFacts, file_facts};
pub(crate) use new_console::open_console;
pub use packages::package_folder;
pub use process_group::ProcessGroup;
pub use recycle_bin::move_to_recycle_bin;
pub(crate) use short_name::short_name;
pub(crate) use terminate::terminate;
pub(crate) use top_windows::top_windows;

/// What a request's sender may put in the pipe before the server reads: a whole request, so
/// that a sender's write is accepted at once and what it wrote outlives it.
const INPUT_BUFFER_BYTE_COUNT: u32 = 65_536;

/// Why the app is not listening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenError {
    /// Another process holds the name, and the app says so rather than listen in silence.
    NameTaken,
    /// The system did not say which account this process runs as.
    NoAccount,
    /// The system refused, with this error.
    System(u32),
}

/// A listening channel. Dropping it stops the listening; a request being read is still handed
/// over.
pub struct Server {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

type Handler = Arc<dyn Fn(Received) + Send + Sync>;

impl Server {
    /// Listens on `name` for this process's account alone and hands each connection's request to
    /// `handler`, on a thread of the server's.
    ///
    /// # Errors
    ///
    /// When the name is taken or the system refuses the pipe.
    pub fn start(
        name: &str,
        handler: impl Fn(Received) + Send + Sync + 'static,
    ) -> Result<Self, ListenError> {
        let account = current_account_sid().ok_or(ListenError::NoAccount)?;
        Self::start_for(name, &account, handler)
    }

    /// The same, with the pipe open to `account` rather than to this process's: the owner is this
    /// process's account all the same, as only it may be. Tests use it for an account that is not
    /// the client's.
    ///
    /// # Errors
    ///
    /// When the name is taken or the system refuses the pipe.
    pub fn start_for(
        name: &str,
        account: &str,
        handler: impl Fn(Received) + Send + Sync + 'static,
    ) -> Result<Self, ListenError> {
        let owner = current_account_sid().ok_or(ListenError::NoAccount)?;
        let descriptor = LocalMemory::descriptor(&format!("O:{owner}D:P(A;;FA;;;{account})"))
            .ok_or(ListenError::System(last_error()))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let name = wide(name);
        let first = create_instance(&name, Some(&attributes)).map_err(|error| {
            if error == ERROR_ACCESS_DENIED {
                ListenError::NameTaken
            } else {
                ListenError::System(error)
            }
        })?;
        let stop = Arc::new(event().ok_or(ListenError::System(last_error()))?);
        let stopping = Arc::clone(&stop);
        let handler: Handler = Arc::new(handler);
        let thread = thread::Builder::new()
            .name("channel".to_owned())
            .spawn(move || serve(&name, first, &stopping, &handler))
            .map_err(|_| ListenError::System(0))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: the event is open for as long as `self.stop` is.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Waits for a client on `instance`, makes the next instance, and hands the connected one to a
/// reader; until the stop event is set.
///
/// A failure on one instance does not end the listening: the instance is replaced and the wait
/// goes on, a little later, so that a failure that repeats does not spin.
fn serve(name: &[u16], first: OwnedHandle, stop: &OwnedHandle, handler: &Handler) {
    let mut instance = first;
    loop {
        match wait_for_client(&instance, stop) {
            Wait::Stopped => return,
            Wait::Failed => {
                if stopped_within(stop, RETRY_MILLISECONDS) {
                    return;
                }
                // The replacement exists before the failed instance goes: with no instance
                // left, the name would be free for anybody, under any descriptor.
                let Some(fresh) = next_instance(name, stop) else {
                    return;
                };
                instance = fresh;
                continue;
            }
            Wait::Client => {}
        }
        // The next instance exists before this one is read: a client finds a free instance at
        // every moment, and one that finds none takes the app for closed (ADR-0036).
        let Some(next) = next_instance(name, stop) else {
            return;
        };
        let reader_handler = Arc::clone(handler);
        let connected = instance;
        let read = thread::Builder::new()
            .name("channel reader".to_owned())
            .spawn(move || reader_handler(read_request(&connected)));
        if read.is_err() {
            handler(Received::Failed);
        }
        instance = next;
    }
}

/// How long the server waits before it tries again after the system refused it something.
const RETRY_MILLISECONDS: u32 = 50;

/// Whether the stop event is set within `milliseconds`.
fn stopped_within(stop: &OwnedHandle, milliseconds: u32) -> bool {
    // SAFETY: the event is open for as long as `stop` is borrowed.
    unsafe { WaitForSingleObject(stop.as_raw_handle(), milliseconds) == WAIT_OBJECT_0 }
}

/// Another instance of the pipe, created until it is or the server stops. Every instance after
/// the first takes the first one's descriptor whatever it is given, so none is given here.
fn next_instance(name: &[u16], stop: &OwnedHandle) -> Option<OwnedHandle> {
    loop {
        if let Ok(next) = create_instance(name, None) {
            return Some(next);
        }
        if stopped_within(stop, RETRY_MILLISECONDS) {
            return None;
        }
    }
}

/// How the wait for a client on one instance ended.
#[derive(Debug, PartialEq, Eq)]
enum Wait {
    Client,
    Stopped,
    /// The system refused the wait; the instance is of no more use.
    Failed,
}

fn wait_for_client(instance: &OwnedHandle, stop: &OwnedHandle) -> Wait {
    let Some(connected) = event() else {
        return Wait::Failed;
    };
    let mut overlapped = overlapped_for(&connected);
    // SAFETY: `overlapped` lives on this frame until the operation is known to be over: it is
    // complete when the call returns, or waited for below on every path.
    let started = unsafe { ConnectNamedPipe(instance.as_raw_handle(), &raw mut overlapped) };
    if started != 0 {
        return Wait::Client;
    }
    match last_error() {
        // A client opened the instance between its creation and this call: still a client.
        // `ERROR_NO_DATA` is one that has also closed it, and what it wrote is still read: the
        // case `a_client_gone_before_the_wait_is_still_read` holds it.
        ERROR_PIPE_CONNECTED | ERROR_NO_DATA => Wait::Client,
        ERROR_IO_PENDING => {
            let handles: [HANDLE; 2] = [connected.as_raw_handle(), stop.as_raw_handle()];
            // SAFETY: both handles are open events for the length of the call.
            let woken = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
            if woken == WAIT_OBJECT_0 {
                let mut transferred = 0_u32;
                // SAFETY: the operation of `overlapped` on `instance` has completed.
                let ok = unsafe {
                    GetOverlappedResult(
                        instance.as_raw_handle(),
                        &raw const overlapped,
                        &raw mut transferred,
                        0,
                    )
                };
                return if ok != 0 || last_error() == ERROR_NO_DATA {
                    Wait::Client
                } else {
                    Wait::Failed
                };
            }
            finish_cancelled(instance, &overlapped);
            if woken == WAIT_OBJECT_0 + 1 {
                Wait::Stopped
            } else {
                Wait::Failed
            }
        }
        _ => Wait::Failed,
    }
}

/// The request on a connected instance, within `READ_TIMEOUT`.
fn read_request(instance: &OwnedHandle) -> Received {
    let deadline = Instant::now() + READ_TIMEOUT;
    let Some(done) = event() else {
        return Received::Failed;
    };
    let mut reading = Reading::default();
    let mut buffer = vec![0_u8; 8_192];
    let capacity = u32::try_from(buffer.len()).unwrap_or(0);
    loop {
        let mut overlapped = overlapped_for(&done);
        // SAFETY: `buffer` holds `capacity` bytes and, like `overlapped`, lives until the
        // operation is over: it is waited for below on every path.
        let started = unsafe {
            ReadFile(
                instance.as_raw_handle(),
                buffer.as_mut_ptr(),
                capacity,
                std::ptr::null_mut(),
                &raw mut overlapped,
            )
        };
        if started == 0 {
            match last_error() {
                ERROR_IO_PENDING => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    let milliseconds = u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX);
                    // SAFETY: the event is open.
                    let woken = unsafe { WaitForSingleObject(done.as_raw_handle(), milliseconds) };
                    if woken != WAIT_OBJECT_0 {
                        finish_cancelled(instance, &overlapped);
                        return if woken == WAIT_TIMEOUT {
                            Received::TimedOut
                        } else {
                            Received::Failed
                        };
                    }
                }
                ERROR_BROKEN_PIPE => return reading.end(),
                _ => return Received::Failed,
            }
        }
        let mut transferred = 0_u32;
        // SAFETY: the operation has completed: it returned at once, or its event was set.
        let ok = unsafe {
            GetOverlappedResult(
                instance.as_raw_handle(),
                &raw const overlapped,
                &raw mut transferred,
                0,
            )
        };
        if ok == 0 {
            return if last_error() == ERROR_BROKEN_PIPE {
                reading.end()
            } else {
                Received::Failed
            };
        }
        let read = usize::try_from(transferred).unwrap_or(0);
        if let Some(received) = reading.add(buffer.get(..read).unwrap_or_default()) {
            return received;
        }
        if Instant::now() >= deadline {
            return Received::TimedOut;
        }
    }
}

/// Cancels the operation of `overlapped` and waits until the system is done with it, so that its
/// buffer may go.
fn finish_cancelled(instance: &OwnedHandle, overlapped: &OVERLAPPED) {
    let mut transferred = 0_u32;
    // SAFETY: `overlapped` is the live structure of an operation on `instance`; waiting for its
    // result after the cancel is what makes it safe to free.
    unsafe {
        CancelIoEx(instance.as_raw_handle(), overlapped);
        GetOverlappedResult(
            instance.as_raw_handle(),
            overlapped,
            &raw mut transferred,
            1,
        );
    }
}

/// An inbound instance of the pipe, overlapped, refusing clients of other machines. The first
/// claims the name and fails with `ERROR_ACCESS_DENIED` when it is taken.
fn create_instance(name: &[u16], first: Option<&SECURITY_ATTRIBUTES>) -> Result<OwnedHandle, u32> {
    let claim = if first.is_some() {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    let attributes = first.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: `name` is NUL-terminated; `attributes` is null or a live structure whose
    // descriptor outlives the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | claim,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            0,
            INPUT_BUFFER_BYTE_COUNT,
            0,
            attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(last_error());
    }
    // SAFETY: a valid handle nobody else owns; `OwnedHandle` closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// A manual-reset event, not set.
fn event() -> Option<OwnedHandle> {
    // SAFETY: no attributes and no name; the result is checked before it is used.
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    // SAFETY: a valid handle nobody else owns; `OwnedHandle` closes it.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// An `OVERLAPPED` that signals `event`. The caller keeps it in one place, not moved, from the
/// call that starts an operation until the operation is over.
fn overlapped_for(event: &OwnedHandle) -> OVERLAPPED {
    // SAFETY: `OVERLAPPED` is plain data, for which all zeroes is the value the system expects
    // before an operation.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = event.as_raw_handle();
    overlapped
}

/// The security identifier of the account this process runs as, in its string form.
pub fn current_account_sid() -> Option<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the current process's pseudo-handle needs no closing; `token` is a live place for
    // the result, checked before use.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return None;
    }
    // SAFETY: a valid token handle nobody else owns; `OwnedHandle` closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut size = 0_u32;
    // SAFETY: asking the size only: no buffer, and `size` is a live place for it.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            std::ptr::null_mut(),
            0,
            &raw mut size,
        );
    }
    // Whole `u64`s, so a `TOKEN_USER` at the start is aligned.
    let mut buffer = vec![0_u64; usize::try_from(size).ok()?.div_ceil(8)];
    // SAFETY: the buffer holds at least `size` bytes and outlives the call.
    let answered = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &raw mut size,
        )
    };
    if answered == 0 {
        return None;
    }
    // SAFETY: the call wrote a `TOKEN_USER` at the start of the aligned buffer; its `Sid` points
    // into the same buffer, which is alive until the end of this function.
    let sid = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read() }
        .User
        .Sid;
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is valid as above; `text` is a live place for the returned string.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return None;
    }
    let text = LocalMemory(text.cast());
    text.wide_string()
}

/// What the pipe's own descriptor says about its owner and who may open it, read as a client
/// that opens it to write and to read its descriptor. The server reads the empty connection
/// this makes.
pub fn pipe_descriptor(name: &str) -> Option<String> {
    use std::os::windows::fs::OpenOptionsExt;
    const GENERIC_WRITE: u32 = 0x4000_0000;

    let pipe = std::fs::OpenOptions::new()
        .access_mode(GENERIC_WRITE | READ_CONTROL)
        .open(name)
        .ok()?;
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: the handle is open; the owner and list pointers may be null, and `descriptor` is a
    // live place for the descriptor the call allocates.
    let status = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_AND_LIST,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != 0 {
        return None;
    }
    owner_and_list(&LocalMemory(descriptor))
}

/// The descriptor `sddl` describes, written as `pipe_descriptor` writes the pipe's. Windows
/// writes a well-known account by its alias whatever form it was given in — the machine's
/// built-in Administrator as `LA` — so a test compares the pipe's text with this, not with the
/// text it wrote.
pub fn descriptor_as_read(sddl: &str) -> Option<String> {
    owner_and_list(&LocalMemory::descriptor(sddl)?)
}

/// The parts of a descriptor the pipe's text holds: its owner and its access list.
const OWNER_AND_LIST: u32 = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;

/// The owner and access list of `descriptor` as SDDL text.
fn owner_and_list(descriptor: &LocalMemory) -> Option<String> {
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: the descriptor is one the system gave; `text` is a live place for the string, and
    // its length is not asked.
    let converted = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor.0,
            SDDL_REVISION_1,
            OWNER_AND_LIST,
            &raw mut text,
            std::ptr::null_mut(),
        )
    };
    if converted == 0 {
        return None;
    }
    LocalMemory(text.cast()).wide_string()
}

/// The folder that holds the app's own files: `AgentWatch` in the account's roaming application
/// data as the shell names it. With `debug`, `AGENT_WATCH_SUPPORT_DIR` stands in for that roaming
/// folder, as it does for the sender (ADR-0036); a release build reads no environment for it.
pub fn support_folder(debug: bool) -> Option<PathBuf> {
    agent_watch_core::support_folder::support_folder_in(app_variable, debug).map(PathBuf::from)
}

/// The pipe the app listens on: the sender's own function, given what the app knows in place of
/// the hook's environment, so the two arrive at one name (ADR-0036).
pub fn channel_endpoint(debug: bool) -> Option<String> {
    agent_watch_sender::channel::windows_endpoint(app_variable, debug)
}

/// Sixteen bytes no other call gives, from the system (`CoCreateGuid`), in the order Foundation's
/// `UUID` holds them: the id in the name of a file kept aside. `None` when the system refuses.
pub fn new_id() -> Option<[u8; 16]> {
    let mut guid = windows_sys::core::GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    // SAFETY: `guid` lives on this frame, and the call only writes it.
    let result = unsafe { windows_sys::Win32::System::Com::CoCreateGuid(&raw mut guid) };
    (result == 0).then(|| {
        let mut id = [0; 16];
        id[..4].copy_from_slice(&guid.data1.to_be_bytes());
        id[4..6].copy_from_slice(&guid.data2.to_be_bytes());
        id[6..8].copy_from_slice(&guid.data3.to_be_bytes());
        id[8..].copy_from_slice(&guid.data4);
        id
    })
}

/// The values the app goes by where a hook reads its environment: `APPDATA` is asked of the
/// shell, not read, and only the debug folder comes from the environment.
fn app_variable(name: &str) -> Option<String> {
    match name {
        "APPDATA" => known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData)?
            .into_os_string()
            .into_string()
            .ok(),
        "AGENT_WATCH_SUPPORT_DIR" => std::env::var("AGENT_WATCH_SUPPORT_DIR").ok(),
        _ => None,
    }
}

/// The hour, minute and second of the local clock now, as the event log stamps an entry.
pub fn local_time_of_day() -> (u16, u16, u16) {
    let mut time = windows_sys::Win32::Foundation::SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: the system fills the structure it is handed, which outlives the call.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&raw mut time) };
    (time.wHour, time.wMinute, time.wSecond)
}

/// The account's home folder, which holds the agents' `.claude` and `.codex`: asked of the shell,
/// as both agents find it. With `debug`, `AGENT_WATCH_HOME_DIR` stands in for it, as in a debug
/// build of the Swift app.
pub fn home_folder(debug: bool) -> Option<PathBuf> {
    debug
        .then(|| std::env::var_os("AGENT_WATCH_HOME_DIR"))
        .flatten()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Profile))
}

fn known_folder(identifier: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: the folder identifier is a live GUID, the token is null for the current user,
    // and `raw` is a live place for the returned pointer.
    let status = unsafe {
        SHGetKnownFolderPath(
            std::ptr::from_ref(identifier),
            u32::try_from(KF_FLAG_DEFAULT).unwrap_or(0),
            std::ptr::null_mut(),
            &raw mut raw,
        )
    };
    // SAFETY: on success `raw` is a NUL-terminated wide string; on failure it is null.
    let path = (status == 0)
        .then(|| unsafe { wide_until_nul(raw) })
        .flatten();
    // SAFETY: the string is freed once, with the allocator the call documents; null is allowed.
    unsafe { CoTaskMemFree(raw.cast()) };
    path.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// Held while one of the app's writers changes an agent's profile folder, so that two of them
/// never merge into one file at once: the Windows form of `AgentProfileLock`, which takes
/// `flock` on the folder.
///
/// A named mutex of the logon session rather than a lock on a file: Windows locks no folder, and
/// a lock file would leave a file of the app's in somebody else's folder. The name carries the
/// hash the channel's name does, of the folder's final path, so two spellings of one folder — a
/// short name, a junction, another case — share one lock. A mutex its holder left without
/// releasing, by ending, is taken over.
///
/// Not `Send`: only the thread that took a mutex can release it, and one dropped elsewhere would
/// stay held for as long as the process runs.
pub(crate) struct ProfileLock(OwnedHandle, std::marker::PhantomData<*const ()>);

/// Why a profile lock was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockRefused {
    /// Another writer holds it.
    Busy,
    /// The system refused, with this error.
    System(u32),
}

impl ProfileLock {
    /// Takes the lock of `folder`, which exists.
    pub(crate) fn take(folder: &std::path::Path) -> Result<Self, LockRefused> {
        let folder = std::fs::canonicalize(folder).map_err(|error| {
            LockRefused::System(error.raw_os_error().map_or(0, i32::cast_unsigned))
        })?;
        let name = folder
            .to_str()
            .and_then(agent_watch_sender::channel::pipe_name)
            .map(|pipe| pipe.replace(r"\\.\pipe\AgentWatch-", r"Local\AgentWatchProfile-"))
            .ok_or(LockRefused::System(0))?;
        let name = wide(&name);
        // SAFETY: no attributes; the name is NUL-terminated; the result is checked before use.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(LockRefused::System(last_error()));
        }
        // SAFETY: a valid handle nobody else owns; `OwnedHandle` closes it.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: the mutex is open; a zero wait only asks.
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle, std::marker::PhantomData)),
            WAIT_TIMEOUT => Err(LockRefused::Busy),
            _ => Err(LockRefused::System(last_error())),
        }
    }
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // SAFETY: the mutex is open and owned by this thread, which took it in `take`: the lock
        // lives in one function's frame.
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

/// Memory the system allocated with `LocalAlloc`, freed once.
struct LocalMemory(*mut core::ffi::c_void);

impl LocalMemory {
    /// The descriptor an SDDL string describes.
    fn descriptor(sddl: &str) -> Option<Self> {
        let sddl = wide(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated; `descriptor` is a live place for the result, and the
        // size is not asked.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                std::ptr::null_mut(),
            )
        };
        (converted != 0).then_some(Self(descriptor))
    }

    /// The memory read as a NUL-terminated wide string.
    fn wide_string(&self) -> Option<String> {
        // SAFETY: built only from calls that return a NUL-terminated wide string here.
        unsafe { wide_until_nul(self.0.cast()) }.and_then(|text| text.into_string().ok())
    }
}

impl Drop for LocalMemory {
    fn drop(&mut self) {
        // SAFETY: the memory came from the system's `LocalAlloc` and is freed once; null is allowed.
        unsafe { LocalFree(self.0) };
    }
}

/// The wide string at `text`, up to its NUL; `None` for null.
///
/// # Safety
///
/// `text` is null or points to a NUL-terminated wide string.
unsafe fn wide_until_nul(text: *const u16) -> Option<OsString> {
    if text.is_null() {
        return None;
    }
    let mut length = 0;
    // SAFETY: by the contract, every unit up to and including the NUL is readable.
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: `length` units starting at `text` were just read one by one.
    Some(OsString::from_wide(unsafe {
        std::slice::from_raw_parts(text, length)
    }))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    // SAFETY: reads the calling thread's last error; no arguments.
    unsafe { GetLastError() }
}

/// 32 bytes from the system's random number generator, as a new private key of the update feed
/// is made from; `None` when the system would not give them.
pub fn random_bytes() -> Option<[u8; 32]> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut bytes = [0u8; 32];
    // SAFETY: the buffer is 32 bytes long, as the length says, and outlives the call; the
    // preferred generator needs no algorithm handle.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status == 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn unit_name(case: &str) -> String {
        format!(r"\\.\pipe\agent-watch-unit-{}-{case}", std::process::id())
    }

    /// A sender lives about a millisecond, so it may open the instance, write and close before
    /// the server waits on it. The wait still answers a client, and what it wrote is still read
    /// (Measured on Windows 10.0.22621).
    #[test]
    fn a_client_gone_before_the_wait_is_still_read() {
        let name = unit_name("gone");
        let instance = create_instance(&wide(&name), None).expect("an instance");
        {
            let mut client = std::fs::OpenOptions::new().write(true).open(&name).unwrap();
            client.write_all(b"{\"early\":1}\n").unwrap();
        }
        // SAFETY: an operation on the instance whose error is read at once; no pointer is kept.
        let connected = unsafe { ConnectNamedPipe(instance.as_raw_handle(), std::ptr::null_mut()) };
        assert_eq!((connected, last_error()), (0, ERROR_NO_DATA));
        assert_eq!(
            read_request(&instance),
            Received::Message(b"{\"early\":1}".to_vec())
        );
    }

    /// The same through the server's own wait, with the connect overlapped.
    #[test]
    fn the_wait_answers_a_client_gone_before_it() {
        let name = unit_name("wait");
        let instance = create_instance(&wide(&name), None).expect("an instance");
        {
            let mut client = std::fs::OpenOptions::new().write(true).open(&name).unwrap();
            client.write_all(b"{}").unwrap();
        }
        let stop = event().expect("an event");
        assert_eq!(wait_for_client(&instance, &stop), Wait::Client);
        assert_eq!(read_request(&instance), Received::Message(b"{}".to_vec()));
    }

    #[test]
    fn the_wait_ends_when_the_server_stops() {
        let instance = create_instance(&wide(&unit_name("stop")), None).expect("an instance");
        let stop = event().expect("an event");
        // SAFETY: the event is open.
        unsafe { SetEvent(stop.as_raw_handle()) };
        assert_eq!(wait_for_client(&instance, &stop), Wait::Stopped);
    }

    /// The home the shell names is the one this account's environment names.
    #[test]
    fn the_home_folder_is_the_accounts() {
        let home = home_folder(false).expect("a home folder");
        assert!(home.is_dir(), "{}", home.display());
        assert_eq!(Some(home.into_os_string()), std::env::var_os("USERPROFILE"));
    }

    /// The app's pipe is the one named after its support folder, the way the sender names it.
    #[test]
    fn the_app_listens_where_its_folder_says() {
        let folder = support_folder(false).expect("a support folder");
        assert!(folder.ends_with("AgentWatch"), "{}", folder.display());
        assert_eq!(
            channel_endpoint(false),
            agent_watch_sender::channel::pipe_name(folder.to_str().unwrap())
        );
    }
}
