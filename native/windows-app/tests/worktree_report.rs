//! The disk report against real Git in repositories of the test's own: the cases of
//! `WorktreeDiskReportTests` in Swift, its extension in `WorkingCopyInventoryTests.swift` included,
//! that ask Git and the disk, under the same names. A symbolic link there is a junction here: it
//! needs no privilege.
#![cfg(windows)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use agent_watch_core::working_copies::{
    RemoteHistory, WorktreeChanges, WorktreeConcern, WorktreeOwner, WorktreeScanFailure,
};
use agent_watch_windows::disk_usage::plain_canonical;
use agent_watch_windows::git_command::{OUTPUT_LIMIT, git_environment, git_program, run};
use agent_watch_windows::worktree_report::{WorktreeDiskEntry, WorktreeDiskReport, scan};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Fixture {
    root: PathBuf,
    repository: PathBuf,
}

/// The folder goes with the test, and stays to be looked at when the test failed. A junction in
/// it is removed as a link: its target is not entered.
impl Drop for Fixture {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// A repository with one empty commit on `main`, in a folder of its own.
fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchWorktreeTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("repository")).unwrap();
    let root = plain_canonical(&root).unwrap();
    let repository = root.join("repository");
    git(&["init", "--quiet", "-b", "main"], &repository);
    commit(&repository, "Fixture");
    Fixture { root, repository }
}

/// Git for setting up, with no configuration of this machine's and no hook.
fn git(arguments: &[&str], folder: &Path) -> Vec<u8> {
    let mut environment: Vec<(OsString, OsString)> = git_environment(std::env::vars_os());
    environment.push(("GIT_CONFIG_GLOBAL".into(), "NUL".into()));
    environment.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    let mut all = vec!["-c", "core.hooksPath=NUL"];
    all.extend_from_slice(arguments);
    let program = git_program(std::env::var_os("PATH").as_deref()).expect("git on PATH");
    let done = run(
        &program,
        &all,
        folder,
        &environment,
        Duration::from_secs(30),
        OUTPUT_LIMIT,
    )
    .expect("git runs");
    assert_eq!(done.status, 0, "fixture git {arguments:?}");
    done.output
}

fn commit(folder: &Path, message: &str) {
    git(
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            message,
        ],
        folder,
    );
}

fn create_folder(name: &str, parent: &Path, bytes: usize) -> PathBuf {
    let folder = parent.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("data"), vec![65_u8; bytes]).unwrap();
    folder
}

fn junction(link: &Path, target: &Path) {
    let status = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("cmd runs")
        .status;
    assert!(status.success());
}

fn report(folder: &Path) -> WorktreeDiskReport {
    scan(folder, Duration::from_secs(45), None).expect("a report")
}

fn first(folder: &Path) -> WorktreeDiskEntry {
    report(folder)
        .worktrees
        .into_iter()
        .next()
        .expect("a working copy")
}

fn concerns(entry: &WorktreeDiskEntry) -> Vec<String> {
    entry
        .concerns
        .iter()
        .map(|concern| concern.text())
        .collect()
}

