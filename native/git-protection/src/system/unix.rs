#[cfg(feature = "mcp-fixture")]
use super::Written;
use super::{Input, InputFailure};
use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{Signal, killpg};
use nix::sys::stat::{SFlag, fstat};
use nix::unistd::{Pid, getppid};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
#[cfg(feature = "mcp-fixture")]
use signal_hook::iterator::{Handle, Signals};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdout, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The name `git` is found under in a folder of `PATH`.
pub const GIT_EXECUTABLE: &str = "git";

/// Whether this system's half is written.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Windows half answers with an error"
)]
pub fn supported() -> Result<(), String> {
    Ok(())
}

/// The process that asked for this command, and whether it still listens.
pub struct Caller {
    parent: Pid,
    pipe_output: bool,
    interrupted: Arc<AtomicBool>,
    signals: Vec<signal_hook::SigId>,
}

impl Drop for Caller {
    fn drop(&mut self) {
        for id in &self.signals {
            signal_hook::low_level::unregister(*id);
        }
    }
}

impl Caller {
    pub fn watch() -> Result<Self, String> {
        let parent = getppid();
        if parent.as_raw() <= 1 {
            return Err("The calling process is no longer available.".into());
        }
        let output = fstat(std::io::stdout()).map_err(|_| "The caller output is unavailable.")?;
        let kind = SFlag::from_bits_truncate(output.st_mode) & SFlag::S_IFMT;
        let mut caller = Self {
            parent,
            pipe_output: kind == SFlag::S_IFIFO || kind == SFlag::S_IFSOCK,
            interrupted: Arc::new(AtomicBool::new(false)),
            signals: Vec::new(),
        };
        for sig in [SIGTERM, SIGHUP, SIGINT] {
            caller.signals.push(
                signal_hook::flag::register(sig, caller.interrupted.clone())
                    .map_err(|_| "Signal handling could not start.")?,
            );
        }
        Ok(caller)
    }

    pub fn gone(&self) -> bool {
        self.interrupted.load(Ordering::Acquire)
            || getppid() != self.parent
            || (self.pipe_output && lost_reader(std::io::stdout()))
    }
}

fn lost_reader(output: impl AsFd) -> bool {
    let mut descriptors = [PollFd::new(output.as_fd(), PollFlags::POLLOUT)];
    match poll(&mut descriptors, PollTimeout::ZERO) {
        Ok(_) => descriptors[0].revents().is_none_or(|flags| {
            flags.intersects(PollFlags::POLLHUP | PollFlags::POLLERR | PollFlags::POLLNVAL)
        }),
        Err(Errno::EINTR) => false,
        Err(_) => true,
    }
}

/// A started command together with every process it starts.
pub struct Group(Child);

impl Group {
    pub fn spawn(command: &mut Command) -> std::io::Result<Self> {
        command.process_group(0);
        command.spawn().map(Self)
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.0
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // The leader may have exited while its hooks still hold the output pipes.
        if let Ok(pid) = i32::try_from(self.0.id()) {
            let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
        }
        let _ = self.0.wait();
    }
}

/// Lets the output of a started command be read without blocking.
pub fn prepare_pipes(stdout: &ChildStdout, stderr: &ChildStderr) -> Result<(), String> {
    for fd in [&stdout as &dyn AsFd, &stderr as &dyn AsFd] {
        fcntl(fd, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))
            .map_err(|_| "Git pipes could not be configured.")?;
    }
    Ok(())
}

/// Waits until one of the open pipes has output or is closed, or the timeout passes.
pub fn wait_for_pipes(
    stdout: Option<&ChildStdout>,
    stderr: Option<&ChildStderr>,
    timeout: Duration,
) -> Result<(), String> {
    let mut open: Vec<_> = stdout
        .map(|pipe| PollFd::new(pipe.as_fd(), PollFlags::POLLIN))
        .into_iter()
        .chain(stderr.map(|pipe| PollFd::new(pipe.as_fd(), PollFlags::POLLIN)))
        .collect();
    let timeout = PollTimeout::try_from(timeout).map_err(|_| "Invalid process deadline.")?;
    match poll(&mut open, timeout) {
        Ok(_) | Err(Errno::EINTR) => Ok(()),
        Err(_) => Err("Git pipes could not be monitored.".into()),
    }
}

/// Waits up to `timeout` for the hook event on standard input and reads what has come.
pub fn read_input(buffer: &mut [u8], timeout: Duration) -> Result<Input, InputFailure> {
    let input = std::io::stdin();
    let timeout = PollTimeout::try_from(timeout).map_err(|_| InputFailure::Timeout)?;
    let mut source = [PollFd::new(input.as_fd(), PollFlags::POLLIN)];
    match poll(&mut source, timeout) {
        Ok(0) | Err(Errno::EINTR) => return Ok(Input::Waiting),
        Ok(_) => {}
        Err(_) => return Err(InputFailure::Unreadable),
    }
    match nix::unistd::read(&input, buffer) {
        Ok(0) => Ok(Input::End),
        Ok(count) => Ok(Input::Bytes(count)),
        Err(Errno::EINTR | Errno::EAGAIN) => Ok(Input::Waiting),
        Err(_) => Err(InputFailure::Unreadable),
    }
}

/// Makes writes to standard output return instead of waiting for a slow reader.
#[cfg(feature = "mcp-fixture")]
pub fn output_without_waiting() -> Result<(), String> {
    fcntl(std::io::stdout(), FcntlArg::F_SETFL(OFlag::O_NONBLOCK))
        .map(|_| ())
        .map_err(|_| "MCP output could not be configured.".into())
}

/// Writes what the reader takes now of `bytes` to standard output.
#[cfg(feature = "mcp-fixture")]
pub fn write_output(bytes: &[u8]) -> Written {
    match nix::unistd::write(std::io::stdout(), bytes) {
        Ok(0) => Written::Closed,
        Ok(count) => Written::Bytes(count),
        Err(Errno::EINTR) => Written::Again,
        Err(Errno::EAGAIN) => Written::Later,
        Err(_) => Written::Closed,
    }
}

/// Calls `notify` on every request to stop this process until it answers `false`.
#[cfg(feature = "mcp-fixture")]
pub struct Interrupts(Handle);

#[cfg(feature = "mcp-fixture")]
impl Interrupts {
    pub fn forward(mut notify: impl FnMut() -> bool + Send + 'static) -> Result<Self, String> {
        let mut signals = Signals::new([SIGTERM, SIGHUP, SIGINT])
            .map_err(|_| "Signal handling could not start.")?;
        let handle = signals.handle();
        std::thread::spawn(move || {
            for _ in signals.forever() {
                if !notify() {
                    break;
                }
            }
        });
        Ok(Self(handle))
    }

    pub fn close(&self) {
        self.0.close();
    }
}
