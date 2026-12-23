//! How the bytes reach the app.
//!
//! How the bytes travel differs between systems, and all of that is in this file: a Unix socket
//! where there is one, a named pipe on Windows. Where the app's folder and the agents' home are
//! differs too: `app_folder` (macOS only) and `machine`.
//!
//! There is no retry when the app is not there: hooks are fail-open and never wait behind an
//! app that is closed or updating. The one exception is not a hook: a second copy of the app
//! asking the first to show itself (`request_reveal_existing_instance`).

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use agent_watch_core::RedactedRequest;
use agent_watch_core::project_catalog::WatchDestination;
use agent_watch_core::wire::{HookIngressRequest, control};

/// How long a second copy of the app keeps trying to reach the first, which may still be
/// opening its channel: Swift's `LocalControlSender.startupRetryMilliseconds`.
pub const REVEAL_RETRY: Duration = Duration::from_millis(500);
const REVEAL_RETRY_INTERVAL: Duration = Duration::from_millis(25);

/// Asks the copy of the app listening at `endpoint` to show its widget, and answers whether
/// the request got there: the twin of Swift's `LocalControlSender.requestRevealExistingInstance`.
/// The request is the core's control message, which carries nothing an agent wrote. Unlike a
/// hook's delivery it is tried again for `REVEAL_RETRY` (ADR-0047).
pub fn request_reveal_existing_instance(endpoint: &str) -> bool {
    send_control(&control::reveal_existing_instance_request(), endpoint)
}

/// Asks the copy of the app listening at `endpoint` to open `page`, and answers whether the
/// request got there: what a second Windows copy started by an `agentwatch://` link does instead
/// of asking for the widget.
pub fn request_open_page(endpoint: &str, page: WatchDestination) -> bool {
    send_control(&control::open_page_request(page), endpoint)
}

fn send_control(request: &HookIngressRequest, endpoint: &str) -> bool {
    let Ok(message) = request.to_message() else {
        return false;
    };
    let Some(deadline) = Instant::now().checked_add(REVEAL_RETRY) else {
        return false;
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        if send(message.clone(), endpoint.to_owned(), left).is_ok() {
            return true;
        }
        thread::sleep(REVEAL_RETRY_INTERVAL.min(left));
    }
}

/// How long a delivery may take unless the command line says otherwise.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryError {
    /// The app is not listening there, or would not take the connection.
    ConnectionFailed,
    /// The request could not be written as a message.
    EncodingFailed,
    /// The endpoint is not something this system's channel can be opened at.
    InvalidEndpoint,
    InvalidTimeout,
    TimedOut,
    WriteFailed,
}

/// The pipe the app listens on, named after its support folder (ADR-0036), or `None` for a
/// folder with no name. Two spellings of one folder give one name: `/` is `\`, a separator at
/// the end is dropped, and case does not count. The folder itself does not go out: a pipe's
/// name is seen by every account on the machine, so only a hash of the folder is in it.
pub fn pipe_name(support_folder: &str) -> Option<String> {
    /// FNV-1a, 64 bits: written here because the standard hasher promises no stable value
    /// and the app must arrive at the same name from another program.
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let spelled = support_folder.replace('/', "\\").to_lowercase();
    let folder = spelled.trim_end_matches('\\');
    if folder.is_empty() {
        return None;
    }
    let hash = folder.bytes().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    });
    Some(format!(r"\\.\pipe\AgentWatch-{hash:016x}"))
}

/// Where a hook on Windows sends when its command line names no endpoint: the pipe of
/// `AgentWatch` in `APPDATA`. The app asks the system for the same folder; a hook whose
/// environment says otherwise sends to a pipe nobody listens on, which only loses its own
/// events (ADR-0036).
///
/// The folder is the core's `support_folder_in`, which the app spells too; with `debug`,
/// `AGENT_WATCH_SUPPORT_DIR` stands in for `APPDATA`.
pub fn windows_endpoint(variable: impl Fn(&str) -> Option<String>, debug: bool) -> Option<String> {
    pipe_name(&agent_watch_core::support_folder::support_folder_in(
        variable, debug,
    )?)
}