fn names(entry: &WorktreeDiskEntry) -> Vec<String> {
    entry
        .folders
        .iter()
        .map(|folder| {
            folder
                .folder
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn only_selected_repository_and_its_linked_copies_are_inspected() {
    let fixture = fixture();
    let linked = fixture.root.join("elsewhere").join("feature with space");
    std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
    git(
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature",
            linked.to_str().unwrap(),
        ],
        &fixture.repository,
    );
    let other = fixture.root.join("unrelated");
    std::fs::create_dir_all(&other).unwrap();
    git(&["init", "--quiet"], &other);
    create_folder(".build", &other, 8192);
    create_folder("target", &linked, 8192);

    let report = report(&fixture.repository);
    let folders: BTreeSet<PathBuf> = report
        .worktrees
        .iter()
        .map(|entry| plain_canonical(&entry.folder).unwrap())
        .collect();
    assert_eq!(
        folders,
        BTreeSet::from([
            fixture.repository.clone(),
            plain_canonical(&linked).unwrap()
        ])
    );
    let entry = report
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("feature"))
        .unwrap();
    assert_eq!(entry.owner, None);
    assert_eq!(names(entry), ["target"]);
    assert!(entry.folders[0].allocated_bytes.unwrap() > 0);
    assert!(
        entry
            .concerns
            .contains(&WorktreeConcern::SessionActivityUnavailable)
    );
}

#[test]
fn size_report_distinguishes_tracked_ignored_and_untracked_folders() {
    let fixture = fixture();
    let repository = &fixture.repository;
    create_folder("build", repository, 8192);
    create_folder("target", repository, 8192);
    create_folder("dist", repository, 8192);
    std::fs::write(repository.join(".gitignore"), "target/\n").unwrap();
    git(&["add", "--", "build/data"], repository);
    let index = repository.join(".git").join("index");
    let before = std::fs::read(&index).unwrap();

    let entry = first(repository);
    assert_eq!(entry.folders.len(), 3);
    let evidence = |name: &str| {
        entry
            .folders
            .iter()
            .find(|folder| folder.folder.ends_with(name))
            .unwrap()
            .evidence
    };
    assert_eq!(evidence("build"), "Contains Git-tracked files.");
    assert_eq!(evidence("target"), "Ignored by Git; no tracked files.");
    assert_eq!(evidence("dist"), "Not ignored by Git; no tracked files.");
    assert_eq!(std::fs::read(&index).unwrap(), before);
    for name in ["build", "target", "dist"] {
        assert!(repository.join(name).join("data").exists());
    }
}

#[test]
fn symlink_build_folder_is_not_measured_and_nested_link_does_not_count_its_destination() {
    let fixture = fixture();
    let outside = create_folder("outside", &fixture.root, 1_000_000);
    junction(&fixture.repository.join("target"), &outside);
    let build = create_folder(".build", &fixture.repository, 8192);
    junction(&build.join("external"), &outside);

    let entry = first(&fixture.repository);
    let link = entry
        .folders
        .iter()
        .find(|folder| folder.folder.ends_with("target"))
        .unwrap();
    assert_eq!(link.allocated_bytes, None);
    assert!(link.evidence.contains("not scanned"));
    let build = entry
        .folders
        .iter()
        .find(|folder| folder.folder.ends_with(".build"))
        .unwrap();
    assert!(build.allocated_bytes.unwrap() < 1_000_000);
}

#[test]
fn remote_history_uses_local_remote_refs_and_recognizes_an_ancestor() {
    let fixture = fixture();
    let repository = &fixture.repository;
    let history = || first(repository).remote_history;
    assert_eq!(history(), Some(RemoteHistory::OnlyOnThisMachine));
    git(
        &["update-ref", "refs/remotes/example/main", "HEAD"],
        repository,
    );
    assert_eq!(history(), Some(RemoteHistory::OnARemoteBranch));
    commit(repository, "Second fixture commit");
    assert_eq!(history(), Some(RemoteHistory::OnlyOnThisMachine));
    git(
        &["update-ref", "refs/remotes/example/main", "HEAD"],
        repository,
    );
    git(&["switch", "--quiet", "--detach", "HEAD^"], repository);
    assert_eq!(history(), Some(RemoteHistory::OnARemoteBranch));
}

#[test]
fn owner_requires_one_regular_marker_and_git_operation_is_explained() {
    let fixture = fixture();
    let admin = fixture.repository.join(".git");
    std::fs::write(admin.join("codex-thread.json"), b"").unwrap();
    std::fs::write(admin.join("MERGE_HEAD"), b"").unwrap();
    let entry = first(&fixture.repository);
    assert_eq!(entry.owner, Some(WorktreeOwner::Codex));
    assert_eq!(
        entry.owner.map(WorktreeOwner::marker),
        Some("codex-thread.json")
    );
    assert!(
        concerns(&entry)
            .iter()
            .any(|text| text.contains("MERGE_HEAD"))
    );
    std::fs::write(admin.join("mothership-worktree"), b"").unwrap();
    let entry = first(&fixture.repository);
    assert_eq!(entry.owner, None);
    assert!(
        concerns(&entry)
            .iter()
            .any(|text| text.contains("Conflicting"))
    );
}

#[test]
fn missing_worktree_and_expired_scan_do_not_look_safe() {
    let fixture = fixture();
    let linked = fixture.root.join("linked");
    git(
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature",
            linked.to_str().unwrap(),
        ],
        &fixture.repository,
    );
    std::fs::rename(&linked, fixture.root.join("moved-feature")).unwrap();
    let report = report(&fixture.repository);
    let missing = report
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("feature"))
        .unwrap();
    assert!(missing.folders.is_empty());
    assert!(
        concerns(missing)
            .iter()
            .any(|text| text.contains("unavailable"))
    );
    assert_eq!(
        scan(&fixture.repository, Duration::ZERO, None),
        Err(WorktreeScanFailure::Timeout)
    );
    assert!(scan(&fixture.root, Duration::from_secs(45), None).is_err());
}

