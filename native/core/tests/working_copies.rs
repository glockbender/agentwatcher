//! Cases of `WorktreeDiskReportTests` and `ProjectSessionLookupTests` for the part of each rule
//! that does not ask the machine, and cases this side has that pin rules the Swift cases do not
//! tell apart. Paths are Unix spellings: the caller says what is absolute.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use agent_watch_core::capture::label_for_raw_identifier;
use agent_watch_core::working_copies::{
    BuildFolderFinding, BuildFolderStanding, RemoteHistory, WorktreeAssessment, WorktreeChanges,
    WorktreeConcern, WorktreeInspection, WorktreeOwner, WorktreeRecord, WorktreeScanFailure,
    assess_worktree, codex_working_directory, filter_overrides, index_shows_every_path,
    is_cache_tag, is_project_candidate, lies_in, open_working_folders, project_folder,
    report_build_folder, report_order, status_changes, worktree_list,
};
use agent_watch_core::{
    AgentSource, Moment, SessionClientKind, SessionPhase, SessionSnapshot, SessionThreadKind,
};

const THREAD: &str = "0ca8d555-aa73-4569-8fd1-75453225abda";

fn unix(path: &str) -> bool {
    path.starts_with('/')
}

fn list(output: &str) -> Option<Vec<WorktreeRecord>> {
    worktree_list(output.as_bytes(), unix)
}

fn texts(assessment: &WorktreeAssessment) -> Vec<String> {
    assessment
        .concerns
        .iter()
        .map(|concern| concern.text())
        .collect()
}

fn clean() -> WorktreeInspection {
    WorktreeInspection {
        measured: true,
        changes: Some(WorktreeChanges::default()),
        used_by_chat: Some(false),
        ..WorktreeInspection::default()
    }
}

fn copy() -> WorktreeRecord {
    WorktreeRecord {
        path: "/work/copy".into(),
        branch: Some("feature".into()),
        ..WorktreeRecord::default()
    }
}

fn session(source: AgentSource, phase: SessionPhase) -> SessionSnapshot {
    let id = SessionSnapshot::id_for(source, &label_for_raw_identifier(THREAD));
    named(&id, source, phase)
}

fn named(id: &str, source: AgentSource, phase: SessionPhase) -> SessionSnapshot {
    let mut session = SessionSnapshot::new(id, source, 0, Moment::from_unix_seconds(0));
    session.phase = phase;
    session.agent_process_id = Some(357);
    session.client_kind = Some(SessionClientKind::Desktop);
    session
}

fn head(record: &str) -> Vec<u8> {
    format!("{record}\n").into_bytes()
}

fn meta(id: &str, cwd: &str) -> String {
    serde_json::json!({"type": "session_meta", "payload": {"id": id, "cwd": cwd}}).to_string()
}

// MARK: - WorktreeDiskReportTests

#[test]
fn porcelain_preserves_newlines_and_spaces_in_paths_and_lock_reasons() {
    let raw = "/tmp/a\nfolder with space";
    let records = list(&format!(
        "worktree {raw}\0HEAD abc\0branch refs/heads/feature\0locked keep\nit\0\0worktree /tmp/bare\0bare\0\0"
    ))
    .unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].path, raw);
    assert_eq!(records[0].branch.as_deref(), Some("feature"));
    assert!(records[0].locked);
    assert!(records[1].bare);
    assert_eq!(list("worktree /tmp/not-terminated"), None);
    assert_eq!(list("worktree relative\0\0"), None);
}

/// The core's half: Git's tracking and ignore answers become the folder's evidence.
#[test]
fn size_report_distinguishes_tracked_ignored_and_untracked_folders() {
    for (lists_files, ignore_status, evidence) in [
        (true, 1, "Contains Git-tracked files."),
        (false, 0, "Ignored by Git; no tracked files."),
        (false, 1, "Not ignored by Git; no tracked files."),
    ] {
        let standing = BuildFolderStanding::from_git(0, lists_files, ignore_status).unwrap();
        assert_eq!(standing.evidence(), evidence);
        let report = report_build_folder(
            BuildFolderFinding::Measured {
                standing,
                tagged: false,
            },
            true,
        );
        assert_eq!(report.evidence, evidence);
    }
}

