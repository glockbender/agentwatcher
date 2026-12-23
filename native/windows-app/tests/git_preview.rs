//! What Git Protection's page asks Git, read from real repositories in folders of the test's own:
//! the twin of Swift's `GitDeletionPreviewTests`.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use agent_watch_core::git_rules::{DeletionPreview, INVALID_BRANCH, NOT_A_REPOSITORY};
use agent_watch_windows::disk_usage::plain_canonical;
use agent_watch_windows::git_preview::{read, repository_key, set_project_rule};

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
        "AgentWatchGitPreviewTests.{}.{}",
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

fn repository(scratch: &Scratch) -> PathBuf {
    let folder = scratch.0.join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    git(&["init", "--quiet", "-b", "main"], &folder);
    folder
}

#[test]
fn built_in_project_included_and_remote_rules_are_told_apart() {
    let scratch = scratch();
    let folder = repository(&scratch);
    assert_eq!(read(&folder, "main"), Ok(DeletionPreview::BuiltIn));
    assert_eq!(read(&folder, "master"), Ok(DeletionPreview::BuiltIn));
    assert_eq!(
        read(&folder, "release"),
        Ok(DeletionPreview::DependsOnRemote)
    );
    git(
        &["config", "--add", "mothership.protectedBranch", "release"],
        &folder,
    );
    assert_eq!(read(&folder, "release"), Ok(DeletionPreview::ProjectRule));
    // A name that only begins like a protected one is not protected.
    assert_eq!(
        read(&folder, "releases"),
        Ok(DeletionPreview::DependsOnRemote)
    );
    let included = scratch.0.join("shared.gitconfig");
    std::fs::write(&included, "[mothership]\n\tprotectedBranch = staging\n").unwrap();
    git(
        &["config", "include.path", included.to_str().unwrap()],
        &folder,
    );
    assert_eq!(read(&folder, "staging"), Ok(DeletionPreview::IncludedRule));
}

/// The hook and the executor ignore letter case, so the preview does, and a rule written in
/// another case can be taken away.
#[test]
fn letter_case_changes_nothing_in_the_preview() {
    let scratch = scratch();
    let folder = repository(&scratch);
    for name in ["Main", "MASTER"] {
        assert_eq!(read(&folder, name), Ok(DeletionPreview::BuiltIn), "{name}");
    }
    for value in ["Релиз", "релиз", "other"] {
        git(
            &["config", "--add", "mothership.protectedBranch", value],
            &folder,
        );
    }
    assert_eq!(read(&folder, "РЕЛИЗ"), Ok(DeletionPreview::ProjectRule));
    assert_eq!(
        set_project_rule(&folder, "РЕЛИЗ", false),
        Ok(DeletionPreview::DependsOnRemote)
    );
    assert_eq!(read(&folder, "Other"), Ok(DeletionPreview::ProjectRule));
}

#[test]
fn a_name_git_would_not_take_is_refused_before_anything_is_asked() {
    let scratch = scratch();
    let folder = repository(&scratch);
    for name in ["", "bad..name", "two words", "tab\there", "ends.lock"] {
        assert_eq!(
            read(&folder, name),
            Err(INVALID_BRANCH.to_owned()),
            "{name:?}"
        );
    }
}

#[test]
fn removing_the_project_rule_leaves_other_branches() {
    let scratch = scratch();
    let folder = repository(&scratch);
    assert_eq!(
        set_project_rule(&folder, "release", true),
        Ok(DeletionPreview::ProjectRule)
    );
    assert_eq!(
        set_project_rule(&folder, "staging", true),
        Ok(DeletionPreview::ProjectRule)
    );
    assert_eq!(
        set_project_rule(&folder, "release", false),
        Ok(DeletionPreview::DependsOnRemote)
    );
    assert_eq!(read(&folder, "staging"), Ok(DeletionPreview::ProjectRule));
    // The built-in names are not the repository's to give away.
    assert_eq!(
        set_project_rule(&folder, "main", false),
        Ok(DeletionPreview::BuiltIn)
    );
}

/// Rust only: the key is the common Git folder, the same from the repository, from a folder
/// inside it and from a linked working copy, and a folder outside any repository has none.
#[test]
fn a_repository_and_its_linked_working_copies_share_one_key() {
    let scratch = scratch();
    let folder = repository(&scratch);
    git(
        &["commit", "--quiet", "--allow-empty", "-m", "first"],
        &folder,
    );
    let inside = folder.join("src");
    std::fs::create_dir_all(&inside).unwrap();
    let linked = scratch.0.join("linked");
    git(
        &["worktree", "add", "--quiet", linked.to_str().unwrap()],
        &folder,
    );
    let key = repository_key(&folder).unwrap();
    assert_eq!(
        key,
        plain_canonical(&folder.join(".git"))
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(repository_key(&inside).unwrap(), key);
    assert_eq!(repository_key(&linked).unwrap(), key);
    let outside = scratch.0.join("plain");
    std::fs::create_dir_all(&outside).unwrap();
    assert_eq!(repository_key(&outside), Err(NOT_A_REPOSITORY.to_owned()));
}
