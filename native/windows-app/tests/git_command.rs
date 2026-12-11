//! The bounded runner and Git through it, on real programs in folders of the test's own.
#![cfg(windows)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use agent_watch_windows::git_command::{
    CommandFailure, OUTPUT_LIMIT, git, git_environment, git_program, run,
};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn scratch() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchGitCommandTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Scratch(root)
}

fn inherited() -> Vec<(OsString, OsString)> {
    std::env::vars_os().collect()
}

fn cmd() -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    Path::new(&root).join("System32").join("cmd.exe")
}

/// Runs Git in `folder` with a fixed identity and no signing, for setting up a repository.
fn setup_git(folder: &Path, arguments: &[&str]) {
    let mut all = vec![
        "-c",
        "user.name=Agent Watch Tests",
        "-c",
        "user.email=tests@invalid",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend_from_slice(arguments);
    let done = git(&all, folder, Duration::from_secs(20)).expect("git runs");
    assert_eq!(done.status, 0, "git {arguments:?}");
}

/// A run past its time stops the program and every process under it: the grandchild that would
/// write the marker never does.
#[test]
fn a_run_out_of_time_stops_the_whole_tree() {
    let folder = scratch();
    std::fs::write(folder.join("outer.cmd"), "@cmd /d /c .\\inner.cmd\r\n").unwrap();
    std::fs::write(
        folder.join("inner.cmd"),
        "@ping -n 3 127.0.0.1 >nul\r\n@type nul > marker\r\n",
    )
    .unwrap();
    // With `.\`: where `NoDefaultCurrentDirectoryInExePath` is set, cmd does not look for a
    // command in the current folder.
    let outer = ["/d", "/c", r".\outer.cmd"];
    // Given its time, the grandchild writes the marker: its absence below means something.
    let finished = run(
        &cmd(),
        &outer,
        &folder,
        &inherited(),
        Duration::from_secs(20),
        OUTPUT_LIMIT,
    )
    .expect("the batch runs");
    assert_eq!(finished.status, 0);
    std::fs::remove_file(folder.join("marker")).expect("the grandchild wrote the marker");
    let started = Instant::now();
    let answer = run(
        &cmd(),
        &outer,
        &folder,
        &inherited(),
        Duration::from_millis(500),
        OUTPUT_LIMIT,
    );
    assert_eq!(answer, Err(CommandFailure::TimedOut));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    std::thread::sleep(Duration::from_secs(4));
    assert!(!folder.join("marker").exists());
}

/// A program's output and status come back whole; output over the limit is refused.
#[test]
fn output_and_status_come_back_and_too_much_is_refused() {
    let folder = scratch();
    let done = run(
        &cmd(),
        &["/d", "/c", "echo one& exit 3"],
        &folder,
        &inherited(),
        Duration::from_secs(10),
        OUTPUT_LIMIT,
    )
    .expect("cmd runs");
    assert_eq!(
        (done.status, done.output.as_slice()),
        (3, b"one\r\n".as_slice())
    );
    let refused = run(
        &cmd(),
        &["/d", "/c", "echo more than four bytes"],
        &folder,
        &inherited(),
        Duration::from_secs(10),
        4,
    );
    assert_eq!(refused, Err(CommandFailure::OutputLimit));
    let missing = run(
        &folder.join("missing.exe"),
        &[],
        &folder,
        &inherited(),
        Duration::from_secs(10),
        OUTPUT_LIMIT,
    );
    assert_eq!(missing, Err(CommandFailure::CannotRun));
}

/// `GIT_` variables go in any case, and the three that keep Git local come in.
#[test]
fn the_environment_loses_every_git_variable() {
    let environment = git_environment(
        [
            ("GIT_DIR", "x"),
            ("git_index_file", "y"),
            ("Git_Work_Tree", "z"),
            ("PATH", "p"),
            ("GITHUB_TOKEN_NAME_ONLY", "kept"),
        ]
        .into_iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value))),
    );
    let names: Vec<_> = environment
        .iter()
        .map(|(name, value)| (name.to_str().unwrap(), value.to_str().unwrap()))
        .collect();
    assert_eq!(
        names,
        [
            ("PATH", "p"),
            ("GITHUB_TOKEN_NAME_ONLY", "kept"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_ALLOW_PROTOCOL", ""),
        ]
    );
}

/// Only an absolute folder of `PATH` supplies Git.
#[test]
fn git_comes_only_from_an_absolute_folder() {
    let folder = scratch();
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    std::fs::write(folder.join("bin").join("git.exe"), b"").unwrap();
    // A relative entry would be read against whatever folder is current: it is never taken.
    let relative = std::env::join_paths([r"bin", "", "."]).unwrap();
    assert_eq!(git_program(Some(&relative)), None);
    let absolute = std::env::join_paths([folder.join("bin")]).unwrap();
    assert_eq!(
        git_program(Some(&absolute)),
        Some(folder.join("bin").join("git.exe"))
    );
    assert_eq!(git_program(None), None);
}

/// An empty list of allowed protocols allows none: Git through the runner will not reach even a
/// repository on this disk by URL.
#[test]
fn git_reaches_no_repository_by_url() {
    let folder = scratch();
    let remote = folder.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    setup_git(&remote, &["init", "--quiet"]);
    setup_git(
        &remote,
        &["commit", "--quiet", "--allow-empty", "-m", "one"],
    );
    let url = format!("file:///{}", remote.to_str().unwrap().replace('\\', "/"));
    let refused = git(&["ls-remote", &url], &folder, Duration::from_secs(20)).expect("git runs");
    assert_ne!(refused.status, 0);
    assert!(refused.output.is_empty());
    // The same call with the protocols allowed reaches it: the refusal above is theirs.
    let allowed: Vec<_> = git_environment(std::env::vars_os())
        .into_iter()
        .filter(|(name, _)| name != "GIT_ALLOW_PROTOCOL")
        .collect();
    let program = git_program(std::env::var_os("PATH").as_deref()).expect("git on PATH");
    let reached = run(
        &program,
        &["ls-remote", &url],
        &folder,
        &allowed,
        Duration::from_secs(20),
        OUTPUT_LIMIT,
    )
    .expect("git runs");
    assert_eq!(reached.status, 0);
    assert!(!reached.output.is_empty());
    let local = git(
        &["rev-parse", "--is-inside-work-tree"],
        &remote,
        Duration::from_secs(20),
    )
    .expect("git runs");
    assert_eq!(
        (local.status, local.output.as_slice()),
        (0, b"true\n".as_slice())
    );
}