/// The core's half: one marker names the owner, two leave it unknown, and an operation in
/// progress is named.
#[test]
fn owner_requires_one_regular_marker_and_git_operation_is_explained() {
    let first = assess_worktree(&copy(), || {
        Ok(WorktreeInspection {
            owner_markers: vec![WorktreeOwner::Codex],
            operations: vec!["MERGE_HEAD".into()],
            ..clean()
        })
    });
    assert_eq!(first.owner, Some(WorktreeOwner::Codex));
    assert_eq!(
        first.owner.map(WorktreeOwner::marker),
        Some("codex-thread.json")
    );
    assert!(texts(&first).iter().any(|text| text.contains("MERGE_HEAD")));

    let second = assess_worktree(&copy(), || {
        Ok(WorktreeInspection {
            owner_markers: vec![WorktreeOwner::Codex, WorktreeOwner::Mothership],
            ..clean()
        })
    });
    assert_eq!(second.owner, None);
    assert!(
        texts(&second)
            .iter()
            .any(|text| text.contains("Conflicting"))
    );
}

/// The core's half: a copy that could not be read lists no folders and says why.
#[test]
fn missing_worktree_and_expired_scan_do_not_look_safe() {
    let missing = assess_worktree(&copy(), || Err(WorktreeScanFailure::Repository));
    assert!(!missing.folders_inspected);
    assert!(!missing.may_offer_cleanup);
    assert!(
        texts(&missing)
            .iter()
            .any(|text| text.contains("unavailable"))
    );
    assert!(WorktreeScanFailure::Timeout.text().contains("time limit"));
}

/// The core's half: a registration that now reads as another repository's has no owner.
#[test]
fn nested_registration_without_its_git_file_does_not_read_the_parent_as_its_owner() {
    let entry = assess_worktree(&copy(), || Err(WorktreeScanFailure::ChangedRepository));
    assert_eq!(entry.owner, None);
    assert!(!entry.folders_inspected);
    assert!(
        texts(&entry)
            .iter()
            .any(|text| text.contains("no longer belongs"))
    );
}

/// The core's half: without knowing which folders the chats use, the report says so.
#[test]
fn only_selected_repository_and_its_linked_copies_are_inspected() {
    let entry = assess_worktree(&copy(), || {
        Ok(WorktreeInspection {
            used_by_chat: None,
            ..clean()
        })
    });
    assert_eq!(entry.owner, None);
    assert!(
        texts(&entry)
            .iter()
            .any(|text| text.contains("Session activity is unavailable"))
    );
}

// MARK: - ProjectSessionLookupTests

/// The core's half: the folder is the chat's own record's, a sub-agent is not a chat, a closed
/// session has no folder, and without the transcript's folder the answer stays open.
#[test]
fn codex_requires_an_active_transcript_and_uses_only_its_own_metadata() {
    let row = session(AgentSource::Codex, SessionPhase::Completed);
    let label = row.transcript_label().to_owned();
    assert_eq!(
        codex_working_directory(&head(&meta(THREAD, "/home/someone")), &label, unix),
        Some("/home/someone".into())
    );
    assert_eq!(
        codex_working_directory(
            &head(&meta("another-thread", "/home/someone")),
            &label,
            unix
        ),
        None
    );

    let names_only = open_working_folders(std::slice::from_ref(&row), |_| None::<String>, |_| None);
    assert_eq!(names_only, None);
    let read = open_working_folders(
        std::slice::from_ref(&row),
        |_| Some("/home/someone"),
        |_| None,
    );
    assert_eq!(read, Some(BTreeSet::from(["/home/someone"])));

    let mut child = row.clone();
    child.thread_kind = Some(SessionThreadKind::Subagent);
    assert!(is_project_candidate(&row));
    assert!(!is_project_candidate(&child));
    assert_eq!(
        open_working_folders(&[child], |_| Some("/home/someone"), |_| None),
        read
    );

    let closed = session(AgentSource::Codex, SessionPhase::SessionClosed);
    assert!(!is_project_candidate(&closed));
    assert_eq!(
        open_working_folders(&[closed], |_| None::<&str>, |_| None),
        Some(BTreeSet::new())
    );
}

