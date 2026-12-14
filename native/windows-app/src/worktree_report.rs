//! The disk report of a repository's working copies on Windows, the twin of
//! `WorktreeDiskScanner.scan` in Swift: Git's list of copies, and for each its owner, what speaks
//! against touching it, its size and its build folders. The conclusions are the core's
//! (`working_copies`); this module asks Git and the disk.
//!
//! It follows only Git's list for the chosen repository and never searches the home folder. It
//! offers no cleanup: a build folder may be marked for assessment, but how Windows tells that
//! nobody uses a cache's files is not decided (`docs/working-copies-windows.md`).

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use agent_watch_core::working_copies::{
    BUILD_FOLDER_NAMES, BuildFolderFinding, BuildFolderStanding, CACHE_TAG_NAME,
    CACHE_TAG_SIGNATURE, OPERATION_MARKERS, RemoteHistory, WorktreeChanges, WorktreeConcern,
    WorktreeInspection, WorktreeOwner, WorktreeRecord, WorktreeScanFailure, assess_worktree,
    filter_overrides, index_shows_every_path, is_cache_tag, lies_in, report_build_folder,
    report_order, status_changes, worktree_list,
};

use crate::disk_usage::{measured_bytes, plain_canonical};
use crate::git_command::{CommandFailure, CommandOutput, git};
use crate::system::file_facts;

/// The longest one Git call runs, as in Swift.
const CALL_LIMIT: Duration = Duration::from_secs(10);
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// The working copies of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeDiskReport {
    /// The repository's shared Git folder.
    pub repository: PathBuf,
    /// The largest first; what could not be measured last.
    pub worktrees: Vec<WorktreeDiskEntry>,
}

impl WorktreeDiskReport {
    /// The bytes of every build folder that was measured.
    pub fn measured_bytes(&self) -> i64 {
        self.worktrees
            .iter()
            .flat_map(|entry| &entry.folders)
            .filter_map(|folder| folder.allocated_bytes)
            .fold(0, i64::saturating_add)
    }
}

/// One working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeDiskEntry {
    /// The folder as Git names it.
    pub folder: PathBuf,
    pub branch: Option<String>,
    pub owner: Option<WorktreeOwner>,
    /// `None` when the copy could not be looked at.
    pub remote_history: Option<RemoteHistory>,
    pub allocated_bytes: Option<i64>,
    pub changes: Option<WorktreeChanges>,
    pub concerns: Vec<WorktreeConcern>,
    pub folders: Vec<WorktreeBuildFolder>,
}

/// One build folder of a working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeBuildFolder {
    pub folder: PathBuf,
    pub allocated_bytes: Option<i64>,
    pub evidence: &'static str,
    pub concern: String,
    /// Whether the core would have the folder assessed for cleanup. Nothing assesses it on
    /// Windows yet, so nothing is offered.
    pub assess_cleanup: bool,
}

/// Reports the working copies of the repository `folder` is in, within `time_limit`.
/// `active_folders` are the folders the open sessions work in, or `None` when that is not known.
///
/// # Errors
///
/// The folder is not in a repository Git can read, Git's list cannot be read, or time ran out.
pub fn scan(
    folder: &Path,
    time_limit: Duration,
    active_folders: Option<&BTreeSet<PathBuf>>,
) -> Result<WorktreeDiskReport, WorktreeScanFailure> {
    let deadline = Instant::now() + time_limit;
    let common = git_path(
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        folder,
        deadline,
    )?;
    let list = run_git(&["worktree", "list", "--porcelain", "-z"], folder, deadline)?;
    if list.status != 0 {
        return Err(WorktreeScanFailure::Repository);
    }
    let records = worktree_list(&list.output, |path| Path::new(path).is_absolute())
        .ok_or(WorktreeScanFailure::List)?;
    let mut boundaries: BTreeSet<PathBuf> = records
        .iter()
        .map(|record| resolved(Path::new(&record.path)))
        .collect();
    boundaries.insert(common.clone());
    let mut worktrees: Vec<_> = records
        .iter()
        .map(|record| inspect(record, &common, &boundaries, active_folders, deadline))
        .collect();
    worktrees.sort_by(|left, right| {
        ordered(
            left.allocated_bytes,
            &left.folder,
            right.allocated_bytes,
            &right.folder,
        )
    });
    Ok(WorktreeDiskReport {
        repository: common,
        worktrees,
    })
}

fn ordered(left: Option<i64>, left_path: &Path, right: Option<i64>, right_path: &Path) -> Ordering {
    report_order(
        (left, &left_path.to_string_lossy()),
        (right, &right_path.to_string_lossy()),
    )
}

/// What the copy found at `folder` says, for one record of Git's list.
#[derive(Default)]
struct Found {
    root: Option<PathBuf>,
    bytes: Option<i64>,
    changes: Option<WorktreeChanges>,
}

