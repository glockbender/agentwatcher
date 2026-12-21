//! The session memory's file, `sessions-remembered.json` in the support folder: read whole at the
//! start of a launch and replaced whole on each write, so the next launch never reads half of
//! one. What goes into it and when is the core's (`memory_files`, `history_store`), as the Swift
//! app's `SessionHistoryStore` keeps it beside its own files.

use std::path::Path;

use agent_watch_core::memory_files::{SessionMemory, read_session_memory};

/// The file's name in the support folder, as the Swift app names it.
pub const FILE_NAME: &str = "sessions-remembered.json";

/// What the last launch left in `folder`: nothing when there is no file or it does not read, as
/// Swift reads it with `try?` and starts empty.
pub fn read(folder: &Path) -> SessionMemory {
    std::fs::read(folder.join(FILE_NAME)).map_or_else(
        |_| SessionMemory::default(),
        |bytes| read_session_memory(&bytes),
    )
}

/// Replaces the file in `folder` with `bytes`. The caller fails open: a write that does not happen
/// costs one restart an empty widget, and must never cost an event.
///
/// # Errors
///
/// The disk's, when the folder cannot be made or the file not written or renamed.
pub fn write(folder: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::agent_install::replace_file(&folder.join(FILE_NAME), bytes)
}
