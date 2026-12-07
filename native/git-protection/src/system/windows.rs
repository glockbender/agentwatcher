//! Not written yet: every call refuses, so on Windows the hook denies and no push starts.

#[cfg(feature = "mcp-fixture")]
use super::Written;
use super::{Input, InputFailure};
use std::process::{Child, ChildStderr, ChildStdout, Command};
use std::time::Duration;

const UNWRITTEN: &str = "Windows is not supported yet; nothing was run.";

/// The name `git` is found under in a folder of `PATH`.
pub const GIT_EXECUTABLE: &str = "git.exe";

/// Whether this system's half is written.
pub fn supported() -> Result<(), String> {
    Err(UNWRITTEN.into())
}

/// The process that asked for this command, and whether it still listens.
pub struct Caller;

impl Caller {
    pub fn watch() -> Result<Self, String> {
        Err(UNWRITTEN.into())
    }

    #[expect(
        clippy::unused_self,
        reason = "step 1.2 of docs/windows-plan.md writes the Windows half"
    )]
    pub fn gone(&self) -> bool {
        true
    }
}

/// A started command together with every process it starts. It has no value until step 1.2
/// writes how the whole tree is stopped: the compiler then asks for that code.
pub enum Group {}

impl Group {
    pub fn spawn(_command: &mut Command) -> std::io::Result<Self> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            UNWRITTEN,
        ))
    }

    pub fn child(&mut self) -> &mut Child {
        match *self {}
    }
}

/// Lets the output of a started command be read without blocking.
pub fn prepare_pipes(_stdout: &ChildStdout, _stderr: &ChildStderr) -> Result<(), String> {
    Err(UNWRITTEN.into())
}

/// Waits until one of the open pipes has output or is closed, or the timeout passes.
pub fn wait_for_pipes(
    _stdout: Option<&ChildStdout>,
    _stderr: Option<&ChildStderr>,
    _timeout: Duration,
) -> Result<(), String> {
    Err(UNWRITTEN.into())
}

/// Waits up to `timeout` for the hook event on standard input and reads what has come.
pub fn read_input(_buffer: &mut [u8], _timeout: Duration) -> Result<Input, InputFailure> {
    Err(InputFailure::Unreadable)
}

/// Makes writes to standard output return instead of waiting for a slow reader.
#[cfg(feature = "mcp-fixture")]
pub fn output_without_waiting() -> Result<(), String> {
    Err(UNWRITTEN.into())
}

/// Writes what the reader takes now of `bytes` to standard output.
#[cfg(feature = "mcp-fixture")]
pub fn write_output(_bytes: &[u8]) -> Written {
    Written::Closed
}

/// Calls `notify` on every request to stop this process until it answers `false`.
#[cfg(feature = "mcp-fixture")]
pub struct Interrupts;

#[cfg(feature = "mcp-fixture")]
impl Interrupts {
    pub fn forward(_notify: impl FnMut() -> bool + Send + 'static) -> Result<Self, String> {
        Err(UNWRITTEN.into())
    }

    #[expect(
        clippy::unused_self,
        reason = "step 1.2 of docs/windows-plan.md writes the Windows half"
    )]
    pub fn close(&self) {}
}
