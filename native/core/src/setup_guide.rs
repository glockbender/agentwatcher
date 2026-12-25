//! What the guide that connects an agent says: the words around it, and what its steps say about
//! the agent a person chose. Where the guide goes is `tooling_page::ToolingModel`'s; the drawing
//! and the presses are the shell's.

use crate::agent_install::{InstallationState, SetupStep};
use crate::codex_trust::{TRUSTED, TrustOffer};
use crate::settings_pages::IconHome;
use crate::tooling_text::{
    hook_action_title, hook_next_step, setup_connection_text, setup_widget_toggle_text,
};
use crate::wire::AgentSource;

/// The overview's row that opens the guide.
pub const OVERVIEW_TITLE: &str = "Step-by-step setup";
pub const OVERVIEW_BUTTON: &str = "Set Up Again…";
pub const OVERVIEW_FOOTNOTE: &str = "Nothing is removed or reinstalled until you press a button.";

pub const HEADING: &str = "Connect your agents";
pub const TITLE: &str = "One place to see who needs you";
pub const TEXT: &str =
    "Choose an agent, connect it, then see its first signal. You can add the other agent later.";
pub const STEP_TITLES: [&str; 3] = ["1  Choose", "2  Connect", "3  Try it"];
pub const BACK: &str = "Back";
pub const CONTINUE: &str = "Continue →";
pub const FINISH_LATER: &str = "Finish Later";
pub const DONE: &str = "Done";
/// Under every agent on the second step.
pub const HOOKS_EXPLAINED: &str = "Hooks send small local signals when your agent starts work, needs an answer or finishes. This is what makes the widget useful.";
pub const READ_THE_WIDGET: &str = "Read the widget";

/// The button of the widget nothing can report to, which opens the guide, and how it is read out.
pub const CONNECT_AGENT: &str = "Connect Agent →";
pub const CONNECT_AGENT_SPOKEN: &str = "Connect an agent. Open guided setup";

/// Which of `STEP_TITLES` is the current one: an agent heard from leaves the guide on its last.
pub const fn step_index(step: SetupStep) -> usize {
    match step {
        SetupStep::Choose => 0,
        SetupStep::Connect => 1,
        SetupStep::Verify | SetupStep::Ready => 2,
    }
}

/// The button that leaves the guide.
pub const fn finish_title(step: SetupStep) -> &'static str {
    match step {
        SetupStep::Ready => DONE,
        SetupStep::Choose | SetupStep::Connect | SetupStep::Verify => FINISH_LATER,
    }
}

/// The button that chooses an agent.
pub fn choose_title(source: AgentSource) -> String {
    format!("Set Up {}", source.shown_name())
}

/// The second step: connecting the chosen agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connecting {
    pub heading: String,
    /// Where the connection stands.
    pub connection: &'static str,
    /// Which file the button writes.
    pub writes: String,
    /// The button that connects or repairs; `None` when there is nothing to write.
    pub button: Option<String>,
    /// What a person does about a file the app cannot read.
    pub next_step: Option<String>,
}

/// `path` is the file the agent's hooks go into.
pub fn connecting(source: AgentSource, state: &InstallationState, path: &str) -> Connecting {
    Connecting {
        heading: format!("Connect {}", source.shown_name()),
        connection: setup_connection_text(state),
        writes: format!("Writes {path}"),
        button: state
            .wants_installing()
            .then(|| hook_action_title(state))
            .flatten()
            .map(|title| format!("{title} Connection")),
        next_step: if *state == InstallationState::Unreadable {
            hook_next_step(state, source, path, None)
        } else {
            None
        },
    }
}

/// The last step: trying the agent, and what is said once it was heard from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trying {
    pub heading: &'static str,
    /// Whether having Codex trust the hooks is offered here, and whether it can be pressed.
    pub trust_button: Option<bool>,
    pub what_to_do: String,
    pub signal: &'static str,
    /// Said when the hooks are gone or broken by now.
    pub problem: Option<&'static str>,
}

