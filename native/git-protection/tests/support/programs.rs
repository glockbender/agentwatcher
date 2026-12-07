//! What the tests ask of the helper program in `tests/programs/helper.rs`: a `git` that does
//! what a case needs, and a process whose end a case can see on every system.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

pub const HELPER: &str = env!("CARGO_BIN_EXE_agent-watch-git-test-helper");

/// How long a process may take to start or to end once it was told to.
const PATIENCE: Duration = Duration::from_secs(15);

/// Puts the helper into `<folder>/bin` as `git`, doing `behaviour` (see the helper), and returns
/// that folder.
pub fn fake_git(folder: &Path, behaviour: &str) -> PathBuf {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::copy(HELPER, bin.join(git_name())).unwrap();
    fs::write(bin.join("behaviour"), behaviour).unwrap();
    bin
}

/// A file named as the `git` the checks look for, which is not a program.
pub fn broken_git(folder: &Path) -> PathBuf {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let git = bin.join(git_name());
    fs::write(&git, "not a program\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&git, fs::Permissions::from_mode(0o644)).unwrap();
    }
    bin
}

fn git_name() -> String {
    format!("git{}", std::env::consts::EXE_SUFFIX)
}

/// `PATH` with `bin` first.
pub fn path_with(bin: &Path) -> OsString {
    std::env::join_paths(
        std::iter::once(bin.to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap()
}

/// A path the way a shell script names it: Git for Windows' `sh` reads `C:/…`.
pub fn script_path(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

/// A helper in its `hold` role: alive while it holds the lock on its file.
pub struct Held {
    lock: PathBuf,
    ready: PathBuf,
}

impl Held {
    pub fn new(folder: &Path, name: &str) -> Self {
        Self {
            lock: folder.join(format!("{name}.lock")),
            ready: folder.join(format!("{name}.ready")),
        }
    }

    /// The fake `git` with the `hold` behaviour, in the folder `fake_git` returned.
    pub fn git(bin: &Path) -> Self {
        Self {
            lock: bin.join("held"),
            ready: bin.join("started"),
        }
    }

    /// The arguments that start the helper in this role.
    pub fn arguments(&self) -> [String; 3] {
        [
            "hold".into(),
            script_path(&self.lock),
            script_path(&self.ready),
        ]
    }

    /// Waits until the helper runs, checks that it holds its lock and returns its process number.
    pub fn started(&self) -> u32 {
        let deadline = Instant::now() + PATIENCE;
        let pid = loop {
            if let Ok(text) = fs::read_to_string(&self.ready)
                && let Ok(pid) = text.trim().parse()
            {
                break pid;
            }
            assert!(Instant::now() < deadline, "the helper did not start");
            thread::sleep(Duration::from_millis(10));
        };
        // Otherwise a lock nobody took would read as a process that is gone.
        assert!(!self.free(), "the helper runs but does not hold its lock");
        pid
    }

    /// Waits until the helper is gone: its lock is free once the system has ended it.
    pub fn gone(&self) {
        let deadline = Instant::now() + PATIENCE;
        while !self.free() {
            assert!(Instant::now() < deadline, "the helper is still running");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn free(&self) -> bool {
        let file = File::open(&self.lock).unwrap();
        match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(error)) => panic!("lock: {error}"),
        }
    }
}
