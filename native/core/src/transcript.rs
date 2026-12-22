//! What a session's own transcript can tell the app.
//!
//! The facts and signals as values. Reading them out of a file is not here: whoever reads the
//! transcript hands these over.

use crate::reducer;
use crate::session::{ActivityKind, AwaitedDialog, SessionThreadKind};
use crate::time::Moment;

/// One thing a transcript says happened, that moves a session's lifecycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptFact {
    /// A tool call reported back — where the successful end of a call comes from, since no
    /// hook for it is registered with either agent.
    ///
    /// Closes an activity under the same rule a hook ending would, which means it does not
    /// close background work: a background shell is answered at once with a handle while the
    /// command runs on. `WorkEnded` is what closes those.
    CallReturned { activity_id: String, at: Moment },
    /// The call failed or was refused, so no background work survives its return.
    CallFailed { activity_id: String, at: Moment },
    /// Work that outlived its own call has actually finished, or was killed.
    WorkEnded { activity_id: String, at: Moment },
    /// A call the transcript is the only witness to has begun.
    ///
    /// The one fact here that opens an activity rather than closing one. Everything else the
    /// widget shows as running was announced by a hook first; an advisor call never is.
    ///
    /// With the kind `Subagent` it opens nothing: it says that the subagent, which its own hook
    /// announces, was launched in the background, so stopping the turn does not stop it.
    CallStarted {
        activity_id: String,
        kind: ActivityKind,
        at: Moment,
    },
    /// A Codex question was delivered to the person.
    CodexQuestionAsked { activity_id: String, at: Moment },
    /// The person answered that exact question.
    CodexQuestionAnswered { activity_id: String, at: Moment },
    /// The person wrote something to a Codex session.
    CodexTextSubmitted { at: Moment },
    /// The turn was interrupted by a person. An interrupted turn delivers no hook at all, so
    /// without this the session goes on claiming it is working.
    TurnInterrupted { at: Moment },
    /// The provider refused the turn for a usage limit. Codex reports it to no hook, and Claude
    /// has one of its own (`StopFailure`).
    TurnRateLimited { at: Moment },
    /// The turn ended with an error of any other kind, reported to no hook either.
    TurnFailed { at: Moment },
}

impl TranscriptFact {
    /// When it happened, by the record's own timestamp wherever the record carried one.
    pub fn at(&self) -> Moment {
        match self {
            Self::CallReturned { at, .. }
            | Self::CallFailed { at, .. }
            | Self::WorkEnded { at, .. }
            | Self::CallStarted { at, .. }
            | Self::CodexQuestionAsked { at, .. }
            | Self::CodexQuestionAnswered { at, .. }
            | Self::CodexTextSubmitted { at }
            | Self::TurnInterrupted { at }
            | Self::TurnRateLimited { at }
            | Self::TurnFailed { at } => *at,
        }
    }

    /// Whether this fact is the end of the call one dialog is about.
    ///
    /// The same rule as a live wait, including its limits: with no call named, any ending
    /// answers a dialog the main thread is waiting on, and none answers a subagent's. The
    /// transcript being read is the parent's, so an ending in it that a subagent's dialog
    /// cannot name belongs to somebody else by definition.
    pub fn ends(&self, dialog: &AwaitedDialog) -> bool {
        match self {
            Self::CallReturned { activity_id, .. }
            | Self::CallFailed { activity_id, .. }
            | Self::WorkEnded { activity_id, .. } => reducer::dialog_ends(dialog, activity_id),
            Self::CallStarted { .. }
            | Self::TurnInterrupted { .. }
            | Self::TurnRateLimited { .. }
            | Self::TurnFailed { .. }
            | Self::CodexQuestionAsked { .. }
            | Self::CodexQuestionAnswered { .. }
            | Self::CodexTextSubmitted { .. } => false,
        }
    }
}

/// What a session says about itself in its own transcript, beyond the facts that move its
/// lifecycle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptSignals {
    /// The model the session is running on. The one signal both agents write.
    pub model_name: Option<String>,
    /// How hard the model was asked to think. Codex states it per turn; Claude has no
    /// equivalent in its transcript.
    pub reasoning_effort: Option<String>,
    /// Input tokens for the latest model request. Only Codex reports the window size.
    pub context_input_tokens: Option<i64>,
    pub context_window_tokens: Option<i64>,
    /// Codex only: the branch is in the file's own opening record. Claude's branch reaches
    /// the app through the hook sender instead.
    pub git_branch: Option<String>,
    pub thread_kind: Option<SessionThreadKind>,
    /// The name Codex gives a subagent thread. Not a title: the thread has one of those too,
    /// and it says what the work is rather than who is doing it.
    pub thread_nickname: Option<String>,
}

impl TranscriptSignals {
    /// Above any real context window and short of a number that would stretch a row past the
    /// width it was measured for. Anything larger is not a count, and a transcript is a file
    /// on disk that anything can write to.
    pub const MAXIMUM_CONTEXT_TOKENS: i64 = 100_000_000;

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A later reading wins field by field, and a field the newer reading is silent about
    /// keeps what it had. One increment carries a turn's model but no token count, the next
    /// the other way round, and neither should blank what the other found.
    #[must_use]
    pub fn merging(&self, newer: &Self) -> Self {
        let mut merged = self.clone();
        merged.merge(newer.clone());
        merged
    }

    /// `merging`, done to this reading: what a reader does line after line.
    pub fn merge(&mut self, newer: Self) {
        self.model_name = newer.model_name.or(self.model_name.take());
        self.reasoning_effort = newer.reasoning_effort.or(self.reasoning_effort.take());
        self.context_input_tokens = newer.context_input_tokens.or(self.context_input_tokens);
        self.context_window_tokens = newer.context_window_tokens.or(self.context_window_tokens);
        self.git_branch = newer.git_branch.or(self.git_branch.take());
        self.thread_kind = newer.thread_kind.or(self.thread_kind);
        self.thread_nickname = newer.thread_nickname.or(self.thread_nickname.take());
    }
}