/// `ready`: the agent has been heard from. `trust` is what Codex's default folder offers; Claude
/// Code asks for no trust.
pub fn trying(
    source: AgentSource,
    state: &InstallationState,
    ready: bool,
    trust: TrustOffer,
) -> Trying {
    let trust = match source {
        AgentSource::Claude => TrustOffer::Unavailable,
        AgentSource::Codex => trust,
    };
    Trying {
        heading: if ready {
            "✓ Your agent has reported to Agent Watch"
        } else {
            "Try your first session"
        },
        trust_button: match trust {
            _ if ready => None,
            TrustOffer::Ask => Some(true),
            TrustOffer::Asking => Some(false),
            TrustOffer::Trusted | TrustOffer::Unavailable => None,
        },
        what_to_do: match source {
            AgentSource::Claude => "Open Claude Code. In an existing session, run /reload-plugins, or start a new session. Then send a short request.".to_owned(),
            AgentSource::Codex if trust == TrustOffer::Trusted => {
                format!("{TRUSTED} Then send a short request.")
            }
            AgentSource::Codex => "Open Codex and accept its trust prompts for the new hooks. Then start a session and send a short request. Until you trust the hooks, no signals arrive.".to_owned(),
        },
        signal: if ready {
            "A signal has been received from this agent. Send a new request to confirm your current session in the widget."
        } else {
            "Waiting for a signal… This page updates when an event arrives. You can leave it open while you try the agent."
        },
        problem: match state {
            InstallationState::Installed | InstallationState::Unheard => None,
            _ => Some("The connection needs attention. Go Back to repair it."),
        },
    }
}

/// How to read the widget, beside the last step. `shortcut` only while it works.
pub fn widget_explained(shortcut: Option<&str>, home: IconHome) -> String {
    format!(
        "Working → Needs you → Done\nClick a session to return to it. Hover for details. {}",
        setup_widget_toggle_text(shortcut, home)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_step_writes_only_what_is_missing_or_broken() {
        let at = |state: &InstallationState| connecting(AgentSource::Codex, state, "/h/hooks.json");
        let absent = at(&InstallationState::Absent);
        assert_eq!(absent.button.as_deref(), Some("Install Connection"));
        assert_eq!(absent.writes, "Writes /h/hooks.json");
        assert_eq!(absent.next_step, None);
        assert_eq!(at(&InstallationState::Installed).button, None);
        let unreadable = at(&InstallationState::Unreadable);
        assert_eq!(unreadable.button, None);
        assert!(unreadable.next_step.is_some());
    }

    #[test]
    fn trust_is_offered_only_for_codex_and_only_until_it_is_heard_from() {
        let at = |source, ready, trust| trying(source, &InstallationState::Unheard, ready, trust);
        assert_eq!(
            at(AgentSource::Codex, false, TrustOffer::Ask).trust_button,
            Some(true)
        );
        assert_eq!(
            at(AgentSource::Codex, false, TrustOffer::Asking).trust_button,
            Some(false)
        );
        assert_eq!(
            at(AgentSource::Codex, true, TrustOffer::Ask).trust_button,
            None
        );
        let claude = at(AgentSource::Claude, false, TrustOffer::Ask);
        assert_eq!(claude.trust_button, None);
        assert!(claude.what_to_do.contains("/reload-plugins"));
        let trusted = at(AgentSource::Codex, false, TrustOffer::Trusted);
        assert!(trusted.what_to_do.starts_with(TRUSTED));
        assert_eq!(trusted.problem, None);
        let heard = at(AgentSource::Codex, true, TrustOffer::Trusted);
        assert!(
            heard.what_to_do.starts_with(TRUSTED),
            "an event that arrived does not send the person back to a prompt they answered"
        );
        assert!(
            trying(
                AgentSource::Claude,
                &InstallationState::Absent,
                false,
                TrustOffer::Unavailable
            )
            .problem
            .is_some()
        );
    }
}
