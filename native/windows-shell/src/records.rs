//! Claude Code's own record of a process, read while its session waits for a person: the one place
//! that says the dialog is gone (ADR-0010). No hook fires when a person answers, and the
//! transcript is silent until the call they allowed has run, so without it the row would ask for
//! an answer already given.
//!
//! The core decides when to read and which readings are news (`record_watch`); this owns the timer
//! and reads the files, as Swift's `SessionRecordWatcher` does around the same rules. With nobody
//! waiting the timer is stopped.

use std::path::PathBuf;

use agent_watch_core::SessionSnapshot;
use agent_watch_core::process::ClaudeSessionStatus;
use agent_watch_core::record_watch::{READ_INTERVAL, RecordWatch, RecordWatchChange};
use agent_watch_core::supervisor_log;
use agent_watch_lookup::start_time;
use agent_watch_windows::project_sessions::status_of_process;
use slint::{Timer, TimerMode};

use crate::{APP, claude_folders, log_event, refresh};

#[derive(Default)]
pub struct Records {
    watch: RecordWatch,
    timer: Timer,
}

impl Records {
    /// The rows as they are now. True when reading has just begun and the records are to be read
    /// at once: the dialog may have been answered before the app was looking.
    pub fn update(&mut self, sessions: &[SessionSnapshot]) -> bool {
        match self.watch.update(sessions) {
            RecordWatchChange::Stop => {
                self.timer.stop();
                false
            }
            RecordWatchChange::Keep => false,
            RecordWatchChange::StartAndReadNow => {
                self.timer.start(TimerMode::Repeated, READ_INTERVAL, read);
                true
            }
        }
    }

    /// The readings that differ from the last one announced for their row.
    fn news(&mut self, claude_folders: &[PathBuf]) -> Vec<(String, ClaudeSessionStatus)> {
        let watched: Vec<(String, i32)> = self
            .watch
            .watched()
            .into_iter()
            .map(|(id, process_id)| (id.to_owned(), process_id))
            .collect();
        watched
            .into_iter()
            .filter_map(|(id, process_id)| {
                let status = status_of_process(claude_folders, process_id, &start_time)?;
                self.watch.reading(&id, status).then_some((id, status))
            })
            .collect()
    }
}

/// Reads every watched record once. The engine takes from them only the end of a wait.
pub fn read() {
    let notes: Vec<String> = APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return Vec::new();
        };
        let folders = claude_folders(app);
        app.records
            .news(&folders)
            .into_iter()
            .filter_map(|(id, status)| app.engine.apply_status(status, &id))
            .map(|row| supervisor_log::dialog_gone_note(&row))
            .collect()
    });
    if notes.is_empty() {
        return;
    }
    for note in &notes {
        log_event(note);
    }
    refresh();
}