#[test]
fn nested_registration_without_its_git_file_does_not_read_the_parent_as_its_owner() {
    let fixture = fixture();
    let linked = fixture.repository.join("nested-copy");
    git(
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "nested",
            linked.to_str().unwrap(),
        ],
        &fixture.repository,
    );
    create_folder("target", &linked, 8192);
    std::fs::write(
        fixture.repository.join(".git").join("codex-thread.json"),
        b"",
    )
    .unwrap();
    std::fs::rename(linked.join(".git"), fixture.root.join("saved-git-link")).unwrap();

    let report = report(&fixture.repository);
    let entry = report
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("nested"))
        .unwrap();
    assert_eq!(entry.owner, None);
    assert!(entry.folders.is_empty());
    assert!(
        concerns(entry)
            .iter()
            .any(|text| text.contains("no longer belongs"))
    );
}

#[test]
fn nested_copy_sizes_exclude_shared_metadata_and_other_copies_and_sort_largest_first() {
    let fixture = fixture();
    let project = fixture.repository.clone();
    let nested = project.join(".trees").join("small");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    git(
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "inner",
            nested.to_str().unwrap(),
        ],
        &project,
    );
    create_folder("build", &nested, 600_000);
    create_folder("dist", &nested, 800_000);
    let other = create_folder(r"elsewhere\small", &project, 64_000);
    junction(&project.join("linked-copy"), &nested);
    std::fs::write(
        project.join(".git").join("private-fixture"),
        vec![32_u8; 2_000_000],
    )
    .unwrap();

    let report = report(&nested);
    let branches: Vec<_> = report
        .worktrees
        .iter()
        .filter_map(|entry| entry.branch.as_deref())
        .collect();
    assert_eq!(branches, ["inner", "main"]);
    let (inner, outer) = (&report.worktrees[0], &report.worktrees[1]);
    assert!(inner.allocated_bytes.unwrap() > 1_000_000);
    let outer_bytes = outer.allocated_bytes.unwrap();
    assert!((60_000..250_000).contains(&outer_bytes), "{outer_bytes}");
    assert_eq!(names(inner), ["dist", "build"]);
    assert!(other.exists());
}

#[test]
fn changes_distinguish_index_worktree_and_untracked_files_without_changing_index() {
    let fixture = fixture();
    let project = fixture.repository.clone();
    let tracked = project.join("tracked-file");
    std::fs::write(&tracked, [1]).unwrap();
    git(&["add", "tracked-file"], &project);
    commit(&project, "Fixture baseline");
    let changes = || first(&project).changes;
    assert!(changes().unwrap().is_clean());
    std::fs::write(&tracked, [2, 3]).unwrap();
    assert_eq!(
        changes(),
        Some(WorktreeChanges {
            has_staged_changes: false,
            has_tracked_edits: true,
            has_untracked_files: false,
        })
    );
    git(&["add", "tracked-file"], &project);
    // Windows takes no line feed in a file name; a space stands in for it.
    std::fs::write(project.join("untracked file"), [4]).unwrap();
    let index = project.join(".git").join("index");
    let before = std::fs::read(&index).unwrap();
    assert_eq!(
        changes(),
        Some(WorktreeChanges {
            has_staged_changes: true,
            has_tracked_edits: false,
            has_untracked_files: true,
        })
    );
    assert_eq!(std::fs::read(&index).unwrap(), before);
    git(
        &["update-index", "--assume-unchanged", "tracked-file"],
        &project,
    );
    assert_eq!(changes(), None);
}

