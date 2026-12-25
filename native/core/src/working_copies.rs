//! What Agent Watch concludes about a repository's working copies from what Git answered.
//!
//! The disk report and the project browser ask Git and the file system a handful of
//! questions: which working copies a repository has, whether a copy has changes, which
//! marker files lie in its Git folder, whether a build folder is tracked or ignored, which
//! folder a chat works in. Asking is the caller's: it runs Git, walks folders, reads the
//! clock and gives up when time runs out. What the answers mean is here, so that both
//! systems draw the same conclusions from the same answers.
//!
//! Paths stay the caller's (ADR-0030). A path Git printed comes back as the text it was;
//! whether it is absolute is asked of the caller, and a folder is compared as its
//! components, root first, after the caller resolved its links.
//!
//! The Mac app asks through `working_copies_bridge`.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::capture::label_for_raw_identifier;
use crate::foreign_json::{self, as_object, as_str};
use crate::session::{SessionPhase, SessionSnapshot, SessionThreadKind};
use crate::wire::SessionClientKind;

/// Folder names worth measuring inside a working copy. They are candidates to inspect, never
/// a list of what may be deleted: a project can keep source files in any of them, and Git's
/// tracking and ignore rules stay separate evidence.
pub const BUILD_FOLDER_NAMES: [&str; 10] = [
    ".build",
    "target",
    "node_modules",
    "build",
    "dist",
    ".gradle",
    ".next",
    ".cache",
    ".venv",
    "vendor",
];

/// Entries of a working copy's Git folder that mean an operation is unfinished or a lock is
/// held. Any of them existing, whatever its kind, speaks against touching the copy.
pub const OPERATION_MARKERS: [&str; 10] = [
    "MERGE_HEAD",
    "REBASE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "BISECT_START",
    "sequencer",
    "index.lock",
];

/// The first bytes of a cache directory tag: a folder that holds one declares its contents
/// rebuildable (the Cache Directory Tagging Specification).
pub const CACHE_TAG_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// The name of the file that holds the cache directory tag.
pub const CACHE_TAG_NAME: &str = "CACHEDIR.TAG";

/// Whether a file's first bytes are a cache directory tag.
pub fn is_cache_tag(head: &[u8]) -> bool {
    head.starts_with(CACHE_TAG_SIGNATURE)
}

/// One working copy as `git worktree list --porcelain -z` names it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeRecord {
    /// The folder, as Git printed it.
    pub path: String,
    /// The branch checked out, without `refs/heads/`; `None` when the copy is detached.
    pub branch: Option<String>,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
}

/// The working copies in the output of `git worktree list --porcelain -z`, or `None` when
/// the output is not such a list. With `-z` both fields and records end with a NUL, so a
/// newline or a space belongs to the path. A list whose last byte is not a NUL was cut short;
/// a path the caller does not call absolute, a field before the first path, or a list with no
/// copy at all is not a list.
pub fn worktree_list(
    output: &[u8],
    is_absolute: impl Fn(&str) -> bool,
) -> Option<Vec<WorktreeRecord>> {
    if output.last() != Some(&0) {
        return None;
    }
    let text = std::str::from_utf8(output).ok()?;
    let mut records = Vec::new();
    let mut current: Option<WorktreeRecord> = None;
    for field in text.split('\0') {
        if field.is_empty() {
            records.extend(current.take());
        } else if let Some(path) = field.strip_prefix("worktree ") {
            if current.is_some() || path.is_empty() || !is_absolute(path) {
                return None;
            }
            current = Some(WorktreeRecord {
                path: path.to_owned(),
                ..WorktreeRecord::default()
            });
        } else {
            let record = current.as_mut()?;
            if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                record.branch = Some(branch.to_owned());
            }
            record.bare |= field == "bare";
            record.locked |= field == "locked" || field.starts_with("locked ");
            record.prunable |= field == "prunable" || field.starts_with("prunable ");
        }
    }
    (!records.is_empty()).then_some(records)
}

/// What a working copy holds that its commit does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorktreeChanges {
    pub has_staged_changes: bool,
    pub has_tracked_edits: bool,
    pub has_untracked_files: bool,
}

impl WorktreeChanges {
    pub fn is_clean(self) -> bool {
        !self.has_staged_changes && !self.has_tracked_edits && !self.has_untracked_files
    }
}

/// Whether ordinary status can be trusted to see every path, from the output of
/// `git ls-files -v --stage -z`. A path the index hides from status (any flag but `H`) or a
/// submodule (whose inspection may run its own configuration) leaves it unknown.
pub fn index_shows_every_path(listing: &[u8]) -> bool {
    records(listing).all(|record| record.starts_with(b"H ") && !record.starts_with(b"H 160000 "))
}