fn inspect(
    record: &WorktreeRecord,
    common: &Path,
    boundaries: &BTreeSet<PathBuf>,
    active_folders: Option<&BTreeSet<PathBuf>>,
    deadline: Instant,
) -> WorktreeDiskEntry {
    let folder = PathBuf::from(&record.path);
    let mut found = Found::default();
    let assessment = assess_worktree(record, || {
        // A stale registration may now name another repository: its data is not read.
        let actual = git_path(
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            &folder,
            deadline,
        )?;
        if actual != common {
            return Err(WorktreeScanFailure::ChangedRepository);
        }
        let root = git_path(&["rev-parse", "--show-toplevel"], &folder, deadline)?;
        if Some(&root) != plain_canonical(&folder).ok().as_ref() {
            return Err(WorktreeScanFailure::ChangedRepository);
        }
        let admin = git_path(&["rev-parse", "--absolute-git-dir"], &folder, deadline)?;
        let owner_markers = WorktreeOwner::ALL
            .into_iter()
            .filter(|owner| is_regular_file(&admin.join(owner.marker())))
            .collect();
        let operations = OPERATION_MARKERS
            .into_iter()
            .filter(|marker| std::fs::symlink_metadata(admin.join(marker)).is_ok())
            .map(str::to_owned)
            .collect();
        found.bytes = measured_bytes(&root, boundaries, deadline).ok();
        found.changes = found
            .bytes
            .and_then(|_| working_changes(&root, deadline).ok());
        let used_by_chat = active_folders.and_then(|folders| used_by(folders, &root));
        found.root = Some(root);
        Ok(WorktreeInspection {
            owner_markers,
            operations,
            measured: found.bytes.is_some(),
            changes: found.changes,
            used_by_chat,
        })
    });
    let mut folders = Vec::new();
    let mut remote_history = None;
    if let Some(root) = found
        .root
        .as_deref()
        .filter(|_| assessment.folders_inspected)
    {
        folders = BUILD_FOLDER_NAMES
            .into_iter()
            .filter_map(|name| {
                build_folder(
                    name,
                    root,
                    boundaries,
                    assessment.may_offer_cleanup,
                    deadline,
                )
            })
            .collect();
        folders.sort_by(|left, right| {
            ordered(
                left.allocated_bytes,
                &left.folder,
                right.allocated_bytes,
                &right.folder,
            )
        });
        let history = run_git(
            &[
                "for-each-ref",
                "--count=1",
                "--contains=HEAD",
                "--format=%(refname)",
                "refs/remotes/",
            ],
            &folder,
            deadline,
        )
        .ok()
        .filter(|result| result.status == 0);
        remote_history = Some(RemoteHistory::from_git(
            history.as_ref().map(|result| result.output.as_slice()),
        ));
    }
    WorktreeDiskEntry {
        folder,
        branch: assessment.branch,
        owner: assessment.owner,
        remote_history,
        allocated_bytes: found.bytes,
        changes: found.changes,
        concerns: assessment.concerns,
        folders,
    }
}

/// Whether an open session works in the copy at `root`; `None` when a folder cannot be resolved,
/// since a session whose folder is unknown may be working there.
fn used_by(folders: &BTreeSet<PathBuf>, root: &Path) -> Option<bool> {
    let root: Vec<_> = components(root);
    let mut used = false;
    for folder in folders {
        let folder = plain_canonical(folder).ok()?;
        used |= lies_in(&components(&folder), &root);
    }
    Some(used)
}

/// A path's components, each folded to lower case, as Windows compares names.
fn components(path: &Path) -> Vec<String> {
    path.components()
        .filter(|component| !matches!(component, Component::CurDir))
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

fn build_folder(
    name: &str,
    root: &Path,
    boundaries: &BTreeSet<PathBuf>,
    may_offer_cleanup: bool,
    deadline: Instant,
) -> Option<WorktreeBuildFolder> {
    use std::os::windows::fs::MetadataExt;
    let folder = root.join(name);
    let (finding, allocated_bytes) = match std::fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => (
            BuildFolderFinding::Failed(WorktreeScanFailure::Metadata),
            None,
        ),
        Ok(metadata) if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
            (BuildFolderFinding::SymbolicLink, None)
        }
        Ok(metadata) if !metadata.is_dir() => return None,
        Ok(_) => measured_finding(&folder, name, root, boundaries, deadline),
    };
    let report = report_build_folder(finding, may_offer_cleanup);
    Some(WorktreeBuildFolder {
        folder,
        allocated_bytes,
        evidence: report.evidence,
        concern: report.concern,
        assess_cleanup: report.assess_cleanup,
    })
}