#[test]
fn staged_removal_of_submodule_is_reported() {
    let fixture = fixture();
    let project = fixture.repository.clone();
    let gitlink = "160000,1111111111111111111111111111111111111111,external";
    git(&["update-index", "--add", "--cacheinfo", gitlink], &project);
    commit(&project, "Track a submodule");
    git(
        &["update-index", "--force-remove", "--", "external"],
        &project,
    );
    assert_eq!(
        first(&project)
            .changes
            .map(|changes| changes.has_staged_changes),
        Some(true)
    );
}

/// The filter would run under a plain status, which the control shows; under the report's it
/// does not.
#[test]
fn status_cannot_launch_a_configured_clean_filter() {
    let fixture = fixture();
    let project = fixture.repository.clone();
    let path = project.join("tracked-file");
    std::fs::write(&path, [1]).unwrap();
    git(&["add", "tracked-file"], &project);
    std::fs::write(
        project.join(".gitattributes"),
        "tracked-file filter=fixture\n",
    )
    .unwrap();
    git(
        &[
            "config",
            "filter.fixture.clean",
            "touch filter-was-run; cat",
        ],
        &project,
    );
    git(&["config", "filter.fixture.required", "true"], &project);
    std::fs::write(&path, [2]).unwrap();
    let marker = project.join("filter-was-run");
    git(&["status", "--porcelain"], &project);
    assert!(marker.exists(), "the control status ran no filter");
    std::fs::remove_file(&marker).unwrap();
    let state = first(&project).changes.unwrap();
    assert!(state.has_tracked_edits);
    assert!(!marker.exists());
}

/// A hook the repository names does not run either. The file is written again with the same
/// bytes a second later: its content is unchanged and its time is not, so a status that may write
/// the index refreshes the entry, writes the index and runs `post-index-change`. A changed
/// content would not do it reliably: Git then writes the index only in the racy second after the
/// last write.
#[test]
fn status_runs_no_hook_of_the_repository() {
    let fixture = fixture();
    let project = fixture.repository.clone();
    let hooks = project.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let marker = project.join("hook-was-run");
    std::fs::write(
        hooks.join("post-index-change"),
        "#!/bin/sh\ntouch \"$(git rev-parse --show-toplevel)/hook-was-run\"\n",
    )
    .unwrap();
    std::fs::write(project.join("tracked-file"), [1]).unwrap();
    git(&["add", "tracked-file"], &project);
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(project.join("tracked-file"), [1]).unwrap();
    // The control: a plain status, which may write the index, runs the hook.
    let program = git_program(std::env::var_os("PATH").as_deref()).expect("git on PATH");
    let plain: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(name, _)| {
            !name
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
        })
        .chain([("GIT_CONFIG_GLOBAL".into(), "NUL".into())])
        .collect();
    let control = run(
        &program,
        &["status", "--porcelain"],
        &project,
        &plain,
        Duration::from_secs(30),
        OUTPUT_LIMIT,
    )
    .expect("git runs");
    assert_eq!(control.status, 0);
    assert!(marker.exists(), "the control status ran no hook");
    std::fs::remove_file(&marker).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(project.join("tracked-file"), [1]).unwrap();
    let state = first(&project).changes.unwrap();
    assert!(state.has_staged_changes && !state.has_tracked_edits);
    assert!(!marker.exists());
}