/// The changes in the output of `git status --porcelain=v1 -z --no-renames`, or `None` when
/// the output is not that. With no renames each path is one record, and only its two leading
/// status bytes are read, so a path may hold a newline or bytes that are not UTF-8.
pub fn status_changes(porcelain: &[u8]) -> Option<WorktreeChanges> {
    let mut changes = WorktreeChanges::default();
    for record in records(porcelain) {
        let [index, tree, ..] = record else {
            return None;
        };
        if (index, tree) == (&b'?', &b'?') {
            changes.has_untracked_files = true;
        } else {
            changes.has_staged_changes |= *index != b' ';
            changes.has_tracked_edits |= *tree != b' ';
        }
    }
    Some(changes)
}

/// The configuration that turns off each content filter, from the output of
/// `git config --name-only --null --get-regexp '^filter\..*\.(clean|process|required)$'`:
/// each value goes after its own `-c`, so that status runs no program a repository names.
/// A required filter is made optional and every command is emptied. `None` when a name is
/// not text.
pub fn filter_overrides(names: &[u8]) -> Option<Vec<String>> {
    records(names)
        .map(|key| {
            let name = std::str::from_utf8(key).ok()?;
            Some(if name.ends_with(".required") {
                format!("{name}=false")
            } else {
                format!("{name}=")
            })
        })
        .collect()
}

/// The arguments of the status `status_changes` reads, from the names `filter_overrides` reads:
/// no hook runs (`null_device` stands in for their folder), no content filter does, and neither
/// a cache nor a setting may hide an edit.
pub fn status_arguments(filter_names: &[u8], null_device: &str) -> Option<Vec<String>> {
    let settings = [
        format!("core.hooksPath={null_device}"),
        "core.untrackedCache=false".into(),
        "core.ignoreStat=false".into(),
    ];
    Some(
        settings
            .into_iter()
            .chain(filter_overrides(filter_names)?)
            .flat_map(|setting| ["-c".to_owned(), setting])
            .chain(
                [
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "--untracked-files=normal",
                ]
                .map(str::to_owned),
            )
            .collect(),
    )
}

fn records(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
}

/// The app that made a working copy, as a marker file in the copy's Git folder says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorktreeOwner {
    Claude,
    Codex,
    Mothership,
}

impl WorktreeOwner {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Mothership];

    /// The file the owner leaves in the copy's Git folder.
    pub fn marker(self) -> &'static str {
        match self {
            Self::Claude => "claude-desktop-worktree",
            Self::Codex => "codex-thread.json",
            Self::Mothership => "mothership-worktree",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Mothership => "Mothership",
        }
    }

    /// Whether the owner retires its own copies: such a copy is left to its controls.
    pub fn manages_its_copies(self) -> bool {
        matches!(self, Self::Claude | Self::Codex)
    }
}

/// Why a working copy could not be looked at. The text is what the report shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeScanFailure {
    Repository,
    ChangedRepository,
    List,
    Metadata,
    Size,
    Timeout,
}

impl WorktreeScanFailure {
    pub fn text(self) -> &'static str {
        match self {
            Self::Repository => {
                "Could not read this Git repository. The folder may be unavailable or inaccessible."
            }
            Self::ChangedRepository => {
                "This folder no longer belongs to the selected repository. It was not scanned."
            }
            Self::List => {
                "Could not interpret Git\u{2019}s working-copy list. No cleanup is available."
            }
            Self::Metadata => "Could not check Git tracking and ignore rules.",
            Self::Size => "Could not measure the whole folder. Its size is unknown.",
            Self::Timeout => {
                "The scan reached its time limit. Try scanning again when the disk is less busy."
            }
        }
    }
}

/// Something that speaks against touching a working copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeConcern {
    Locked,
    Prunable,
    Bare,
    ConflictingOwners,
    /// One of `OPERATION_MARKERS` exists in the copy's Git folder.
    GitOperation(&'static str),
    ManagedByAgent,
    NotMeasured,
    LocalChanges,
    ChangesUnverified,
    UsedByObservedChat,
    SessionActivityUnavailable,
    Failed(WorktreeScanFailure),
}