/// What a plain folder at a build folder's name is: on the copy's volume, how Git regards it,
/// and its size when it was measured.
fn measured_finding(
    folder: &Path,
    name: &str,
    root: &Path,
    boundaries: &BTreeSet<PathBuf>,
    deadline: Instant,
) -> (BuildFolderFinding, Option<i64>) {
    let same_volume = match (file_facts(folder), file_facts(root)) {
        (Ok(inner), Ok(outer)) => inner.volume == outer.volume,
        _ => false,
    };
    if !same_volume {
        return (BuildFolderFinding::OtherFileSystem, None);
    }
    let standing = (|| {
        let tracked = run_git(&["ls-files", "--cached", "-z", "--", name], root, deadline)?;
        let ignored = run_git(&["check-ignore", "--quiet", "--", name], root, deadline)?;
        BuildFolderStanding::from_git(tracked.status, !tracked.output.is_empty(), ignored.status)
            .ok_or(WorktreeScanFailure::Metadata)
    })();
    let standing = match standing {
        Ok(standing) => standing,
        Err(failure) => return (BuildFolderFinding::Failed(failure), None),
    };
    if boundaries.contains(folder) {
        return (BuildFolderFinding::ListedSeparately(standing), None);
    }
    match measured_bytes(folder, boundaries, deadline) {
        Ok(bytes) => {
            let tagged = has_cache_tag(folder);
            (
                BuildFolderFinding::Measured { standing, tagged },
                Some(bytes),
            )
        }
        Err(failure) => (BuildFolderFinding::Failed(failure), None),
    }
}

/// Whether the folder holds a valid cache tag, read from a regular file, not through a link.
fn has_cache_tag(folder: &Path) -> bool {
    let path = folder.join(CACHE_TAG_NAME);
    if !is_regular_file(&path) {
        return false;
    }
    let mut head = vec![0_u8; CACHE_TAG_SIGNATURE.len()];
    std::fs::File::open(&path)
        .and_then(|mut file| file.read_exact(&mut head))
        .is_ok()
        && is_cache_tag(&head)
}

/// The index can hide paths from ordinary status, and a submodule's inspection may run its own
/// configuration: either leaves the copy's status unknown. Status runs with every content filter
/// turned off and no hook.
fn working_changes(root: &Path, deadline: Instant) -> Result<WorktreeChanges, WorktreeScanFailure> {
    let flags = run_git(&["ls-files", "-v", "--stage", "-z"], root, deadline)?;
    if flags.status != 0 || !index_shows_every_path(&flags.output) {
        return Err(WorktreeScanFailure::Metadata);
    }
    let filters = run_git(
        &[
            "config",
            "--name-only",
            "--null",
            "--get-regexp",
            r"^filter\..*\.(clean|process|required)$",
        ],
        root,
        deadline,
    )?;
    if !matches!(filters.status, 0 | 1) {
        return Err(WorktreeScanFailure::Metadata);
    }
    let overrides = filter_overrides(&filters.output).ok_or(WorktreeScanFailure::Metadata)?;
    let mut arguments = vec![
        "-c",
        "core.hooksPath=NUL",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "core.ignoreStat=false",
    ];
    for value in &overrides {
        arguments.extend(["-c", value.as_str()]);
    }
    arguments.extend([
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--ignore-submodules=none",
        "--untracked-files=normal",
    ]);
    let status = run_git(&arguments, root, deadline)?;
    if status.status != 0 {
        return Err(WorktreeScanFailure::Metadata);
    }
    status_changes(&status.output).ok_or(WorktreeScanFailure::Metadata)
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

/// A path for comparison: resolved when it exists, as Git printed it otherwise.
fn resolved(path: &Path) -> PathBuf {
    plain_canonical(path).unwrap_or_else(|_| path.to_path_buf())
}

/// One absolute path Git prints, resolved. Only Git's last line feed is taken off: one inside
/// the path belongs to it.
pub(crate) fn git_path(
    arguments: &[&str],
    folder: &Path,
    deadline: Instant,
) -> Result<PathBuf, WorktreeScanFailure> {
    let result = run_git(arguments, folder, deadline)?;
    let text = std::str::from_utf8(&result.output).map_err(|_| WorktreeScanFailure::Repository)?;
    let path = text
        .strip_suffix('\n')
        .filter(|path| result.status == 0 && !path.contains('\0'))
        .ok_or(WorktreeScanFailure::Repository)?;
    if !Path::new(path).is_absolute() {
        return Err(WorktreeScanFailure::Repository);
    }
    plain_canonical(Path::new(path)).map_err(|_| WorktreeScanFailure::Repository)
}

fn run_git(
    arguments: &[&str],
    folder: &Path,
    deadline: Instant,
) -> Result<CommandOutput, WorktreeScanFailure> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(WorktreeScanFailure::Timeout);
    }
    git(arguments, folder, left.min(CALL_LIMIT)).map_err(|failure| match failure {
        CommandFailure::TimedOut => WorktreeScanFailure::Timeout,
        _ => WorktreeScanFailure::Repository,
    })
}
