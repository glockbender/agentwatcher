//! The words of the Working Copies settings page. What a report holds is `working_copies`; this
//! module only says it. The shell names its own file manager on the folder button. Only macOS
//! offers to move a cache away, so the words of that offer name its Trash.

use crate::byte_count::file_text;
use crate::working_copies::{WorktreeChanges, WorktreeOwner};

pub const REPOSITORY: &str = "Repository";
pub const CHOOSE_FOLDER: &str = "Choose Folder\u{2026}";
pub const SCAN: &str = "Scan Working Copies";
pub const SCANNING: &str = "Scanning\u{2026}";
pub const BY_SIZE: &str = "Working copies by size";
pub const MEASURED: &str = "Known build and cache folders";
pub const MEASURED_NOTE: &str = "Allocated disk space on this volume. Unknown sizes are excluded. Shared blocks can count toward more than one copy.";
pub const SIZE_UNKNOWN: &str = "Size unknown";
pub const OWNER: &str = "Owner";
pub const UNKNOWN: &str = "Unknown";
pub const NO_OWNER_MARKER: &str = "No unambiguous ownership marker.";
pub const LOCAL_WORK: &str = "Local work";
pub const NO_FOLDERS: &str = "No build or cache folders listed.";
pub const COPY_PATH: &str = "Copy Path";

/// A size, or that it is unknown.
pub fn size_text(bytes: Option<i64>) -> String {
    bytes.map_or_else(|| SIZE_UNKNOWN.into(), file_text)
}

/// A copy's title: its branch, or its folder's name when it has none.
pub fn entry_title(branch: Option<&str>, folder_name: &str) -> String {
    branch.unwrap_or(folder_name).to_owned()
}

/// The owner's row: its name, and under it the marker that says so.
pub fn owner_text(owner: Option<WorktreeOwner>) -> (&'static str, String) {
    owner.map_or((UNKNOWN, NO_OWNER_MARKER.into()), |owner| {
        (owner.name(), owner.marker().into())
    })
}

/// What a copy holds that its commit does not, or that this is not known.
pub fn local_work_text(changes: Option<WorktreeChanges>) -> String {
    let Some(changes) = changes else {
        return UNKNOWN.into();
    };
    let facts: Vec<&str> = [
        (changes.has_staged_changes, "staged changes"),
        (changes.has_tracked_edits, "edited tracked files"),
        (changes.has_untracked_files, "untracked files"),
    ]
    .into_iter()
    .filter_map(|(found, fact)| found.then_some(fact))
    .collect();
    if facts.is_empty() {
        "No pending Git changes".into()
    } else {
        facts.join(", ")
    }
}

/// How much the caches the app offers to move away take in one copy.
pub fn eligible_text(bytes: i64) -> String {
    format!("{} in eligible caches", file_text(bytes))
}

/// What the app says about a cache before it moves it to the Trash.
pub fn trash_question(path: &str, bytes: Option<i64>) -> String {
    format!(
        "{path}\n\n{}. The next build may take longer. The space stays in use until you empty the Trash.",
        size_text(bytes)
    )
}