impl WorktreeConcern {
    pub fn text(self) -> String {
        match self {
            Self::Locked => "Git marks this working copy as locked. Leave it in place.".into(),
            Self::Prunable => {
                "Git marks this registration as prunable; the folder may be unavailable.".into()
            }
            Self::Bare => "Bare repository: there is no working folder to inspect.".into(),
            Self::ConflictingOwners => "Conflicting owner markers; the owner is unknown.".into(),
            Self::GitOperation(marker) => format!("Git operation or lock present: {marker}."),
            Self::ManagedByAgent => {
                "This app manages the working copy. Use its own controls to retire it.".into()
            }
            Self::NotMeasured => "The whole working copy could not be measured.".into(),
            Self::LocalChanges => {
                "This working copy has local changes. Keep its files in place.".into()
            }
            Self::ChangesUnverified => {
                "Could not verify all working files and staged changes. Review this copy manually."
                    .into()
            }
            Self::UsedByObservedChat => "An observed chat uses this working copy.".into(),
            Self::SessionActivityUnavailable => {
                "Session activity is unavailable. Review this working copy manually.".into()
            }
            Self::Failed(failure) => failure.text().into(),
        }
    }
}

/// What the caller found in a working copy that is still the repository's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeInspection {
    /// The owners whose marker is a regular file in the copy's Git folder.
    pub owner_markers: Vec<WorktreeOwner>,
    /// The `OPERATION_MARKERS` that exist in the copy's Git folder.
    pub operations: Vec<String>,
    /// Whether the whole copy was measured.
    pub measured: bool,
    /// The copy's changes; `None` when status could not be trusted. Read only when the copy
    /// was measured, so the caller need not ask Git otherwise.
    pub changes: Option<WorktreeChanges>,
    /// Whether an observed chat works inside the copy; `None` when which folders the open
    /// chats use is not known.
    pub used_by_chat: Option<bool>,
}

/// What the report says about one working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeAssessment {
    pub branch: Option<String>,
    pub owner: Option<WorktreeOwner>,
    pub concerns: Vec<WorktreeConcern>,
    /// Whether the copy's build folders were looked at.
    pub folders_inspected: bool,
    /// Whether nothing speaks against the copy, so a tagged cache in it may be offered for
    /// cleanup.
    pub may_offer_cleanup: bool,
}

/// What the report says about a working copy. `inspect` is asked only for a copy that has a
/// working folder; it fails when the copy cannot be read or has become another repository's.
pub fn assess_worktree(
    record: &WorktreeRecord,
    inspect: impl FnOnce() -> Result<WorktreeInspection, WorktreeScanFailure>,
) -> WorktreeAssessment {
    if record.bare {
        // A bare registration has nothing to inspect, and its one concern says so.
        return WorktreeAssessment {
            branch: None,
            owner: None,
            concerns: vec![WorktreeConcern::Bare],
            folders_inspected: false,
            may_offer_cleanup: false,
        };
    }
    let mut concerns = Vec::new();
    if record.locked {
        concerns.push(WorktreeConcern::Locked);
    }
    if record.prunable {
        concerns.push(WorktreeConcern::Prunable);
    }
    let inspection = match inspect() {
        Ok(inspection) => inspection,
        Err(failure) => {
            concerns.push(WorktreeConcern::Failed(failure));
            return WorktreeAssessment {
                branch: record.branch.clone(),
                owner: None,
                concerns,
                folders_inspected: false,
                may_offer_cleanup: false,
            };
        }
    };
    let owners: Vec<WorktreeOwner> = WorktreeOwner::ALL
        .into_iter()
        .filter(|owner| inspection.owner_markers.contains(owner))
        .collect();
    let owner = match owners.as_slice() {
        [owner] => Some(*owner),
        _ => None,
    };
    if owners.len() > 1 {
        concerns.push(WorktreeConcern::ConflictingOwners);
    }
    concerns.extend(
        OPERATION_MARKERS
            .into_iter()
            .filter(|marker| inspection.operations.iter().any(|found| found == marker))
            .map(WorktreeConcern::GitOperation),
    );
    if owner.is_some_and(WorktreeOwner::manages_its_copies) {
        concerns.push(WorktreeConcern::ManagedByAgent);
    }
    if !inspection.measured {
        concerns.push(WorktreeConcern::NotMeasured);
    }
    match inspection.changes.filter(|_| inspection.measured) {
        Some(changes) if !changes.is_clean() => concerns.push(WorktreeConcern::LocalChanges),
        Some(_) => {}
        None => concerns.push(WorktreeConcern::ChangesUnverified),
    }
    match inspection.used_by_chat {
        Some(true) => concerns.push(WorktreeConcern::UsedByObservedChat),
        Some(false) => {}
        None => concerns.push(WorktreeConcern::SessionActivityUnavailable),
    }
    WorktreeAssessment {
        branch: record.branch.clone(),
        owner,
        may_offer_cleanup: concerns.is_empty(),
        concerns,
        folders_inspected: true,
    }
}

