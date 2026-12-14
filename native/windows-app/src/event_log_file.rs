//! The event log's file: `event-debug.log` in the support folder, which the Diagnostics page's
//! window shows, as Swift's `EventDebugLog` keeps it.
//!
//! What goes into the file and when it is rewritten are the core's (`event_log`); this reads
//! the end of the file at the start and carries out each step the core asks for. A step the disk
//! refuses is told back to the core, which decides when to try again; nothing here retries.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use agent_watch_core::event_log::{DiskStep, EventLog, fits, stored_entries, tail_offset};

use crate::agent_install::replace_file;

/// The file's name in the support folder, as Swift names it.
pub const FILE_NAME: &str = "event-debug.log";

/// The log and the file it is kept in.
pub struct EventLogFile {
    path: PathBuf,
    log: EventLog,
}

impl EventLogFile {
    /// The log as `folder`'s file left it, the folder made when it is missing. `None` when the
    /// folder cannot be made: then the app keeps no log at all, as Swift keeps none without a
    /// file.
    pub fn open(folder: &Path) -> Option<Self> {
        std::fs::create_dir_all(folder).ok()?;
        let path = folder.join(FILE_NAME);
        let (log, rewrite) = EventLog::opened(read_tail(&path));
        let mut file = Self { path, log };
        if let Some(contents) = rewrite {
            let written = replace_file(&file.path, contents.as_bytes()).is_ok();
            file.log.rewritten(written);
        }
        Some(file)
    }

    /// The entries the window shows, oldest first.
    pub fn recent_entries(&self) -> impl Iterator<Item = &str> {
        self.log.recent_entries()
    }

    /// Adds `entry` to the log and to the file, as the core says.
    pub fn append(&mut self, entry: &str) {
        let rewrite = match self.log.append(entry) {
            DiskStep::Nothing => None,
            DiskStep::Append(line) => {
                let appended = append_line(&self.path, &line);
                self.log.appended(appended)
            }
            DiskStep::Rewrite(contents) => Some(contents),
        };
        if let Some(contents) = rewrite {
            let written = replace_file(&self.path, contents.as_bytes()).is_ok();
            self.log.rewritten(written);
        }
    }
}

/// The end of the file at `path`, as the core reads it back. A file that is not there or cannot
/// be read holds nothing.
fn read_tail(path: &Path) -> agent_watch_core::event_log::StoredLog {
    let read = || -> std::io::Result<(Vec<u8>, bool)> {
        let mut file = File::open(path)?;
        let offset = tail_offset(file.metadata()?.len());
        file.seek(SeekFrom::Start(offset))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        Ok((tail, offset > 0))
    };
    read().map_or_else(
        |_| stored_entries(&[], false),
        |(tail, cut)| stored_entries(&tail, cut),
    )
}

/// One line onto the end of an existing file, when it fits under the cap. False otherwise, and
/// for a file somebody deleted: the core then has the whole file written again. The file is
/// opened for each line rather than held, so a rewrite never leaves an append going on to a
/// file that no longer has its name.
fn append_line(path: &Path, line: &str) -> bool {
    let append = || -> std::io::Result<bool> {
        let mut file = OpenOptions::new().append(true).open(path)?;
        if !fits(file.metadata()?.len(), line) {
            return Ok(false);
        }
        file.write_all(line.as_bytes())?;
        Ok(true)
    };
    append().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "agent-watch-event-log-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn entries_reach_the_file_and_come_back_at_the_next_start() {
        let folder = scratch("round");
        let mut file = EventLogFile::open(&folder).unwrap();
        file.append("10:00:00  Listening for local hook events");
        file.append("10:00:01  Claude · abc · sessionStarted");
        let written = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
        assert_eq!(
            written,
            "10:00:00  Listening for local hook events\n10:00:01  Claude · abc · sessionStarted\n"
        );
        let again = EventLogFile::open(&folder).unwrap();
        assert_eq!(
            again.recent_entries().collect::<Vec<_>>(),
            [
                "10:00:00  Listening for local hook events",
                "10:00:01  Claude · abc · sessionStarted"
            ]
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_deleted_file_is_written_again_whole_at_the_next_entry() {
        let folder = scratch("deleted");
        let mut file = EventLogFile::open(&folder).unwrap();
        file.append("10:00:00  one");
        std::fs::remove_file(folder.join(FILE_NAME)).unwrap();
        file.append("10:00:01  two");
        let written = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
        assert_eq!(written, "10:00:00  one\n10:00:01  two\n");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_line_longer_than_an_entry_may_be_is_cut_and_the_file_rewritten() {
        let folder = scratch("long");
        std::fs::create_dir_all(&folder).unwrap();
        let long = "x".repeat(2000);
        std::fs::write(folder.join(FILE_NAME), format!("10:00:00  one\n{long}\n")).unwrap();
        let file = EventLogFile::open(&folder).unwrap();
        let entries: Vec<_> = file.recent_entries().collect();
        assert_eq!(entries.len(), 2);
        assert!(entries[1].len() <= 1024 && entries[1].ends_with('…'));
        let written = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
        assert_eq!(written, format!("10:00:00  one\n{}\n", entries[1]));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
