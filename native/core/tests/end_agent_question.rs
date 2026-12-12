//! The words of the question a click puts before it ends an agent, and which process an ending
//! may reach: the cases of Swift's `HeadlessRunRowTests` and `EndAgentDialogTests` that pin them.

use agent_watch_core::end_agent_question::{explanation, heading, may_terminate, short_question};
use agent_watch_core::session_reach::EndAgentReason;

#[test]
fn the_question_names_a_run_and_what_is_kept() {
    assert_eq!(heading(EndAgentReason::HeadlessRun), "Headless run");
    assert_eq!(
        explanation(Some("Nightly check"), EndAgentReason::HeadlessRun),
        "\u{201C}Nightly check\u{201D}: a program started it, and it has no window. End it? Its transcript is kept."
    );
    assert!(explanation(None, EndAgentReason::HeadlessRun).starts_with("This run"));
}

#[test]
fn a_roomy_widget_explains_and_names_the_session() {
    assert!(
        explanation(Some("Документация проекта"), EndAgentReason::ClosedTerminal)
            .contains("\u{201C}Документация проекта\u{201D}")
    );
    assert!(explanation(None, EndAgentReason::ClosedTerminal).starts_with("This session"));
    assert_eq!(heading(EndAgentReason::ClosedTerminal), "Broken session");
}

/// The line of the smallest widget, which Swift builds from the heading.
#[test]
fn the_small_widget_asks_in_one_line() {
    assert_eq!(
        short_question(EndAgentReason::HeadlessRun),
        "Headless run. End it?"
    );
    assert_eq!(
        short_question(EndAgentReason::ClosedTerminal),
        "Broken session. End it?"
    );
}

#[test]
fn nothing_but_one_other_process_is_ever_signalled() {
    assert!(may_terminate(7220, 100));
    assert!(!may_terminate(0, 100));
    assert!(!may_terminate(1, 100));
    assert!(!may_terminate(-7220, 100));
    assert!(!may_terminate(100, 100));
}