/// Only a person's own thread in a desktop client can be opened as a chat: not a review's
/// thread, not a chat in a terminal, not one whose window was closed.
#[test]
fn only_a_persons_open_desktop_thread_is_a_chat_to_open() {
    let row = session(AgentSource::Claude, SessionPhase::Completed);
    assert!(is_project_candidate(&row));
    for kind in [None, Some(SessionThreadKind::User)] {
        let mut own = row.clone();
        own.thread_kind = kind;
        assert!(is_project_candidate(&own), "{kind:?}");
    }
    let mut review = row.clone();
    review.thread_kind = Some(SessionThreadKind::Review);
    assert!(!is_project_candidate(&review));
    let mut terminal = row.clone();
    terminal.client_kind = Some(SessionClientKind::Cli);
    assert!(!is_project_candidate(&terminal));
    let mut window_closed = row;
    window_closed.phase = SessionPhase::TerminalClosed;
    assert!(!is_project_candidate(&window_closed));
}

/// The server's own folder is no thread's.
#[test]
fn a_thread_of_the_shared_server_has_the_folder_its_files_name() {
    let mut thread = session(AgentSource::Codex, SessionPhase::Executing);
    thread.client_kind = Some(SessionClientKind::Cli);
    thread.agent_process_id = None;
    thread.shared_host_process_id = Some(897);
    assert_eq!(
        open_working_folders(&[thread], |_| Some("/work/copy"), |_| Some("/")),
        Some(BTreeSet::from(["/work/copy"]))
    );
}

/// A headless run or a session whose client is not known still has a process and a folder.
#[test]
fn runs_outside_a_terminal_report_their_process_folder() {
    for kind in [Some(SessionClientKind::Headless), None] {
        let mut run = session(AgentSource::Claude, SessionPhase::Executing);
        run.client_kind = kind;
        assert_eq!(
            open_working_folders(&[run.clone()], |_| None, |_| Some("/home/someone")),
            Some(BTreeSet::from(["/home/someone"])),
            "{kind:?}"
        );
        assert_eq!(
            open_working_folders(&[run], |_| Some("/home/someone"), |_| None),
            None,
            "no process, no folder"
        );
    }
}

// MARK: - Cases this side has

/// A list ends with a NUL; every field belongs to a copy; a copy starts once.
#[test]
fn a_list_that_is_not_whole_is_no_list() {
    assert_eq!(list(""), None);
    assert_eq!(list("\0"), None);
    assert_eq!(list("HEAD abc\0\0"), None);
    // A whole copy does not save a list cut short after it or one that starts with a field.
    assert_eq!(list("worktree /a\0\0worktree /b"), None);
    assert_eq!(list("HEAD abc\0worktree /a\0\0"), None);
    assert_eq!(list("worktree /a\0worktree /b\0\0"), None);
    assert_eq!(list("worktree \0\0"), None);
    assert_eq!(worktree_list(b"worktree /a\xff\0\0", unix), None);
    // One NUL after the last field ends the copy as well as two do.
    assert_eq!(list("worktree /a\0HEAD abc\0").unwrap().len(), 1);
}

#[test]
fn each_flag_is_read_with_or_without_its_reason() {
    let records = list(
        "worktree /a\0detached\0locked\0prunable gitdir file points to non-existent location\0\0worktree /b\0prunable\0locked reason\0branch refs/heads/\0\0",
    )
    .unwrap();
    assert_eq!(
        records,
        [
            WorktreeRecord {
                path: "/a".into(),
                branch: None,
                bare: false,
                locked: true,
                prunable: true,
            },
            WorktreeRecord {
                path: "/b".into(),
                branch: Some(String::new()),
                bare: false,
                locked: true,
                prunable: true,
            },
        ]
    );
    // A word that only starts like a flag is not the flag.
    let near = list("worktree /a\0lockedx\0prunablex\0barex\0branch refs/tags/v1\0\0").unwrap();
    assert_eq!(
        near,
        [WorktreeRecord {
            path: "/a".into(),
            ..WorktreeRecord::default()
        }]
    );
}

