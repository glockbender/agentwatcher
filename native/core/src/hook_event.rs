//! Every hook name this app understands, spelled as the agent spells it.
//!
//! One list. What the app asks each agent to send, what it accepts off the socket and what it
//! knows how to read are all written in terms of it, because a name registered but not
//! accepted is refused in the sending process, where hooks are fail-open: nothing errors,
//! nothing is logged, and one kind of fact simply stops reaching the widget.

use crate::spelling::spelled;

spelled! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum HookEventName {
        SessionStart = "SessionStart",
        SessionEnd = "SessionEnd",
        UserPromptSubmit = "UserPromptSubmit",
        PreToolUse = "PreToolUse",
        PostToolUse = "PostToolUse",
        /// A tool call that failed, and one that was refused. Neither reports `PostToolUse`,
        /// so without these two an activity had no way to end except by succeeding.
        PostToolUseFailure = "PostToolUseFailure",
        PermissionDenied = "PermissionDenied",
        SubagentStart = "SubagentStart",
        SubagentStop = "SubagentStop",
        Stop = "Stop",
        /// A turn that ended in an API error instead of an answer.
        StopFailure = "StopFailure",
        /// A turn a person stopped. Codex reports it; Claude does not.
        Interrupt = "Interrupt",
        PermissionRequest = "PermissionRequest",
        PreCompact = "PreCompact",
        PostCompact = "PostCompact",
        /// An MCP server asks the person something, and the answer it got. Claude only.
        Elicitation = "Elicitation",
        ElicitationResult = "ElicitationResult",
    }
}
