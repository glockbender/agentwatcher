//! A click on a row. The core decides what it does (`session_reach::click`); this module answers
//! the core's questions about Windows and raises the window.
//!
//! What a click reaches so far: the console window of the agent's process, found by
//! `console_window` of `native/windows-app` — a classic console's own window, or the Windows
//! Terminal window that draws it, whose tab stays as it was (ADR-0041) — and, for a headless
//! run, the question that ends it, which the widget puts (ADR-0051). A desktop client's chat and
//! a closed terminal are not reached yet: Windows does not say when a console is lost.

use agent_watch_core::session_reach::{
    self, AgentEnding, AgentProcessFacts, ClickHost, FocusOutcome, SessionClick, TabFocusAttempt,
    TabRoute, TerminalState,
};
use agent_watch_core::widget_card;
use agent_watch_core::{Moment, SessionSnapshot};
use agent_watch_windows::console_window::console_window;

use crate::system;

/// The core's host for one click. `mark` marks a row as having lost its terminal in the engine.
pub struct Clicker<M> {
    mark: M,
}

impl<M: FnMut(&str) -> Option<SessionSnapshot>> Clicker<M> {
    pub fn new(mark: M) -> Self {
        Self { mark }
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

    /// The event log comes with the settings window; until then the line has nowhere to go.
    fn note(&mut self, _line: String) {}
}