#[test]
fn status_reads_only_the_two_leading_bytes_of_each_path() {
    assert_eq!(status_changes(b""), Some(WorktreeChanges::default()));
    assert!(status_changes(b"").unwrap().is_clean());
    let staged = status_changes(b"M  a\nb\0").unwrap();
    assert!(staged.has_staged_changes && !staged.has_tracked_edits);
    let edited = status_changes(b" M \xff\0").unwrap();
    assert!(!edited.has_staged_changes && edited.has_tracked_edits);
    let untracked = status_changes(b"?? new\0").unwrap();
    assert_eq!(
        untracked,
        WorktreeChanges {
            has_untracked_files: true,
            ..WorktreeChanges::default()
        }
    );
    assert!(!untracked.is_clean());
    let both = status_changes(b"MD x\0?? y\0").unwrap();
    assert!(both.has_staged_changes && both.has_tracked_edits && both.has_untracked_files);
    assert_eq!(status_changes(b"M\0"), None);
}

#[test]
fn status_is_trusted_only_when_the_index_hides_no_path() {
    assert!(index_shows_every_path(b""));
    assert!(index_shows_every_path(
        b"H 100644 e69de29bb2d1d6434b8b29ae775ad8c2e48c5391 0\tfile\0"
    ));
    for hiding in [
        &b"S 100644 e69de 0\tskip-worktree\0"[..],
        b"h 100644 e69de 0\tassume-unchanged\0",
        b"H 160000 e69de 0\tsubmodule\0",
    ] {
        let listing = [&b"H 100644 e69de 0\tfine\0"[..], hiding].concat();
        assert!(!index_shows_every_path(&listing));
    }
}

#[test]
fn every_filter_is_emptied_and_a_required_one_made_optional() {
    assert_eq!(
        filter_overrides(b"filter.lfs.clean\0filter.lfs.required\0filter.x.process\0"),
        Some(vec![
            "filter.lfs.clean=".into(),
            "filter.lfs.required=false".into(),
            "filter.x.process=".into(),
        ])
    );
    assert_eq!(filter_overrides(b""), Some(vec![]));
    assert_eq!(filter_overrides(b"filter.\xff.clean\0"), None);
}

/// A bare registration has one concern, whatever else Git says of it, and nothing is asked.
#[test]
fn a_bare_registration_is_not_inspected() {
    let bare = WorktreeRecord {
        bare: true,
        locked: true,
        prunable: true,
        ..copy()
    };
    let entry = assess_worktree(&bare, || panic!("a bare registration is inspected"));
    assert_eq!(entry.concerns, [WorktreeConcern::Bare]);
    assert_eq!(entry.branch, None);
    assert!(!entry.folders_inspected);
}

/// The concerns come in one order, whatever order the caller found things in, and only a copy
/// with none may offer a cleanup.
#[test]
fn concerns_come_in_the_order_the_report_shows_them() {
    let record = WorktreeRecord {
        locked: true,
        prunable: true,
        ..copy()
    };
    let entry = assess_worktree(&record, || {
        Ok(WorktreeInspection {
            owner_markers: vec![WorktreeOwner::Mothership, WorktreeOwner::Claude],
            operations: vec!["index.lock".into(), "MERGE_HEAD".into(), "unknown".into()],
            measured: false,
            changes: Some(WorktreeChanges::default()),
            used_by_chat: Some(true),
        })
    });
    assert_eq!(
        entry.concerns,
        [
            WorktreeConcern::Locked,
            WorktreeConcern::Prunable,
            WorktreeConcern::ConflictingOwners,
            WorktreeConcern::GitOperation("MERGE_HEAD"),
            WorktreeConcern::GitOperation("index.lock"),
            WorktreeConcern::NotMeasured,
            // Changes are read only from a measured copy.
            WorktreeConcern::ChangesUnverified,
            WorktreeConcern::UsedByObservedChat,
        ]
    );
    assert!(entry.folders_inspected && !entry.may_offer_cleanup);

    let quiet = assess_worktree(&copy(), || Ok(clean()));
    assert_eq!(quiet.concerns, []);
    assert!(quiet.may_offer_cleanup);
    assert_eq!(quiet.branch.as_deref(), Some("feature"));

    let changed = assess_worktree(&copy(), || {
        Ok(WorktreeInspection {
            changes: Some(WorktreeChanges {
                has_untracked_files: true,
                ..WorktreeChanges::default()
            }),
            ..clean()
        })
    });
    assert_eq!(changed.concerns, [WorktreeConcern::LocalChanges]);
}

