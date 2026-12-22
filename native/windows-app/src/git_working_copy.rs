//! The Git working copy a folder belongs to, for the projects overview: the twin of
//! `GitWorkingCopy.read` in Swift. Only the repository's shared Git folder names a repository
//! across its working copies; which chats the window lists is the core's (`project_catalog`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_watch_core::project_catalog::GitWorkingCopy;
use agent_watch_core::working_copies::project_folder;

use crate::worktree_report::git_path;

/// How long each of Git's two answers may take, as Swift gives them. The projects window shows
/// its rows once every folder has answered, so one that does not must not hold them for long.
const CALL_LIMIT: Duration = Duration::from_secs(5);

/// The working copy `folder` lies in, its paths resolved as `plain_canonical` spells them; `None`
/// when the folder is in none, Git does not answer in time, or a path is not Unicode.
pub fn read(folder: &Path) -> Option<GitWorkingCopy> {
    let common = git_path(
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        folder,
        Instant::now() + CALL_LIMIT,
    )
    .ok()?;
    let root = git_path(
        &["rev-parse", "--path-format=absolute", "--show-toplevel"],
        folder,
        Instant::now() + CALL_LIMIT,
    )
    .ok()?;
    let components = common
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;
    let project: PathBuf = project_folder(&components).iter().collect();
    Some(GitWorkingCopy {
        common_directory: common.to_str()?.to_owned(),
        root: root.to_str()?.to_owned(),
        project: project.to_str()?.to_owned(),
    })
}
