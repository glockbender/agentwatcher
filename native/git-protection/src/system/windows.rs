//! Not written yet: every call refuses, so on Windows the hook denies and no push starts.

use std::process::{Child, Command};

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
