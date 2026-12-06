//! How the bytes reach the app.
//!
//! Everything in this crate that differs between systems is in this file: a Unix socket where
//! there is one, a named pipe on Windows. The rest of the sender names neither.
//!
//! There is no retry when the app is not there: hooks are fail-open and never wait behind an
//! app that is closed or updating.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use agent_watch_core::RedactedRequest;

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