/// Where the app listens when the command line does not say: the pipe of ADR-0036 on Windows,
/// the socket in the app's folder on macOS (`app_folder`). Elsewhere this sender has no default,
/// and nothing is sent without `--socket`.
pub fn default_endpoint(variable: impl Fn(&str) -> Option<String>) -> Option<String> {
    #[cfg(windows)]
    let endpoint = windows_endpoint(variable, cfg!(debug_assertions));
    #[cfg(target_os = "macos")]
    let endpoint = {
        let home = crate::app_folder::machine_home(&variable);
        let folder = crate::app_folder::support_folder(
            &variable,
            crate::app_folder::Build::current(),
            home.as_deref(),
        )?;
        crate::app_folder::socket(&folder)
            .into_os_string()
            .into_string()
            .ok()
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let endpoint = {
        let _ = variable;
        None
    };
    endpoint
}

/// Sends one request to the app listening at `endpoint` and waits no longer than `timeout`.
///
/// Takes a redacted request and nothing else, so no payload reaches a channel as the agent
/// wrote it.
///
/// # Errors
///
/// When the request did not get there in time. A caller that is a hook has nothing to do
/// about any of them: monitoring must not hold up an agent.
pub fn deliver(
    request: &RedactedRequest,
    endpoint: &str,
    timeout: Duration,
) -> Result<(), DeliveryError> {
    if timeout.is_zero() {
        return Err(DeliveryError::InvalidTimeout);
    }
    let message = request
        .to_message()
        .map_err(|_| DeliveryError::EncodingFailed)?;
    send(message, endpoint.to_owned(), timeout)
}

/// Writes on a thread of its own and waits for it no longer than the timeout, so an app that
/// accepts a connection and never reads cannot keep the hook alive. A write that outlives the
/// wait is left where it is: the caller is a process about to exit.
fn send(message: Vec<u8>, endpoint: String, timeout: Duration) -> Result<(), DeliveryError> {
    // A wait too long to name a moment by is no wait this hook could ever sit through.
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or(DeliveryError::TimedOut)?;
    let (done, result) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            let _ = done.send(connect_and_write(&endpoint, &message, deadline));
        })
        .map_err(|_| DeliveryError::ConnectionFailed)?;
    result
        .recv_timeout(timeout)
        .unwrap_or(Err(DeliveryError::TimedOut))
}

#[cfg(unix)]
fn connect_and_write(
    endpoint: &str,
    message: &[u8],
    deadline: Instant,
) -> Result<(), DeliveryError> {
    use std::io::{ErrorKind, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(endpoint).map_err(|_| DeliveryError::ConnectionFailed)?;
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or(DeliveryError::TimedOut)?;
    stream
        .set_write_timeout(Some(remaining))
        .map_err(|_| DeliveryError::ConnectionFailed)?;
    stream.write_all(message).map_err(|error| {
        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
            DeliveryError::TimedOut
        } else {
            DeliveryError::WriteFailed
        }
    })?;
    // The app reads to the end of the line; closing this half says there is no more.
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

#[cfg(windows)]
fn connect_and_write(
    endpoint: &str,
    message: &[u8],
    deadline: Instant,
) -> Result<(), DeliveryError> {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    /// A pipe on this machine. Anything else under this argument would be a file to write a
    /// session into, or a pipe on somebody else's machine.
    ///
    /// The name after it holds no separator, of either slant: Windows resolves `..` under
    /// `\\.\`, so `\\.\pipe\..\C:\…` is a file that starts like a pipe, and a pipe's own name
    /// cannot contain one anyway.
    const LOCAL_PIPE: &str = r"\\.\pipe\";
    /// The server may learn who connected and nothing more: it cannot act as this user. The
    /// default for a pipe opened as a file is full impersonation.
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
    /// Every instance of the pipe is serving another client.
    const ERROR_PIPE_BUSY: i32 = 231;

    let names_a_local_pipe = endpoint
        .get(..LOCAL_PIPE.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(LOCAL_PIPE))
        && endpoint
            .get(LOCAL_PIPE.len()..)
            .is_some_and(|name| !name.is_empty() && !name.contains(['\\', '/']));
    if !names_a_local_pipe {
        return Err(DeliveryError::InvalidEndpoint);
    }

    let mut pipe = loop {
        let opened = OpenOptions::new()
            .write(true)
            .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
            .open(endpoint);
        match opened {
            Ok(pipe) => break pipe,
            // Two hooks at once is the ordinary case, and a pipe serves one client per
            // instance: the second is told the pipe is busy rather than made to wait. Giving
            // up there would lose its event without a word.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if Instant::now() >= deadline {
                    return Err(DeliveryError::TimedOut);
                }
                thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return Err(DeliveryError::ConnectionFailed),
        }
    };
    // Closing the handle is what ends the message; what was written stays readable after it.
    pipe.write_all(message)
        .map_err(|_| DeliveryError::WriteFailed)
}

