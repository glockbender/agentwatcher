//! The question about ending an agent, put over the widget's rows, and what an answer does.
//! The rules and words are the core's (`session_reach`, `end_agent_question`); a yes ends the run's
//! process (ADR-0051).

use agent_watch_core::session_reach::{self, AgentEnding, EndAgentReason};
use agent_watch_core::{SessionSnapshot, end_agent_question, supervisor_log};
use agent_watch_windows::run_ending::{RunEnding, end_run};

use crate::{
    APP, App, background, claude_folders_now, click, log_event, refresh, transcript_of_session,
};

/// The question about ending an agent, while it is open over the rows.
pub struct Question {
    /// The session whose agent it asks to end.
    pub session_id: String,
    /// Whether the widget was hidden from the icon's menu when the question showed it: it hides
    /// again when the question closes.
    pub was_hidden: bool,
}

/// Puts the question about ending `session_id`'s agent over the rows, in the core's words.
pub fn ask(app: &mut App, session_id: &str) {
    let Some(session) = app.engine.snapshot(session_id) else {
        return;
    };
    let reason = EndAgentReason::of(session);
    let name = session_reach::end_agent_name(session);
    app.widget
        .set_question_heading(end_agent_question::heading(reason).into());
    app.widget
        .set_question_text(end_agent_question::explanation(name, reason).into());
    app.widget
        .set_question_short(end_agent_question::short_question(reason).into());
    app.widget.set_asking(true);
    let was_hidden = app
        .question
        .as_ref()
        .map_or(app.hidden, |question| question.was_hidden);
    app.question = Some(Question {
        session_id: session_id.to_owned(),
        was_hidden,
    });
    app.hidden = false;
    app.card.hide();
}

/// Closes the question, if one is open, and answers which session it asked about.
pub fn close_question(app: &mut App) -> Option<String> {
    let question = app.question.take()?;
    app.widget.set_asking(false);
    if question.was_hidden {
        app.hidden = true;
    }
    Some(question.session_id)
}

/// A person hid or showed the widget with the question open: it stays as they left it when the
/// question closes.
pub fn keep_widget(app: &mut App) {
    if let Some(question) = &mut app.question {
        question.was_hidden = app.hidden;
    }
}

/// The answer to the question: only the first counts. A yes asks everything again (`end_agent`)
/// and ends the run's process if that still holds (ADR-0051); the row then goes when its session
/// closes, and not before.
pub fn answered(yes: bool) {
    let asked = APP.with(|app| {
        let mut app = app.borrow_mut();
        let app = app.as_mut()?;
        let session_id = close_question(app)?;
        let session = app.engine.snapshot(&session_id).cloned();
        Some((session_id, session))
    });
    let Some((session_id, session)) = asked else {
        return;
    };
    if yes {
        fn mark(_session_id: &str) -> Option<SessionSnapshot> {
            None
        }
        let mut clicker = click::Clicker::new(
            mark as fn(&str) -> Option<SessionSnapshot>,
            claude_folders_now(),
            transcript_of_session,
        );
        let ending = session_reach::end_agent(&session_id, session.as_ref(), &mut clicker);
        for note in &clicker.notes {
            log_event(note);
        }
        let sent = match (ending, &session) {
            (Some(AgentEnding::Terminate { process_id }), Some(session)) => {
                let ended = end_run(process_id, session.last_observed_at) == RunEnding::Ended;
                // Swift's two lines, without its signal: Windows has none to send.
                let outcome = if ended { "ended" } else { "could not end" };
                let name = supervisor_log::label(session);
                log_event(&format!("{name} · {outcome} the run ({process_id})"));
                ended
            }
            // A lost terminal's device and a tab's hang-up have no form on Windows.
            _ => false,
        };
        if sent {
            APP.with(|app| {
                if let Some(app) = app.borrow_mut().as_mut() {
                    app.engine.remove_when_closed(&session_id);
                }
            });
        }
    }
    refresh();
}

/// A row whose agent a person asked to end goes once its session has closed, before the
/// transcript watcher and the clock hear of the rows; the question closes when it no longer holds:
/// its session gone, or its run ended. Answers with the event log's lines.
pub fn settle_the_question(app: &mut App) -> Vec<String> {
    let ended = app.engine.take_rows_ended_as_asked();
    for row in &ended {
        background::unwatch(&app.exits, row.id());
    }
    if let Some(question) = &app.question
        && !app
            .engine
            .snapshot(&question.session_id)
            .is_some_and(click::can_end)
    {
        let _ = close_question(app);
    }
    ended
        .iter()
        .map(supervisor_log::ended_as_asked_note)
        .collect()
}
