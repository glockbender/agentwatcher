//! The terminal that shows a background session, and the console a click opens when none does.
//!
//! `/bg` leaves the terminal it was typed in showing the session, and Claude Code's records of its
//! processes say which one it is; a session shown nowhere is opened with `claude attach`. The rules
//! are the core's (`background_session`, `session_reach::viewer_worth_asking`), the records and
//! processes `background_sessions`' of `native/windows-app`. Here are when to ask, the watch over
//! the terminal found, and the click, as Swift's `refreshViewer` and `attachInTerminal`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use agent_watch_core::session_reach::{self, FocusOutcome, TabFocusAttempt};
use agent_watch_core::wire::{AgentSource, SessionClientKind};
use agent_watch_core::{EventEnvelope, EventKind, SessionPhase, SessionSnapshot, supervisor_log};
use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};
use agent_watch_windows::agent_programs::{Places, find};
use agent_watch_windows::background_sessions::{
    self, attached_process, job_of_process, open_viewer,
};
use agent_watch_windows::console_window::console_window;

use crate::{APP, App, claude_folders, log_event, refresh, system};

/// Ends the name a viewer is watched under, beside its session's own watch. No session's
/// identifier holds a control character.
const VIEWER: &str = "\u{1}viewer";

fn watch_name(session_id: &str) -> String {
    format!("{session_id}{VIEWER}")
}

/// The session whose viewer this watch was over, or nothing for a session's own watch.
pub fn session_of_viewer(watched: &str) -> Option<&str> {
    watched.strip_suffix(VIEWER)
}

/// Lets go of a row's process and of the terminal showing it.
pub fn unwatch(exits: &ExitWatcher, session_id: &str) {
    exits.unwatch(session_id);
    exits.unwatch(&watch_name(session_id));
}

/// Asks for the row an event has just changed. Not on a start that names no original: the copy's
/// process first runs a two-second session `--resume` leaves behind, and any later hook asks again.
pub fn look_after_event(app: &App, row: &SessionSnapshot, event: &EventEnvelope) {
    if event.kind != EventKind::SessionStarted || event.forked_from_session_id.is_some() {
        look_for_viewer(app, row, false);
    }
}

/// Asks which terminal shows `row`, when that is worth asking, on a thread of its own: every live
/// process is listed. `even_if_known` is for a restored row, whose answer is another launch's.
pub fn look_for_viewer(app: &App, row: &SessionSnapshot, even_if_known: bool) {
    let Some(process_id) = row.agent_process_id else {
        return;
    };
    if !session_reach::viewer_worth_asking(row, even_if_known) {
        return;
    }
    let folders = claude_folders(app);
    let id = row.id().to_owned();
    let other_rows = processes_of_other_rows(app, &id);
    std::thread::spawn(move || {
        let viewer = job_of_process(&folders, process_id)
            .and_then(|job| background_sessions::viewer_of(&job, &other_rows));
        let _ = slint::invoke_from_event_loop(move || viewer_answered(&id, process_id, viewer));
    });
}

/// The processes other rows' sessions run in: none of them is this one's viewer. A row built from
/// a process is no conversation the app knows of, and its terminal may well be the viewer.
fn processes_of_other_rows(app: &App, session_id: &str) -> BTreeSet<i32> {
    app.engine
        .snapshots()
        .values()
        .filter(|row| {
            row.id() != session_id
                && row.phase != SessionPhase::SessionClosed
                && row.discovered_process.is_none()
        })
        .filter_map(|row| row.agent_process_id)
        .collect()
}

/// The answer of `look_for_viewer`, dropped when the row has gone, closed or changed its process
/// meanwhile.
fn viewer_answered(session_id: &str, process_id: i32, viewer: Option<i32>) {
    let note = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let row = app.engine.snapshot(session_id)?;
        if row.agent_process_id != Some(process_id)
            || !session_reach::viewer_worth_asking(row, true)
        {
            return None;
        }
        let known = row.viewer_process_id;
        // Ended between the look and this line: no viewer after all.
        let viewer = viewer
            .filter(|&viewer| app.exits.watch(&watch_name(session_id), viewer) != Watch::Gone);
        if viewer == known {
            return None;
        }
        let row = app.engine.set_viewer(viewer, session_id)?;
        Some(if viewer.is_some() {
            supervisor_log::viewer_found_note(&row)
        } else {
            supervisor_log::viewer_gone_note(&row)
        })
    });
    if let Some(note) = note {
        refresh();
        log_event(&note);
    }
}

