//! Codex Desktop as the host of its threads, as Swift's `agentApplicationTerminated` and
//! `isApplicationRunning` have it: its rows name no process, so the application's own is watched
//! for all of them. Quitting it closes them, and while it runs they are not silent for want of a
//! watch. Claude Desktop needs none of this: each of its chats has a process of its own.

use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::supervisor_log;
use agent_watch_core::wire::{AgentSource, SessionClientKind};
use agent_watch_lookup::exit_watcher::{ExitWatcher, Watch};
use agent_watch_windows::agent_processes::codex_desktop_process;
use slint::Timer;

use crate::{APP, App, log_event, now, refresh};

/// The name the application is watched under, beside the sessions' own watches. No session's
/// identifier holds a control character.
const WATCH: &str = "\u{1}codex desktop";

/// Whether the row is a thread of Codex Desktop.
pub fn holds(row: &SessionSnapshot) -> bool {
    row.source() == AgentSource::Codex && row.client_kind == Some(SessionClientKind::Desktop)
}

/// Whether `watched` is this watch and no session's.
pub fn is_watch(watched: &str) -> bool {
    watched == WATCH
}

pub fn is_watched(exits: &ExitWatcher) -> bool {
    exits.watched_process(WATCH).is_some()
}

/// Watches the application for a thread just heard or restored, unless it is watched already.
/// One that is not found, or cannot be watched, leaves its threads to the half hour of silence.
pub fn watch(app: &App) {
    if is_watched(&app.exits) {
        return;
    }
    if let Some(process_id) = codex_desktop_process()
        && watch_process(&app.exits, process_id) == Watch::Gone
    {
        // Ended between the search and this line; the caller still holds the app.
        Timer::single_shot(std::time::Duration::ZERO, quit);
    }
}

/// Watches `process_id` as the application's.
pub fn watch_process(exits: &ExitWatcher, process_id: i32) -> Watch {
    exits.watch(WATCH, process_id)
}

/// The application ended, and its threads with it.
pub fn quit() {
    let closed = APP.with(|app| {
        app.borrow_mut().as_mut().map_or(0, |app| {
            app.engine
                .mark_desktop_sessions_closed(AgentSource::Codex, now())
                .len()
        })
    });
    if closed > 0 {
        refresh();
        log_event(&supervisor_log::desktop_app_closed_note(
            AgentSource::Codex,
            closed,
        ));
    }
}
