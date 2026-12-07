use crate::system::{Caller, Group};
use std::io::{ErrorKind, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Clone)]
pub struct Cancellation {
    cancelled: Arc<Mutex<bool>>,
    caller: Option<Arc<Caller>>,
}

/// What `check` says once the deadline has passed.
pub const EXPIRED: &str = "The confirmation expired.";

impl Cancellation {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(Mutex::new(false)),
            caller: None,
        }
    }

    /// Only an interactive shell command is tied to the invoking parent and output pipe.
    /// MCP has its own explicit request cancellation and connection lifecycle.
    pub fn for_command() -> Result<Self, String> {
        Ok(Self {
            caller: Some(Arc::new(Caller::watch()?)),
            ..Self::new()
        })
    }

    fn caller_gone(&self) -> bool {
        self.caller.as_ref().is_some_and(|caller| caller.gone())
    }

    #[cfg(any(test, feature = "mcp-fixture"))]
    pub fn cancel(&self) {
        *self
            .cancelled
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }

    pub fn check(&self, deadline: Instant) -> Result<(), String> {
        if self.caller_gone() || *self.cancelled.lock().map_err(|_| "The request stopped.")? {
            Err("The request was cancelled.".into())
        } else if Instant::now() >= deadline {
            Err(EXPIRED.into())
        } else {
            Ok(())
        }
    }
}

pub struct Output {
    pub status: ExitStatus,
    pub stdout: String,
}

pub enum RunError {
    NotStarted(String),
    /// Git itself could not be started: the reason names the system error.
    SpawnFailed(String),
    /// Started, then stopped before it finished: the reason says why.
    Interrupted(String),
}

fn drain(pipe: &mut impl Read, output: &mut Vec<u8>) -> Result<bool, String> {
    let mut buffer = [0; 8192];
    // Limit each turn so a noisy child cannot delay cancellation indefinitely.
    for _ in 0..32 {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(count) => {
                output.extend_from_slice(&buffer[..count]);
                if output.len() > MAX_OUTPUT {
                    return Err("Git produced too much output.".into());
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(false),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err("Git output could not be read.".into()),
        }
    }
    Ok(false)
}

pub fn run(
    command: &mut Command,
    cancel: &Cancellation,
    deadline: Instant,
    start_deadline: Instant,
) -> Result<Output, RunError> {
    let child = {
        // Starting Git and accepting cancellation are serialized; consent cannot
        // start another process after cancellation has already been observed.
        let cancelled = cancel
            .cancelled
            .lock()
            .map_err(|_| RunError::NotStarted("The request stopped.".into()))?;
        if *cancelled || cancel.caller_gone() || Instant::now() >= start_deadline {
            return Err(RunError::NotStarted(
                "The request was cancelled or expired.".into(),
            ));
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Group::spawn(command)
            .map_err(|error| RunError::SpawnFailed(format!("Git could not be started: {error}")))?
    };
    collect(child, cancel, deadline).map_err(RunError::Interrupted)
}

fn collect(mut child: Group, cancel: &Cancellation, deadline: Instant) -> Result<Output, String> {
    let mut stdout = child
        .child()
        .stdout
        .take()
        .ok_or("Git stdout is unavailable.")?;
    let mut stderr = child
        .child()
        .stderr
        .take()
        .ok_or("Git stderr is unavailable.")?;
    crate::system::prepare_pipes(&stdout, &stderr)?;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut status = None;
    loop {
        cancel.check(deadline)?;
        let out_closed = drain(&mut stdout, &mut out)?;
        let err_closed = drain(&mut stderr, &mut err)?;
        if status.is_none() {
            status = child
                .child()
                .try_wait()
                .map_err(|_| "Git could not be reaped.")?;
        }
        if let Some(status) = status.filter(|_| out_closed && err_closed) {
            return Ok(Output {
                status,
                stdout: String::from_utf8(out).map_err(|_| "Git returned invalid text.")?,
            });
        }
        // Wait for output or exit instead of waking 100 times a second during a human prompt.
        // A short bound also lets us notice parent loss and disconnected clients.
        if out_closed && err_closed {
            // Pipe closure can precede the exit status by one scheduler turn.
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        crate::system::wait_for_pipes(
            (!out_closed).then_some(&stdout),
            (!err_closed).then_some(&stderr),
            remaining.min(Duration::from_millis(100)),
        )?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_or_expired_calls_never_start_a_process() {
        let cancelled = Cancellation::new();
        cancelled.cancel();
        let mut command = Command::new("this-command-must-never-be-started");
        let error = run(
            &mut command,
            &cancelled,
            Instant::now() + Duration::from_secs(1),
            Instant::now() + Duration::from_secs(1),
        )
        .err()
        .unwrap();
        assert!(matches!(error, RunError::NotStarted(reason) if reason.contains("cancelled")));
        let error = run(
            &mut command,
            &Cancellation::new(),
            Instant::now(),
            Instant::now(),
        )
        .err()
        .unwrap();
        assert!(matches!(error, RunError::NotStarted(reason) if reason.contains("expired")));
    }
}
