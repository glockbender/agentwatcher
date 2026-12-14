//! The working copy a folder belongs to, read from real repositories in folders of the test's own.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use agent_watch_windows::disk_usage::plain_canonical;
use agent_watch_windows::git_working_copy::read;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn scratch() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchGitWorkingCopyTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Scratch(plain_canonical(&root).unwrap())
}

/// Git without the person's or the machine's configuration.
fn git(arguments: &[&str], folder: &Path) {
    let status = Command::new("git")
        .args(["-c", "init.templateDir=", "-c", "core.hooksPath=NUL"])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap()
        .status;
    assert!(status.success(), "git {arguments:?}");
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

/// Swift's case puts line feeds into the folder's name; Windows takes none, so the name here
/// holds what Windows does take and a careless reading would break: spaces, a character outside
/// ASCII and a dot inside.
#[test]
fn repository_path_preserves_spaces_and_characters_outside_ascii() {
    let scratch = scratch();
    let repository = scratch.0.join("repo name ü.v2");
    let child = repository.join("src");
    std::fs::create_dir_all(&child).unwrap();
    git(&["init", "--quiet"], &repository);

    let copy = read(&child).unwrap();
    assert_eq!(copy.root, text(&repository));
    assert_eq!(copy.common_directory, text(&repository.join(".git")));
    assert_eq!(copy.project, text(&repository));
}

/// A linked working copy names the same repository as the main one, with a root of its own.
#[test]
fn a_linked_copy_shares_the_repository_and_keeps_its_own_root() {
    let scratch = scratch();
    let repository = scratch.0.join("project");
    std::fs::create_dir_all(&repository).unwrap();
    git(&["init", "--quiet", "-b", "main"], &repository);
    git(
        &["commit", "--quiet", "--allow-empty", "-m", "Fixture"],
        &repository,
    );
    let linked = scratch.0.join("linked");
    git(
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "side",
            text(&linked).as_str(),
        ],
        &repository,
    );

    let main = read(&repository).unwrap();
    let side = read(&linked).unwrap();
    assert_eq!(side.common_directory, main.common_directory);
    assert_eq!(side.project, text(&repository));
    assert_eq!(side.root, text(&linked));
}

/// A bare repository is its own project: its Git folder is not called `.git`.
#[test]
fn a_bare_repository_is_its_own_project() {
    let scratch = scratch();
    let bare = scratch.0.join("store.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&["init", "--quiet", "--bare"], &bare);
    let source = scratch.0.join("source");
    std::fs::create_dir_all(&source).unwrap();
    git(&["init", "--quiet", "-b", "main"], &source);
    git(
        &["commit", "--quiet", "--allow-empty", "-m", "Fixture"],
        &source,
    );
    git(&["push", "--quiet", text(&bare).as_str(), "main"], &source);
    let linked = scratch.0.join("checkout");
    git(
        &["worktree", "add", "--quiet", text(&linked).as_str(), "main"],
        &bare,
    );

    let copy = read(&linked).unwrap();
    assert_eq!(copy.common_directory, text(&bare));
    assert_eq!(copy.project, text(&bare));
    assert_eq!(copy.root, text(&linked));
}

/// A folder in no repository has no working copy; the control shows the same folder has one
/// once it is made a repository.
#[test]
fn a_folder_outside_any_repository_has_none() {
    let scratch = scratch();
    let folder = scratch.0.join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    // The temporary folder could itself lie in a repository; then there is nothing to show.
    if Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(&folder)
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .output()
        .unwrap()
        .status
        .success()
    {
        return;
    }
    assert_eq!(read(&folder), None);
    git(&["init", "--quiet"], &folder);
    assert!(read(&folder).is_some());
}

/// Git's format of a linked copy written by hand, as Swift's case writes it, outside the
/// repository: the copy names the first repository and not the second of the same name. Paths
/// are written with forward slashes, which Git for Windows reads.
#[test]
fn repository_identity_survives_an_external_worktree_and_separates_same_named_roots() {
    let scratch = scratch();
    let repository = |parent: &str| {
        let root = scratch.0.join(parent).join("project");
        std::fs::create_dir_all(&root).unwrap();
        git(&["init", "--quiet"], &root);
        root
    };
    let first = repository("first");
    let second = repository("second");
    let admin = first.join(".git").join("worktrees").join("external");
    let copy = scratch.0.join("external");
    let nested = copy.join("src");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(&nested).unwrap();
    let slashed = |path: &Path| text(path).replace('\\', "/");
    std::fs::write(copy.join(".git"), format!("gitdir: {}\n", slashed(&admin))).unwrap();
    std::fs::write(
        admin.join("gitdir"),
        format!("{}\n", slashed(&copy.join(".git"))),
    )
    .unwrap();
    std::fs::write(admin.join("commondir"), "../..\n").unwrap();
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/example\n").unwrap();

    let linked = read(&nested).unwrap();
    assert_eq!(
        Some(&linked.common_directory),
        read(&first).map(|copy| copy.common_directory).as_ref()
    );
    assert_eq!(linked.root, text(&copy));
    assert_eq!(linked.project, text(&first));
    assert_ne!(
        linked.common_directory,
        read(&second).unwrap().common_directory
    );
}