#[cfg(not(any(unix, windows)))]
fn connect_and_write(
    _endpoint: &str,
    _message: &[u8],
    _deadline: Instant,
) -> Result<(), DeliveryError> {
    Err(DeliveryError::ConnectionFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hash is FNV-1a as its authors define it, so the app can arrive at the same name:
    /// 64-bit FNV-1a of `a` is `af63dc4c8601ec8c` in their published test vectors.
    #[test]
    fn the_pipe_name_is_fnv_1a_of_the_folder() {
        assert_eq!(
            pipe_name("a").as_deref(),
            Some(r"\\.\pipe\AgentWatch-af63dc4c8601ec8c")
        );
    }

    #[test]
    fn two_spellings_of_one_folder_name_one_pipe() {
        let name = pipe_name(r"C:\Users\Me\AppData\Roaming\AgentWatch");
        for spelling in [
            r"c:\users\me\appdata\roaming\agentwatch",
            "C:/Users/Me/AppData/Roaming/AgentWatch/",
            r"C:\Users\Me\AppData\Roaming\AgentWatch\\",
        ] {
            assert_eq!(pipe_name(spelling), name, "{spelling}");
        }
        assert_ne!(
            pipe_name(r"C:\Users\Me\AppData\Roaming\AgentWatch Dev"),
            name
        );
        for nothing in ["", r"\", "//"] {
            assert_eq!(pipe_name(nothing), None, "{nothing:?}");
        }
    }

    /// The name holds no separator, so `deliver` takes it as a pipe on this machine.
    #[test]
    fn the_pipe_name_is_one_the_sender_opens() {
        let name = pipe_name(r"C:\Users\Me\AppData\Roaming\AgentWatch").unwrap();
        let rest = name.strip_prefix(r"\\.\pipe\").unwrap();
        assert!(!rest.contains(['\\', '/']), "{rest}");
    }

    #[test]
    fn the_support_folder_is_agentwatch_in_appdata_or_in_the_debug_override() {
        let environment = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        };
        let roaming = pipe_name(r"C:\Users\Me\AppData\Roaming\AgentWatch");
        let both = environment(&[
            ("APPDATA", r"C:\Users\Me\AppData\Roaming"),
            ("AGENT_WATCH_SUPPORT_DIR", r"D:\scratch"),
        ]);
        for debug in [false, true] {
            assert_eq!(
                windows_endpoint(
                    environment(&[("APPDATA", r"C:\Users\Me\AppData\Roaming")]),
                    debug
                ),
                roaming
            );
            assert_eq!(
                windows_endpoint(
                    environment(&[("APPDATA", r"C:\Users\Me\AppData\Roaming\")]),
                    debug
                ),
                roaming
            );
            assert_eq!(
                windows_endpoint(
                    environment(&[
                        ("APPDATA", r"C:\Users\Me\AppData\Roaming"),
                        ("AGENT_WATCH_SUPPORT_DIR", ""),
                    ]),
                    debug
                ),
                roaming,
                "an empty override is no override"
            );
            assert_eq!(windows_endpoint(environment(&[]), debug), None);
            assert_eq!(
                windows_endpoint(environment(&[("APPDATA", "")]), debug),
                None
            );
        }
        assert_eq!(
            windows_endpoint(both, true),
            pipe_name(r"D:\scratch\AgentWatch"),
            "the override names the folder that holds AgentWatch, as on macOS"
        );
        assert_eq!(
            windows_endpoint(both, false),
            roaming,
            "a release build ignores the override"
        );
    }

    /// An app that took the connection and stopped reading does not keep the hook alive: a
    /// message larger than the socket holds is given up on when the time is over.
    #[cfg(unix)]
    #[test]
    fn a_message_nobody_reads_is_given_up_on_in_time() {
        let folder = std::env::temp_dir().join(format!("aw-unread-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("app.sock");
        let _ = std::fs::remove_file(&path);
        let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let started = Instant::now();
        let sent = send(
            vec![b' '; 4 << 20],
            path.to_string_lossy().into_owned(),
            DEFAULT_TIMEOUT,
        );
        let took = started.elapsed();
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(sent, Err(DeliveryError::TimedOut));
        assert!(
            took >= DEFAULT_TIMEOUT && took < Duration::from_secs(10),
            "{took:?}"
        );
    }

    /// Windows and macOS have a default endpoint; another system has none.
    #[test]
    fn windows_and_macos_have_a_default_endpoint() {
        let appdata = |name: &str| (name == "APPDATA").then(|| r"C:\R".to_owned());
        assert_eq!(
            default_endpoint(appdata).is_some(),
            cfg!(any(windows, target_os = "macos"))
        );
        if cfg!(target_os = "macos") {
            let socket = default_endpoint(|_| None).unwrap_or_default();
            assert!(
                socket.contains("/Library/Application Support/AgentWatch")
                    && socket.ends_with("/agent-watch.sock"),
                "{socket}"
            );
        }
    }
}