/// Claude and Codex retire their own copies; another owner's copy is only named.
#[test]
fn only_an_agent_that_retires_its_copies_keeps_them() {
    for (owner, managed) in [
        (WorktreeOwner::Claude, true),
        (WorktreeOwner::Codex, true),
        (WorktreeOwner::Mothership, false),
    ] {
        let entry = assess_worktree(&copy(), || {
            Ok(WorktreeInspection {
                owner_markers: vec![owner],
                ..clean()
            })
        });
        assert_eq!(entry.owner, Some(owner));
        assert_eq!(
            entry.concerns.contains(&WorktreeConcern::ManagedByAgent),
            managed,
            "{owner:?}"
        );
        assert_eq!(entry.may_offer_cleanup, !managed);
    }
    assert_eq!(
        WorktreeConcern::ManagedByAgent.text(),
        "This app manages the working copy. Use its own controls to retire it."
    );
}

/// Only an ignored folder in a copy with no concern is assessed; a tagged one in a copy with
/// concerns says what holds it.
#[test]
fn a_cache_is_assessed_only_where_nothing_speaks_against_it() {
    let ignored = BuildFolderStanding::Ignored;
    let tagged = BuildFolderFinding::Measured {
        standing: ignored,
        tagged: true,
    };
    let offered = report_build_folder(tagged, true);
    assert!(offered.assess_cleanup);
    assert!(
        offered
            .concern
            .starts_with("Ignored files may include unique data.")
    );
    let held = report_build_folder(tagged, false);
    assert!(!held.assess_cleanup);
    assert!(
        held.concern
            .starts_with("The cache tag marks these files as rebuildable.")
    );
    let untagged = report_build_folder(
        BuildFolderFinding::Measured {
            standing: ignored,
            tagged: false,
        },
        false,
    );
    assert!(
        untagged
            .concern
            .starts_with("Ignored files may include unique data.")
    );
    for standing in [
        BuildFolderStanding::Tracked,
        BuildFolderStanding::NotIgnored,
    ] {
        let report = report_build_folder(
            BuildFolderFinding::Measured {
                standing,
                tagged: true,
            },
            true,
        );
        assert!(!report.assess_cleanup, "{standing:?}");
    }
    let listed = report_build_folder(BuildFolderFinding::ListedSeparately(ignored), true);
    assert_eq!(listed.evidence, ignored.evidence());
    assert_eq!(
        listed.concern,
        "Git lists this folder separately. Leave it in place."
    );
    assert!(!listed.assess_cleanup);
    let failed = report_build_folder(BuildFolderFinding::Failed(WorktreeScanFailure::Size), true);
    assert_eq!(failed.evidence, "Could not complete the check.");
    assert_eq!(failed.concern, WorktreeScanFailure::Size.text());
    for finding in [
        BuildFolderFinding::SymbolicLink,
        BuildFolderFinding::OtherFileSystem,
    ] {
        assert!(!report_build_folder(finding, true).assess_cleanup);
    }
}

#[test]
fn git_answers_that_are_not_answers_leave_the_standing_unknown() {
    assert_eq!(BuildFolderStanding::from_git(128, false, 1), None);
    assert_eq!(BuildFolderStanding::from_git(0, false, 128), None);
    assert_eq!(
        BuildFolderStanding::from_git(0, true, 0),
        Some(BuildFolderStanding::Tracked)
    );
}

#[test]
fn the_largest_comes_first_and_the_unmeasured_last() {
    let mut entries = vec![
        (None, "/c"),
        (Some(10), "/b"),
        (Some(20), "/z"),
        (Some(10), "/a"),
        (None, "/a"),
        (Some(0), "/y"),
    ];
    entries.sort_by(|left, right| report_order(*left, *right));
    assert_eq!(
        entries,
        [
            (Some(20), "/z"),
            (Some(10), "/a"),
            (Some(10), "/b"),
            (Some(0), "/y"),
            (None, "/a"),
            (None, "/c"),
        ]
    );
    assert_eq!(
        report_order((Some(1), "/a"), (Some(1), "/a")),
        Ordering::Equal
    );
}