/// Whether a folder lies in a working copy: is the copy's root or inside it. Both are
/// components, root first, after the caller resolved their links.
pub fn lies_in<S: PartialEq>(folder: &[S], root: &[S]) -> bool {
    folder.starts_with(root)
}

/// How Git regards a build folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildFolderStanding {
    Tracked,
    Ignored,
    NotIgnored,
}

impl BuildFolderStanding {
    /// The standing from `git ls-files --cached -z -- <name>` (whether it listed anything)
    /// and the exit status of `git check-ignore --quiet -- <name>`. `None` when either
    /// answer is not one: the listing failed, or `check-ignore` did neither 0 nor 1.
    pub fn from_git(listing_status: i32, lists_files: bool, ignore_status: i32) -> Option<Self> {
        if listing_status != 0 || !matches!(ignore_status, 0 | 1) {
            return None;
        }
        Some(if lists_files {
            Self::Tracked
        } else if ignore_status == 0 {
            Self::Ignored
        } else {
            Self::NotIgnored
        })
    }

    pub fn evidence(self) -> &'static str {
        match self {
            Self::Tracked => "Contains Git-tracked files.",
            Self::Ignored => "Ignored by Git; no tracked files.",
            Self::NotIgnored => "Not ignored by Git; no tracked files.",
        }
    }

    fn concern(self) -> &'static str {
        match self {
            Self::Tracked => {
                "This folder contains project files; its name does not make it disposable."
            }
            Self::Ignored => {
                "Ignored files may include unique data. The name alone does not prove they can be rebuilt."
            }
            Self::NotIgnored => {
                "May contain uncommitted work. Inspect it before taking any action."
            }
        }
    }
}

/// What the caller found at a build folder's name inside a working copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildFolderFinding {
    /// A symbolic link: its destination is not measured.
    SymbolicLink,
    /// A folder whose file system could not be shown to be the working copy's.
    OtherFileSystem,
    /// A folder Git lists as a working copy or as the repository itself.
    ListedSeparately(BuildFolderStanding),
    /// A folder that was measured. `tagged` says whether it holds a valid cache tag.
    Measured {
        standing: BuildFolderStanding,
        tagged: bool,
    },
    /// A check that could not be completed.
    Failed(WorktreeScanFailure),
}

/// What the report says about one build folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildFolderReport {
    pub evidence: &'static str,
    pub concern: String,
    /// Whether the folder is to be assessed for cleanup.
    pub assess_cleanup: bool,
}

/// What the report says about a build folder, in a working copy that does or does not allow
/// offering a cleanup (`WorktreeAssessment::may_offer_cleanup`).
pub fn report_build_folder(
    finding: BuildFolderFinding,
    may_offer_cleanup: bool,
) -> BuildFolderReport {
    let (evidence, concern, assess_cleanup) = match finding {
        BuildFolderFinding::SymbolicLink => (
            "Symbolic link; its destination was not scanned.",
            "This path may point outside the working copy.",
            false,
        ),
        BuildFolderFinding::OtherFileSystem => (
            "Could not verify a folder on the same filesystem.",
            "The path may be a mount point. Leave it in place.",
            false,
        ),
        BuildFolderFinding::ListedSeparately(standing) => (
            standing.evidence(),
            "Git lists this folder separately. Leave it in place.",
            false,
        ),
        BuildFolderFinding::Measured { standing, tagged } => {
            let ignored = standing == BuildFolderStanding::Ignored;
            let concern = if ignored && tagged && !may_offer_cleanup {
                "The cache tag marks these files as rebuildable. Resolve the working-copy warnings above and scan again."
            } else {
                standing.concern()
            };
            (standing.evidence(), concern, ignored && may_offer_cleanup)
        }
        BuildFolderFinding::Failed(failure) => {
            ("Could not complete the check.", failure.text(), false)
        }
    };
    BuildFolderReport {
        evidence,
        concern: concern.into(),
        assess_cleanup,
    }
}

/// The order the report lists working copies and build folders in: the largest first, what
/// could not be measured last, and equal sizes by path.
pub fn report_order(left: (Option<i64>, &str), right: (Option<i64>, &str)) -> Ordering {
    if left.0 == right.0 {
        left.1.cmp(right.1)
    } else {
        right.0.cmp(&left.0)
    }
}

