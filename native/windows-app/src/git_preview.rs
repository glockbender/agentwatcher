//! What Git Protection's page asks Git about a repository: the key its rules are written under,
//! and what the repository itself says about a branch before the remote is asked. The twins of
//! Swift's `GitProtectionRepository` and `GitDeletionPreview`; which level follows is the core's
//! (`git_rules`).

use std::path::Path;
use std::time::Duration;

use agent_watch_core::git_rules::{
    DeletionPreview, INVALID_BRANCH, NOT_A_REPOSITORY, PROJECT_RULE_NOT_SAVED,
    UNREADABLE_REPOSITORY,
};

use crate::disk_usage::plain_canonical;
use crate::git_command::{CommandOutput, git};

/// As long as Swift gives `GitCommand`.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The configuration key in which a repository names the branches it protects.
const PROTECTED_BRANCH: &str = "mothership.protectedBranch";

/// The key the rules of the repository `folder` belongs to: its common Git folder, resolved, as
/// the executor finds it for a command run anywhere in the repository or in one of its linked
/// working copies (`canonical_directory` in `native/git-protection`).
///
/// # Errors
///
/// The page's sentence when the folder is in no repository or Git does not answer.
pub fn repository_key(folder: &Path) -> Result<String, String> {
    let answer = git(&["rev-parse", "--git-common-dir"], folder, TIMEOUT)
        .map_err(|failure| failure.text().to_owned())?;
    if answer.status != 0 {
        return Err(NOT_A_REPOSITORY.to_owned());
    }
    let text = String::from_utf8(answer.output).map_err(|_| NOT_A_REPOSITORY.to_owned())?;
    let common = text.strip_suffix('\n').unwrap_or(&text);
    let common = common.strip_suffix('\r').unwrap_or(common);
    if common.is_empty() {
        return Err(NOT_A_REPOSITORY.to_owned());
    }
    plain_canonical(&folder.join(common))
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
        .ok_or_else(|| NOT_A_REPOSITORY.to_owned())
}

/// What the repository in `folder` says about `branch`.
///
/// # Errors
///
/// The page's sentence for a name Git would not take as a branch, or a repository Git cannot
/// read.
pub fn read(folder: &Path, branch: &str) -> Result<DeletionPreview, String> {
    if branch.is_empty() || branch.chars().any(char::is_control) {
        return Err(INVALID_BRANCH.to_owned());
    }
    if asked(&["rev-parse", "--show-toplevel"], folder)?.status != 0 {
        return Err(UNREADABLE_REPOSITORY.to_owned());
    }
    let reference = format!("refs/heads/{branch}");
    match asked(&["check-ref-format", &reference], folder)?.status {
        0 => {}
        1 => return Err(INVALID_BRANCH.to_owned()),
        _ => return Err(UNREADABLE_REPOSITORY.to_owned()),
    }
    if branch == "main" || branch == "master" {
        return Ok(DeletionPreview::BuiltIn);
    }
    if names(branch, folder, false)? {
        return Ok(DeletionPreview::ProjectRule);
    }
    if names(branch, folder, true)? {
        return Ok(DeletionPreview::IncludedRule);
    }
    Ok(DeletionPreview::DependsOnRemote)
}

/// Adds the repository's own protection for `branch`, or takes it away, and reads again. Git
/// locks the configuration for each write, and only the exact value is touched, so other
/// branches stay, and so does what a second working copy writes meanwhile.
///
/// # Errors
///
/// As `read`, and when Git does not save the change.
pub fn set_project_rule(
    folder: &Path,
    branch: &str,
    protected: bool,
) -> Result<DeletionPreview, String> {
    let current = read(folder, branch)?;
    match (protected, current) {
        (true, DeletionPreview::DependsOnRemote) => {
            let answer = asked(
                &[
                    "config",
                    "--local",
                    "--fixed-value",
                    "--replace-all",
                    "--",
                    PROTECTED_BRANCH,
                    branch,
                    branch,
                ],
                folder,
            )?;
            if answer.status != 0 {
                return Err(PROJECT_RULE_NOT_SAVED.to_owned());
            }
        }
        (false, DeletionPreview::ProjectRule) => {
            let answer = asked(
                &[
                    "config",
                    "--local",
                    "--fixed-value",
                    "--unset-all",
                    "--",
                    PROTECTED_BRANCH,
                    branch,
                ],
                folder,
            )?;
            // Another writer may have taken it away already: what counts is the reading below.
            if answer.status != 0 && answer.status != 5 {
                return Err(PROJECT_RULE_NOT_SAVED.to_owned());
            }
        }
        _ => return Ok(current),
    }
    read(folder, branch)
}

/// Whether the repository's configuration names `branch` as protected: its own file alone, or
/// with the files it includes.
fn names(branch: &str, folder: &Path, includes: bool) -> Result<bool, String> {
    let answer = asked(
        &[
            "config",
            "--local",
            if includes {
                "--includes"
            } else {
                "--no-includes"
            },
            "--null",
            "--get-all",
            PROTECTED_BRANCH,
        ],
        folder,
    )?;
    if answer.status != 0 && answer.status != 1 {
        return Err(UNREADABLE_REPOSITORY.to_owned());
    }
    // Git compares reference names byte for byte, their Unicode normalization included.
    Ok(answer
        .output
        .split(|&byte| byte == 0)
        .any(|value| value == branch.as_bytes()))
}

fn asked(arguments: &[&str], folder: &Path) -> Result<CommandOutput, String> {
    git(arguments, folder, TIMEOUT).map_err(|failure| failure.text().to_owned())
}
