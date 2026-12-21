//! A click on a row. The core decides what it does (`session_reach::click`); this module answers
//! the core's questions about Windows and raises the window.
//!
//! What a click reaches: the console window of the agent's process, found by `console_window` of
//! `native/windows-app` — a classic console's own window, or the Windows Terminal window that
//! draws it, whose tab stays as it was (ADR-0041); for a headless run, the question that ends it,
//! which the widget puts (ADR-0051); and a Claude Desktop chat, through the `claude://` link
//! Claude Code's record of its process gives. A Codex Desktop thread and a closed terminal are not
//! reached: Windows does not tell the first apart as a desktop row, nor say when a console is lost.

use agent_watch_core::session_reach::{
    self, AgentEnding, AgentProcessFacts, ClickHost, FocusOutcome, SessionClick, TabFocusAttempt,
    TabRoute, TerminalState,
};
use std::path::{Path, PathBuf};

use agent_watch_core::agent_folders::default_folder_name;
use agent_watch_core::desktop_session_link::claude_for_record;
use agent_watch_core::widget_card;
use agent_watch_core::wire::{AgentSource, SessionClientKind};
use agent_watch_core::{Moment, SessionSnapshot};
use agent_watch_windows::console_window::console_window;
use agent_watch_windows::project_sessions::record_of_live_process;

use crate::system;

/// The core's host for one click. `mark` marks a row as having lost its terminal in the engine.
pub struct Clicker<M> {
    mark: M,
    /// Where Claude Code keeps its records of live processes: `.claude` in the account's home.
    claude_folders: Vec<PathBuf>,
    /// The event log's lines the click wrote, for the caller.
    pub notes: Vec<String>,
}

impl<M: FnMut(&str) -> Option<SessionSnapshot>> Clicker<M> {
    pub fn new(mark: M, home: Option<&Path>) -> Self {
        Self {
            mark,
            claude_folders: home
                .map(|home| home.join(default_folder_name(AgentSource::Claude)))
                .into_iter()
                .collect(),
            notes: Vec::new(),
        }
    }

    /// Does what the core decides for a click on `session`'s row.
    pub fn click(&mut self, session: &SessionSnapshot) -> SessionClick {
        session_reach::click(session, self)
    }
}

/// What the core's rules ask about a process, answered by Windows: for the question's checks, the
/// card and the menu, which raise nothing.
pub struct Facts;

impl AgentProcessFacts for Facts {
    fn started_at(&mut self, process_id: i32) -> Option<Moment> {
        agent_watch_lookup::start_time(process_id)
    }

    /// Windows has no terminal a process loses while it runs on: a console closes with its
    /// programs. So the answer is that it could not be asked.
    fn terminal_state(&mut self, _process_id: i32) -> Option<TerminalState> {
        None
    }

    fn terminal_device_path(&mut self, _process_id: i32) -> Option<String> {
        None
    }

    fn terminal_process_chain(&mut self, _process_id: i32) -> Vec<i32> {
        Vec::new()
    }
}

impl<M> AgentProcessFacts for Clicker<M> {
    fn started_at(&mut self, process_id: i32) -> Option<Moment> {
        Facts.started_at(process_id)
    }

    fn terminal_state(&mut self, process_id: i32) -> Option<TerminalState> {
        Facts.terminal_state(process_id)
    }

    fn terminal_device_path(&mut self, process_id: i32) -> Option<String> {
        Facts.terminal_device_path(process_id)
    }

    fn terminal_process_chain(&mut self, process_id: i32) -> Vec<i32> {
        Facts.terminal_process_chain(process_id)
    }
}

/// Whether something here can end `session`'s agent: the question a click would put still holds.
pub fn can_end(session: &SessionSnapshot) -> bool {
    session_reach::end_agent_question_holds(Some(session), |session| {
        session_reach::reach(session, &mut Facts, |_| false)
    })
}

/// The card's line about a click on a headless run: that it asks, and the command that does the
/// same by hand. Other rows say nothing yet: where a click leads is not said on Windows.
pub fn card_hint(session: &SessionSnapshot) -> Option<String> {
    if !session.is_headless_run() {
        return None;
    }
    let reach = session_reach::reach(session, &mut Facts, |_| false);
    widget_card::focus_hint(Some(&reach), false, |ending| match ending {
        AgentEnding::Terminate { process_id } => format!("taskkill /F /PID {process_id}"),
        AgentEnding::DiscardOutput { .. } | AgentEnding::HangUp { .. } => String::new(),
    })
}

impl<M: FnMut(&str) -> Option<SessionSnapshot>> ClickHost for Clicker<M> {
    fn mark_terminal_closed(&mut self, session_id: &str) -> Option<SessionSnapshot> {
        (self.mark)(session_id)
    }