#[test]
fn a_commit_is_on_a_remote_branch_only_when_git_names_one() {
    assert_eq!(RemoteHistory::from_git(None), RemoteHistory::Unknown);
    assert_eq!(
        RemoteHistory::from_git(Some(b"")),
        RemoteHistory::OnlyOnThisMachine
    );
    assert_eq!(
        RemoteHistory::from_git(Some(b"refs/remotes/origin/main\n")),
        RemoteHistory::OnARemoteBranch
    );
    assert!(
        RemoteHistory::OnlyOnThisMachine
            .text()
            .contains("may exist only on this machine")
    );
    assert!(
        RemoteHistory::OnARemoteBranch
            .text()
            .starts_with("At least one")
    );
}

#[test]
fn a_repository_is_the_folder_that_holds_its_git_folder() {
    assert_eq!(
        project_folder(&["/", "work", "project", ".git"]),
        ["/", "work", "project"]
    );
    assert_eq!(
        project_folder(&["/", "work", "bare.git"]),
        ["/", "work", "bare.git"]
    );
    let empty: [&str; 0] = [];
    assert_eq!(project_folder(&empty), empty);
}

#[test]
fn a_folder_lies_in_a_copy_only_by_whole_components() {
    let root = ["/", "work", "copy"];
    assert!(lies_in(&root, &root));
    assert!(lies_in(&["/", "work", "copy", "src"], &root));
    assert!(!lies_in(&["/", "work", "copy-2"], &root));
    assert!(!lies_in(&["/", "work"], &root));
}

#[test]
fn only_a_cache_directory_tag_marks_a_cache() {
    assert!(is_cache_tag(
        b"Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag."
    ));
    assert!(!is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc5"));
    assert!(!is_cache_tag(
        b" Signature: 8a477f597d28d172789f06886806bc55"
    ));
}

/// Only the first line is the chat's own record, and only a folder the caller calls absolute,
/// with no NUL in it, is a folder.
#[test]
fn a_codex_folder_comes_only_from_the_first_whole_line() {
    let label = label_for_raw_identifier(THREAD);
    let own = meta(THREAD, "/home/someone");
    assert_eq!(codex_working_directory(own.as_bytes(), &label, unix), None);
    let later = format!("{{\"type\":\"event_msg\"}}\n{own}\n");
    assert_eq!(
        codex_working_directory(later.as_bytes(), &label, unix),
        None
    );
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend(head(&own));
    assert_eq!(
        codex_working_directory(&bom, &label, unix),
        Some("/home/someone".into())
    );
    for cwd in ["relative/folder", "/home/some\0one"] {
        assert_eq!(
            codex_working_directory(&head(&meta(THREAD, cwd)), &label, unix),
            None,
            "{cwd:?}"
        );
    }
    let other_type =
        serde_json::json!({"type": "turn_context", "payload": {"id": THREAD, "cwd": "/x"}});
    assert_eq!(
        codex_working_directory(&head(&other_type.to_string()), &label, unix),
        None
    );
}

/// A closed session is passed over without asking for its folder, and a desktop chat is asked
/// of the client even when it is a sub-agent's thread.
#[test]
fn each_open_session_is_asked_once_and_where_its_folder_is() {
    let open = session(AgentSource::Claude, SessionPhase::Executing);
    let mut background = named("claude:other", AgentSource::Claude, SessionPhase::Executing);
    background.client_kind = Some(SessionClientKind::Cli);
    let mut closed = open.clone();
    closed.phase = SessionPhase::TerminalClosed;
    let mut child = open.clone();
    child.thread_kind = Some(SessionThreadKind::Subagent);
    let mut desktop = Vec::new();
    let mut process = Vec::new();
    let folders = open_working_folders(
        &[open, background, closed, child],
        |session| {
            desktop.push(session.id().to_owned());
            Some(format!("desktop {}", desktop.len()))
        },
        |session| {
            process.push(session.id().to_owned());
            Some("process".to_owned())
        },
    );
    assert_eq!(desktop.len(), 2);
    assert_eq!(process, ["claude:other"]);
    assert_eq!(
        folders,
        Some(BTreeSet::from([
            "desktop 1".to_owned(),
            "desktop 2".to_owned(),
            "process".to_owned(),
        ]))
    );
    assert_eq!(
        open_working_folders::<String>(&[], |_| None, |_| None),
        Some(BTreeSet::new())
    );
}
