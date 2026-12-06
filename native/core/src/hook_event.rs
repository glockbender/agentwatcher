//! Every hook name this app understands, spelled as the agent spells it.
//!
//! One list. What the app asks each agent to send, what it accepts off the socket and what it
//! knows how to read are all written in terms of it, because a name registered but not
//! accepted is refused in the sending process, where hooks are fail-open: nothing errors,
//! nothing is logged, and one kind of fact simply stops reaching the widget.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookEventName {
    SessionStart,
    SessionEnd,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    /// A tool call that failed, and one that was refused. Neither reports `PostToolUse`, so
    /// without these two an activity had no way to end except by succeeding.
    PostToolUseFailure,
    PermissionDenied,
    SubagentStart,
    SubagentStop,
    Stop,
    /// A turn that ended in an API error instead of an answer.
    StopFailure,
    /// A turn a person stopped. Codex reports it; Claude does not.
    Interrupt,
    PermissionRequest,
    PreCompact,
    PostCompact,
    /// An MCP server asks the person something, and the answer it got. Claude only.
    Elicitation,
    ElicitationResult,
}

impl HookEventName {
    pub const ALL: [Self; 17] = [
        Self::SessionStart,
        Self::SessionEnd,
        Self::UserPromptSubmit,
        Self::PreToolUse,
        Self::PostToolUse,
        Self::PostToolUseFailure,
        Self::PermissionDenied,
        Self::SubagentStart,
        Self::SubagentStop,
        Self::Stop,
        Self::StopFailure,
        Self::Interrupt,
        Self::PermissionRequest,
        Self::PreCompact,
        Self::PostCompact,
        Self::Elicitation,
        Self::ElicitationResult,
    ];

    /// The name as the agents write it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::SessionEnd => "SessionEnd",
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::PreToolUse => "PreToolUse",
            Self::PostToolUse => "PostToolUse",
            Self::PostToolUseFailure => "PostToolUseFailure",
            Self::PermissionDenied => "PermissionDenied",
            Self::SubagentStart => "SubagentStart",
            Self::SubagentStop => "SubagentStop",
            Self::Stop => "Stop",
            Self::StopFailure => "StopFailure",
            Self::Interrupt => "Interrupt",
            Self::PermissionRequest => "PermissionRequest",
            Self::PreCompact => "PreCompact",
            Self::PostCompact => "PostCompact",
            Self::Elicitation => "Elicitation",
            Self::ElicitationResult => "ElicitationResult",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.name() == name)
    }
}
