//! Runs Git for the app's own questions about a repository, the twin of `GitCommand` in Swift:
//! without a parent's repository selection, local only, and bounded in time and output. The
//! program and everything it starts share one job, so a call that runs out of time stops all of
//! them.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::system::ProcessGroup;

/// The most output a call reads, as in Swift.
pub const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

/// What a finished program said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: i32,
    pub output: Vec<u8>,
}

/// Why a call has no answer. The text is what the report shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandFailure {
    CannotRun,
    CannotRead,
    TimedOut,
    OutputLimit,
}

impl CommandFailure {
    pub fn text(self) -> &'static str {
        match self {
            Self::CannotRun => "Could not start Git in the selected folder.",
            Self::CannotRead => "Could not read Git\u{2019}s result.",
            Self::TimedOut => {
                "Git took too long. Its process was stopped; try again when the disk is less busy."
            }
            Self::OutputLimit => "Git returned more data than this check can safely read.",
        }
    }
}

/// Runs `git` with `arguments` in `folder`, for at most `timeout`. Git is the `git.exe` of the
/// first absolute folder on `PATH` that holds one; a relative entry is skipped, so the folder
/// being asked about never supplies the program.
///
/// # Errors
///
/// `CannotRun` when no Git is found, and every failure of `run`.
pub fn git(
    arguments: &[&str],
    folder: &Path,
    timeout: Duration,
) -> Result<CommandOutput, CommandFailure> {
    let program =
        git_program(std::env::var_os("PATH").as_deref()).ok_or(CommandFailure::CannotRun)?;
    let mut all = vec!["-c", "core.fsmonitor=false"];
    all.extend_from_slice(arguments);
    run(
        &program,
        &all,
        folder,
        &git_environment(std::env::vars_os()),
        timeout,
        OUTPUT_LIMIT,
    )
}

/// The `git.exe` in the first absolute folder of `path` that holds one.
pub fn git_program(path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("git.exe"))
        .find(|candidate| candidate.is_file())
}

/// This process's environment without any `GIT_` variable, in any case, as Windows names them
/// without regard to it; then what keeps Git local and from taking optional locks.
pub fn git_environment(
    inherited: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    let mut environment: Vec<_> = inherited
        .filter(|(name, _)| {
            !name
                .to_str()
                .and_then(|name| name.get(..4))
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("GIT_"))
        })
        .collect();
    for (name, value) in [
        ("GIT_OPTIONAL_LOCKS", "0"),
        // Inspection stays local, also where a partial clone lacks objects.
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_ALLOW_PROTOCOL", ""),
    ] {
        environment.push((name.into(), value.into()));
    }
    environment
}

/// Runs `program` in `folder` with exactly `environment`, its input empty and its errors
/// dropped, and reads its output until it ends: at most `output_limit` bytes and `timeout` in
/// all. A call that fails stops the program and everything it started.
///
/// # Errors
///
/// The program could not start, its output could not be read or was over the limit, or it did
/// not end in time.
pub fn run(
    program: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(OsString, OsString)],
    timeout: Duration,
    output_limit: usize,
) -> Result<CommandOutput, CommandFailure> {
    if timeout.is_zero() {
        return Err(CommandFailure::TimedOut);
    }
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut group = ProcessGroup::spawn(&mut command).map_err(|_| CommandFailure::CannotRun)?;
    let stdout = group
        .child()
        .stdout
        .take()
        .ok_or(CommandFailure::CannotRead)?;
    // std reads a pipe on Windows only by blocking, so a thread reads and the caller waits on it
    // with the deadline. The thread is never joined: when the group is stopped, the pipe closes
    // and the thread ends by itself.
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("git output".into())
        .spawn(move || {
            let _ = sender.send(read_whole(stdout, output_limit));
        })
        .map_err(|_| CommandFailure::CannotRead)?;
    let left = deadline.saturating_duration_since(Instant::now());
    let output = match receiver.recv_timeout(left) {
        Ok(read) => read?,
        Err(mpsc::RecvTimeoutError::Timeout) => return Err(CommandFailure::TimedOut),
        Err(mpsc::RecvTimeoutError::Disconnected) => return Err(CommandFailure::CannotRead),
    };
    // A program may close its output before it ends.
    loop {
        match group.child().try_wait() {
            Ok(Some(status)) => {
                let status = status.code().ok_or(CommandFailure::CannotRead)?;
                return Ok(CommandOutput { status, output });
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => return Err(CommandFailure::TimedOut),
            Err(_) => return Err(CommandFailure::CannotRead),
        }
    }
}

/// Everything a pipe holds until it closes, unless that is more than `limit` bytes.
fn read_whole(mut pipe: impl Read, limit: usize) -> Result<Vec<u8>, CommandFailure> {
    let mut output = Vec::new();
    let mut buffer = vec![0_u8; 65_536];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(output),
            Ok(count) => {
                let chunk = buffer.get(..count).ok_or(CommandFailure::CannotRead)?;
                if output.len() + chunk.len() > limit {
                    return Err(CommandFailure::OutputLimit);
                }
                output.extend_from_slice(chunk);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(CommandFailure::CannotRead),
        }
    }
}
