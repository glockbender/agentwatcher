use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{Signal, killpg};
use nix::sys::stat::{SFlag, fstat};
use nix::unistd::{Pid, getppid};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
#[cfg(feature = "mcp-fixture")]
use signal_hook::iterator::{Handle, Signals};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The name `git` is found under in a folder of `PATH`.
pub const GIT_EXECUTABLE: &str = "git";

/// The path with every link resolved, in the form a person reads and Git accepts.
pub fn canonical(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::canonicalize(path)
}

/// The form a repository path takes as a key of the rules table: as written, since the app
/// writes the key with the same resolution this side reads it with.
pub fn repository_key(path: &str) -> String {
    path.to_owned()
}

/// Whether the hook can read the commands agents run on this system.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Windows half answers with an error"
)]
pub fn hook_reads_commands() -> Result<(), String> {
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

/// Lets `interrupt` reach the process `command` starts; Unix needs nothing for that.
#[cfg(test)]
pub fn interruptible(_command: &mut Command) {}

/// Asks the process `pid` to stop, the way a client stops a command.
#[cfg(test)]
pub fn interrupt(pid: u32) {
    let pid = Pid::from_raw(i32::try_from(pid).unwrap());
    nix::sys::signal::kill(pid, Signal::SIGTERM).unwrap();
}

/// A copy of this process's standard output that fails when there is none.
#[cfg(feature = "mcp-fixture")]
pub fn output() -> std::io::Result<std::fs::File> {
    use std::fs::File;
    use std::os::fd::AsFd;
    std::io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .map(File::from)
}
