//! The question a click puts before it ends an agent, in the words of Swift's `EndAgentDialog`,
//! and the rule of Swift's `HeadlessRun.mayTerminate` about which process an ending may reach.
//! Where the question stands and how a yes is carried out are each system's own; whether it
//! still holds is `session_reach::end_agent_question_holds`.

use crate::session_reach::EndAgentReason;

/// The question's two buttons.
pub const CANCEL: &str = "Cancel";
pub const END: &str = "End";

/// The question's heading.
pub const fn heading(reason: EndAgentReason) -> &'static str {
    match reason {
        EndAgentReason::ClosedTerminal => "Broken session",
        EndAgentReason::HeadlessRun => "Headless run",
    }
}

/// The question's sentence. Short on purpose, and it names the session, because the question
/// covers the row that was clicked; what is kept is said, because "end" is otherwise read as
/// losing it. `name` is `session_reach::end_agent_name`.
pub fn explanation(name: Option<&str>, reason: EndAgentReason) -> String {
    match reason {
        EndAgentReason::ClosedTerminal => {
            let subject = name.map_or_else(|| "This session".to_owned(), quoted);
            format!(
                "{subject}: its terminal is gone, but the agent still runs. End it? The conversation is kept."
            )
        }
        EndAgentReason::HeadlessRun => {
            let subject = name.map_or_else(|| "This run".to_owned(), quoted);
            format!(
                "{subject}: a program started it, and it has no window. End it? Its transcript is kept."
            )
        }
    }
}

/// The one line a widget too small for the heading and the sentence shows over its buttons.
pub fn short_question(reason: EndAgentReason) -> String {
    format!("{}. End it?", heading(reason))
}

/// Whether an ending may reach this process: never zero, one or a negative number, which `kill`
/// reads as a group or as everything, and never the app itself.
pub const fn may_terminate(process_id: i32, own_process_id: i32) -> bool {
    process_id > 1 && process_id != own_process_id
}

fn quoted(name: &str) -> String {
    format!("\u{201C}{name}\u{201D}")
}