    fn focus_host(&mut self, session: &SessionSnapshot) -> FocusOutcome {
        // A desktop client's chat has no console: its link is the way in, and nothing else is
        // raised, since the application alone would show whichever chat it had open.
        if session.host_kind() == Some(SessionClientKind::Desktop) {
            let route = desktop_route(session, &self.claude_folders);
            return session_reach::focus_by_route(
                session,
                Some(route),
                true,
                true,
                |_every_window| false,
                |route| match route {
                    TabRoute::DesktopClient(link) if system::open_address(link) => {
                        TabFocusAttempt::Asked
                    }
                    TabRoute::DesktopClient(_) => {
                        TabFocusAttempt::Missing("Windows did not open the chat's link".to_owned())
                    }
                    _ => TabFocusAttempt::Unaddressable,
                },
            );
        }
        let window = session
            .agent_process_id
            .and_then(|process_id| u32::try_from(process_id).ok())
            .and_then(console_window);
        let route = window.as_ref().map(|found| TabRoute::Window {
            window_id: u64::try_from(found.window.cast_unsigned()).unwrap_or(0),
        });
        session_reach::focus_by_route(
            session,
            route,
            false,
            false,
            |_every_window| {
                window.as_ref().is_some_and(|found| {
                    system::raise_window(found.window, found.window_process_id)
                })
            },
            |_route| TabFocusAttempt::Unaddressable,
        )
    }

    /// No tab on Windows is addressed, so none is known to be gone.
    fn tab_is_gone_with_terminal_kept(&mut self, _session: &SessionSnapshot) -> bool {
        false
    }

    /// Kept for the caller, who writes them into the event log once the app is free again.
    fn note(&mut self, line: String) {
        self.notes.push(line);
    }
}

/// The link a desktop client answers with this chat, as Swift's `claudeDesktopRoute` finds it:
/// Claude Code's record of the chat's process, read now, since it is there only while the process
/// lives and a link to a chat that is gone would open Claude Desktop's start page instead.
///
/// A Codex Desktop thread has none on Windows: its rows are not told apart as desktop rows there
/// (`docs/windows-findings.md`), so this is never asked for one.
fn desktop_route(session: &SessionSnapshot, claude_folders: &[PathBuf]) -> TabRoute {
    let (AgentSource::Claude, Some(process_id)) = (session.source(), session.agent_process_id)
    else {
        return TabRoute::NoTab(TabFocusAttempt::Unaddressable);
    };
    let Some(record) =
        record_of_live_process(claude_folders, process_id, &agent_watch_lookup::start_time)
    else {
        return TabRoute::NoTab(TabFocusAttempt::Missing(format!(
            "Claude Code keeps no record of process {process_id}"
        )));
    };
    // `claude` typed into the app's own terminal pane: Claude Code's session, not the app's chat.
    if !record.is_desktop_session {
        return TabRoute::NoTab(TabFocusAttempt::Unaddressable);
    }
    claude_for_record(&record, session.transcript_label()).map_or_else(
        || {
            TabRoute::NoTab(TabFocusAttempt::Missing(format!(
                "Claude Code's record of process {process_id} names no session of this row's"
            )))
        },
        TabRoute::DesktopClient,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::capture::label_for_raw_identifier;

    const THREAD: &str = "b328413e-5219-4a09-a31d-fa7339d39d6e";

    /// A home of the test's own holding Claude Code's record of this very process, which is
    /// alive and started when the system says: the record is read as a live one.
    struct Home(PathBuf);

    impl Home {
        fn with_record(name: &str, entrypoint: &str) -> Self {
            let home = std::env::temp_dir()
                .join(format!("agent-watch-click-{name}-{}", std::process::id()));
            let sessions = home.join(".claude").join("sessions");
            std::fs::create_dir_all(&sessions).unwrap();
            let own = own_process();
            let started = agent_watch_lookup::start_time(own).unwrap();
            let record = format!(
                r#"{{"pid":{own},"startedAt":{},"entrypoint":"{entrypoint}","sessionId":"{THREAD}","hostSessionId":"local_example"}}"#,
                started.unix_nanoseconds() / 1_000_000
            );
            std::fs::write(sessions.join(format!("{own}.json")), record).unwrap();
            Self(home)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn own_process() -> i32 {
        i32::try_from(std::process::id()).unwrap()
    }

    fn desktop_chat() -> SessionSnapshot {
        let id = SessionSnapshot::id_for(AgentSource::Claude, &label_for_raw_identifier(THREAD));
        let mut session =
            SessionSnapshot::new(&id, AgentSource::Claude, 0, Moment::from_unix_seconds(0));
        session.agent_process_id = Some(own_process());
        session.client_kind = Some(SessionClientKind::Desktop);
        session
    }

    fn route(home: &Home) -> TabRoute {
        desktop_route(&desktop_chat(), &[home.0.join(".claude")])
    }

    #[test]
    fn a_claude_desktop_chat_is_reached_by_the_link_its_record_gives() {
        let home = Home::with_record("desktop", "claude-desktop");
        assert_eq!(
            route(&home),
            TabRoute::DesktopClient("claude://code/continue?session=local_example".to_owned())
        );
    }

    #[test]
    fn claude_typed_into_the_app_s_terminal_pane_has_no_link() {
        let home = Home::with_record("cli", "cli");
        assert_eq!(
            route(&home),
            TabRoute::NoTab(TabFocusAttempt::Unaddressable)
        );
    }

    #[test]
    fn no_record_says_so_and_a_codex_thread_is_not_asked() {
        let empty = std::env::temp_dir().join("agent-watch-click-no-such-home");
        assert!(matches!(
            desktop_route(&desktop_chat(), &[empty]),
            TabRoute::NoTab(TabFocusAttempt::Missing(_))
        ));
        let mut thread = desktop_chat();
        thread = SessionSnapshot::new(thread.id(), AgentSource::Codex, 0, thread.last_observed_at);
        thread.agent_process_id = Some(own_process());
        assert_eq!(
            desktop_route(&thread, &[]),
            TabRoute::NoTab(TabFocusAttempt::Unaddressable)
        );
    }
}
