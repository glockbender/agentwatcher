//! What Git Protection's page asks Git about a repository: the key its rules are written under,
//! and what the repository itself says about a branch before the remote is asked. Which questions
//! those are, what the answers mean and how a rule is changed are the core's
//! (`git_preview`); this runs Git.

use std::path::Path;
use std::time::Duration;

use agent_watch_core::git_preview::{Answer, Problem, Reading, questions};
use agent_watch_core::git_rules::{DeletionPreview, NOT_A_REPOSITORY};

use crate::disk_usage::plain_canonical;
use crate::git_command::git;

/// As long as Swift gives `GitCommand`.
const TIMEOUT: Duration = Duration::from_secs(20);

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
    reading(folder, branch).map(|reading| reading.preview)
}

/// Adds the repository's own protection for `branch`, or takes it away, and reads again.
///
/// # Errors
///
/// As `read`, and when Git does not save the change.
pub fn set_project_rule(
    folder: &Path,
    branch: &str,
    protected: bool,
) -> Result<DeletionPreview, String> {
    let current = reading(folder, branch)?;
    let changes = current.changes(branch, protected);
    if changes.is_empty() {
        return Ok(current.preview);
    }
    for change in changes {
        let answer = asked(&change.arguments, folder)?;
        if !change.accepted.contains(&answer.status) {
            return Err(Problem::NotSaved.text().to_owned());
        }
    }
    read(folder, branch)
}

fn reading(folder: &Path, branch: &str) -> Result<Reading, String> {
    let words = |problem: Problem| problem.text().to_owned();
    let [root, name, own, included] = questions(branch).map_err(words)?;
    let answers = [
        asked(&root, folder)?,
        asked(&name, folder)?,
        asked(&own, folder)?,
        asked(&included, folder)?,
    ];
    Reading::of(branch, &answers).map_err(words)
}

fn asked(arguments: &[String], folder: &Path) -> Result<Answer, String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let said = git(&words, folder, TIMEOUT).map_err(|failure| failure.text().to_owned())?;
    Ok(Answer {
        status: said.status,
        output: String::from_utf8_lossy(&said.output).into_owned(),
    })
}