/// What a locally recorded remote branch says about a copy's commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteHistory {
    Unknown,
    OnlyOnThisMachine,
    OnARemoteBranch,
}

impl RemoteHistory {
    /// The answer from the output of
    /// `git for-each-ref --count=1 --contains=HEAD --format=%(refname) refs/remotes/`, or
    /// `None` when that command failed.
    pub fn from_git(output: Option<&[u8]>) -> Self {
        match output {
            None => Self::Unknown,
            Some([]) => Self::OnlyOnThisMachine,
            Some(_) => Self::OnARemoteBranch,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Unknown => {
                "Could not check this commit against locally recorded remote branches."
            }
            Self::OnlyOnThisMachine => {
                "No locally recorded remote branch contains this commit. It may exist only on this machine."
            }
            Self::OnARemoteBranch => {
                "At least one locally recorded remote branch contains this commit."
            }
        }
    }
}

/// The project a repository's Git folder belongs to: the folder that holds `.git`, or the
/// Git folder itself when it is not called that (a bare repository). Components, root first.
pub fn project_folder<S: AsRef<str>>(common_directory: &[S]) -> &[S] {
    match common_directory.split_last() {
        Some((last, parent)) if last.as_ref() == ".git" => parent,
        _ => common_directory,
    }
}

/// Whether a row may be a chat in a desktop client that can still be opened: a person's own
/// thread, in a desktop client, not closed.
pub fn is_project_candidate(session: &SessionSnapshot) -> bool {
    session.host_kind() == Some(SessionClientKind::Desktop)
        && !is_closed(session)
        && !matches!(
            session.thread_kind,
            Some(SessionThreadKind::Subagent | SessionThreadKind::Review)
        )
}

/// Whether nothing of the session is left to use a folder.
pub fn is_closed(session: &SessionSnapshot) -> bool {
    matches!(
        session.phase,
        SessionPhase::SessionClosed | SessionPhase::TerminalClosed
    )
}

/// Whether many chats share the process the session runs in, so its folder is read from the
/// chat's own files: a chat in a desktop client or in the server Codex's terminals share.
pub fn shares_its_process(session: &SessionSnapshot) -> bool {
    session.host_kind() == Some(SessionClientKind::Desktop) || session.runs_in_a_shared_server()
}

/// Where an open session's folder is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderSource {
    /// The chat's own files: many chats have one process, so its folder says nothing of one of them.
    Chat,
    /// The session's own agent process.
    Process,
}

/// Where the session's folder is read from, or `None` for a closed one, which uses no folder.
pub fn folder_source(session: &SessionSnapshot) -> Option<FolderSource> {
    if is_closed(session) {
        None
    } else if shares_its_process(session) {
        Some(FolderSource::Chat)
    } else {
        Some(FolderSource::Process)
    }
}

/// The folders the open sessions work in, or `None` when one of them is not known: a cleanup
/// decided without it could take a folder a chat is using. A chat that shares its process has its
/// folder from its own files (`chat_folder`); any other session has its own process's
/// (`process_folder`).
pub fn open_working_folders<T: Ord>(
    sessions: &[SessionSnapshot],
    mut chat_folder: impl FnMut(&SessionSnapshot) -> Option<T>,
    mut process_folder: impl FnMut(&SessionSnapshot) -> Option<T>,
) -> Option<BTreeSet<T>> {
    sessions
        .iter()
        .filter_map(|session| {
            Some(match folder_source(session)? {
                FolderSource::Chat => chat_folder(session),
                FolderSource::Process => process_folder(session),
            })
        })
        .collect()
}

/// The folder a Codex chat works in, from the head of its transcript: the `cwd` of the
/// session record on the first line, when that record is the chat's own. `None` when the first
/// line is not complete, is not that record, names another session, or names a folder the
/// caller does not call absolute or one with a NUL in it.
pub fn codex_working_directory(
    head: &[u8],
    session_label: &str,
    is_absolute: impl Fn(&str) -> bool,
) -> Option<String> {
    let end = head.iter().position(|byte| *byte == b'\n')?;
    let record = foreign_json::object(head.get(..end)?)?;
    if as_str(record.get("type")) != Some("session_meta") {
        return None;
    }
    let meta = as_object(record.get("payload"))?;
    let id = as_str(meta.get("id"))?;
    if label_for_raw_identifier(id) != session_label {
        return None;
    }
    let path = as_str(meta.get("cwd"))?;
    (is_absolute(path) && !path.contains('\0')).then(|| path.to_owned())
}
