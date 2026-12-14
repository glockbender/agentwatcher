//! The Working Copies page's words, as `WorktreeDiskView` says them in Swift.

use agent_watch_core::working_copies::{WorktreeChanges, WorktreeOwner};
use agent_watch_core::working_copies_page::{
    NO_OWNER_MARKER, UNKNOWN, entry_title, local_work_text, owner_text, size_text,
};

#[test]
fn local_work_names_each_kind_of_change_in_swift_order() {
    assert_eq!(local_work_text(None), "Unknown");
    assert_eq!(
        local_work_text(Some(WorktreeChanges::default())),
        "No pending Git changes"
    );
    let all = WorktreeChanges {
        has_staged_changes: true,
        has_tracked_edits: true,
        has_untracked_files: true,
    };
    assert_eq!(
        local_work_text(Some(all)),
        "staged changes, edited tracked files, untracked files"
    );
    let untracked = WorktreeChanges {
        has_untracked_files: true,
        ..WorktreeChanges::default()
    };
    assert_eq!(local_work_text(Some(untracked)), "untracked files");
}

#[test]
fn the_owner_is_named_with_its_marker_or_unknown() {
    assert_eq!(
        owner_text(Some(WorktreeOwner::Codex)),
        ("Codex", "codex-thread.json".to_owned())
    );
    assert_eq!(owner_text(None), (UNKNOWN, NO_OWNER_MARKER.to_owned()));
}

#[test]
fn a_copy_is_titled_by_its_branch_and_sized_in_file_style() {
    assert_eq!(entry_title(Some("feature/x"), "x"), "feature/x");
    assert_eq!(entry_title(None, "detached"), "detached");
    assert_eq!(size_text(None), "Size unknown");
    assert_eq!(size_text(Some(1_234_567)), "1.2 MB");
}