/// The terminal showing a background session has closed. The session runs on; a click on its row
/// now opens it again.
pub fn viewer_exited(session_id: &str) {
    let row = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        app.engine.snapshot(session_id)?.viewer_process_id?;
        app.engine.set_viewer(None, session_id)
    });
    if let Some(row) = row {
        refresh();
        log_event(&supervisor_log::viewer_gone_note(&row));
    }
}

/// Shows a background session no terminal shows: the console of a `claude attach` already on it is
/// raised, and otherwise one is opened. Whatever stops that is said in the outcome.
pub fn attach(session: &SessionSnapshot, claude_folders: &[PathBuf]) -> FocusOutcome {
    match attached(session, claude_folders) {
        Ok(()) => FocusOutcome {
            raised: true,
            tab: TabFocusAttempt::Asked,
        },
        Err(reason) => FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Missing(reason),
        },
    }
}

fn attached(session: &SessionSnapshot, claude_folders: &[PathBuf]) -> Result<(), String> {
    let process_id = session
        .agent_process_id
        .ok_or("no agent process to look the job up by")?;
    let job = job_of_process(claude_folders, process_id).ok_or_else(|| {
        format!("Claude Code's record of process {process_id} names no job to attach to")
    })?;
    if let Some(viewer) = attached_process(&job) {
        let raised = u32::try_from(viewer)
            .ok()
            .and_then(console_window)
            .is_some_and(|found| system::raise_window(found.window, found.window_process_id));
        return raised
            .then_some(())
            .ok_or_else(|| "Windows did not raise the window that shows it".to_owned());
    }
    let default_folder = claude_folders
        .first()
        .map_or(Path::new(""), PathBuf::as_path);
    let program = background_sessions::program_of(process_id)
        .or_else(|| {
            let home = default_folder.parent().map(Path::to_owned);
            find(AgentSource::Claude, &Places::of_this_account(home))
        })
        .ok_or("the claude program was not found")?;
    open_viewer(&program, &job, default_folder)
        .map_err(|error| format!("claude attach did not start: {error}"))
}

/// Whether a click on this row is `attach`'s: a background session shown in no terminal.
pub fn is_shown_nowhere(session: &SessionSnapshot) -> bool {
    session.host_kind() == Some(SessionClientKind::Background)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::Moment;

    #[test]
    fn a_viewer_s_watch_names_its_session_and_a_session_s_own_does_not() {
        assert_eq!(
            session_of_viewer(&watch_name("claude:1f")),
            Some("claude:1f")
        );
        assert_eq!(session_of_viewer("claude:1f"), None);
    }

    #[test]
    fn a_click_that_finds_no_record_says_so_and_opens_nothing() {
        let mut session = SessionSnapshot::new(
            "claude:1f",
            AgentSource::Claude,
            0,
            Moment::from_unix_seconds(0),
        );
        session.client_kind = Some(SessionClientKind::Background);
        assert!(is_shown_nowhere(&session));
        let missing = |session: &SessionSnapshot| match attach(session, &[]) {
            FocusOutcome {
                raised: false,
                tab: TabFocusAttempt::Missing(reason),
            } => reason,
            other => panic!("expected a reason, got {other:?}"),
        };
        assert_eq!(missing(&session), "no agent process to look the job up by");
        session.agent_process_id = Some(4);
        assert_eq!(
            missing(&session),
            "Claude Code's record of process 4 names no job to attach to"
        );
        session.viewer_process_id = Some(5);
        assert!(
            !is_shown_nowhere(&session),
            "its terminal is raised instead"
        );
    }
}
