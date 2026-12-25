//! What the app knows about one session: the row a person sees, as a value.
//!
//! Nothing here decides anything. `reducer` says what an event does to a snapshot; this file
//! says what a snapshot is and which questions it answers about itself.
//!
//! The file a snapshot is kept in between launches is `memory_files`'s, in the form the Swift
//! app writes it. The optional fields below are optional for that file's sake — a missing key
//! has to read as "not said" — and the fields only this crate sets are `pub(crate)` so that the
//! file can put back what it held.

use std::collections::BTreeMap;

use crate::process::DiscoveredAgentProcess;
use crate::spelling::spelled;
use crate::time::Moment;
use crate::wire::{AgentSource, BackgroundWorkKind, SessionClientKind};

spelled! {
    /// Spelled as the Swift app spells it — in the sessions it remembers and on the bridge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum SessionMode {
        Standard = "standard",
        Plan = "plan",
        Unknown = "unknown",
    }
}

spelled! {
    /// Spelled as the Swift app spells it — in a theme file's lamps and states, and in the
    /// sessions it remembers. Ordered as declared, which is Swift's `allCases`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum SessionPhase {
        Idle = "idle",
        Planning = "planning",
        Executing = "executing",
        WaitingForUser = "waitingForUser",
        WaitingForChildren = "waitingForChildren",
        Completed = "completed",
        Failed = "failed",
        /// The turn stopped because the provider reported a usage or rate limit.
        RateLimited = "rateLimited",
        /// The terminal the session ran in was closed and its agent stayed behind, hung on its
        /// way out: nothing can reach it and it will not speak again. Found by the app from the
        /// process itself, never reported by the agent.
        TerminalClosed = "terminalClosed",
        Disconnected = "disconnected",
        SessionClosed = "sessionClosed",
    }
}

impl SessionPhase {
    /// What this phase means to a person, in the four states worth acting on.
    ///
    /// The one place a phase is classified: whether quiet is accounted for, whether age is
    /// worth tracking and which of four cells a count belongs in all read the answer here, so
    /// a new phase is classified once and the compiler says where.
    pub const fn attention(self) -> SessionAttention {
        match self {
            // `Failed` joins `WaitingForUser` because both stop until a person looks. A closed
            // terminal joins them for the same reason: its agent is left running until
            // somebody ends it.
            Self::WaitingForUser | Self::Failed | Self::TerminalClosed => {
                SessionAttention::NeedsPerson
            }
            Self::Planning | Self::Executing | Self::WaitingForChildren => {
                SessionAttention::Working
            }
            Self::Completed => SessionAttention::Done,
            Self::Idle | Self::RateLimited | Self::Disconnected => SessionAttention::Quiet,
            Self::SessionClosed => SessionAttention::Closed,
        }
    }

    /// Whether a session in this phase has had at least one turn — the only way into it.
    ///
    /// Written out rather than read off `attention`: a closed terminal and a lost signal can
    /// happen to a session that never worked, and waiting for a person cannot.
    pub const fn means_the_session_has_worked(self) -> bool {
        match self {
            Self::Planning
            | Self::Executing
            | Self::WaitingForChildren
            | Self::WaitingForUser
            | Self::Completed
            | Self::Failed
            | Self::RateLimited => true,
            Self::Idle | Self::TerminalClosed | Self::Disconnected | Self::SessionClosed => false,
        }
    }

    /// Whether the session says work is under way right now.
    ///
    /// The three that claim work are also the three where quiet means nothing by itself: a
    /// build runs for minutes without a word. The other phases explain their own silence.
    pub const fn claims_work(self) -> bool {
        matches!(self.attention(), SessionAttention::Working)
    }
}

spelled! {
    /// Whether a session wants the person, and if not, why not. Spelled as the Swift app spells
    /// it — in the settings file's lists of states and in the order book's groups.
    ///
    /// Four answers plus an end, deliberately coarser than `SessionPhase`: planning and executing
    /// are a real difference in a row and no difference at all to somebody deciding whether to
    /// look.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum SessionAttention {
        /// Nothing moves here until a person answers, or at least looks.
        NeedsPerson = "needsPerson",
        /// Work is under way, with nothing to do but wait.
        Working = "working",
        /// The turn ended and the work is done.
        Done = "done",
        /// Alive, with nothing to act on.
        Quiet = "quiet",
        /// Over. Counted nowhere — see ADR-0002.
        Closed = "closed",
    }
}

impl SessionAttention {
    /// The states a person is shown, in the order everything that lists them reads them.
    pub const COUNTED: [Self; 4] = [Self::NeedsPerson, Self::Working, Self::Done, Self::Quiet];
}

spelled! {
    /// Spelled as the Swift app spells it — in the sessions it remembers and on the bridge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum UserInputRequestKind {
        Approval = "approval",
        Selection = "selection",
        /// An MCP server's question to the person. What it asks is the server's business and
        /// does not cross the channel.
        Elicitation = "elicitation",
    }
}

/// One question a session is waiting for an answer to.
///
/// A session can have several at once: two subagents each get a permission dialog of their
/// own, and answering one leaves the other on screen. So a session with one unanswered
/// question is still waiting for its person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AwaitedDialog {
    /// Which agent was asked, or `None` for the session's main thread. Also this dialog's
    /// identity: one agent is asked one thing at a time, because it is stopped until it is
    /// answered.
    pub agent_id: Option<String>,
    /// Which call the question is about, where the events named one.
    ///
    /// Without it any finishing tool cleared the wait, and a session blocked on a permission
    /// dialog went back to reading as working the moment an unrelated parallel tool returned.
    pub activity_id: Option<String>,
    /// What is being asked, where the hook said.
    pub kind: Option<UserInputRequestKind>,
}

spelled! {
    /// A kind of work a session is doing, in the order the row's counters draw them and spelled
    /// as the Swift app spells them — in the settings file's list of counters and in the
    /// sessions it remembers.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum ActivityKind {
        Shell = "shell",
        Subagent = "subagent",
        BackgroundTask = "backgroundTask",
        /// The agent is compacting its own context: not a tool call, but it takes real time and
        /// it is the reason the session went quiet.
        Compaction = "compaction",
        /// The agent is consulting a stronger reviewer. The one kind no hook can report; it
        /// reaches the app only through the transcript.
        Advisor = "advisor",
        /// An MCP server is waiting for the person to answer its question. Drawn from the
        /// session's open dialogs rather than from its calls.
        Elicitation = "elicitation",
        Tool = "tool",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionActivity {
    pub id: String,
    pub kind: ActivityKind,
    pub started_at: Moment,
    /// Which agent made this call, when it was not the session's main thread.
    pub parent_id: Option<String>,
    /// Whether this call can still be running once the turn that issued it has ended.
    ///
    /// A subagent and a background shell can. Every other call is finished by the time the
    /// turn ends — which is what lets the end of a turn clear calls whose ending never
    /// arrived at all.
    pub outlives_turn: bool,
    /// Whether the work continues after the tool call that started it reports back.
    ///
    /// A background shell does: the call hands back a handle while the command runs on. Its
    /// true end is not observable through hooks at all, so the start of the next turn is the
    /// bound. Independent of `outlives_turn`, and both are needed: a subagent outlives the
    /// turn and is ended by its own stop, a background shell outlives it and is ended by
    /// nothing but the next turn starting.
    ///
    /// Set on a subagent too, once the transcript says it was launched in the background: the
    /// call that launched it has returned, and stopping the turn does not stop it.
    pub outlives_its_call: bool,
}

impl SessionActivity {
    /// A call of the session's main thread that ends with its turn.
    pub fn new(id: &str, kind: ActivityKind, started_at: Moment) -> Self {
        Self {
            id: id.to_owned(),
            kind,
            started_at,
            parent_id: None,
            outlives_turn: false,
            outlives_its_call: false,
        }
    }

    /// Whether nothing reports the end of this work but the next turn. A subagent outlives its
    /// call as a background shell does, but says itself when it stops.
    pub fn ends_unreported(&self) -> bool {
        self.outlives_its_call && self.kind != ActivityKind::Subagent
    }
}

/// How much of the context window a session is carrying.
///
/// The percentage is optional because the two ways this arrives know different things: a
/// provider that reports a percentage knows its own window size, and a transcript reports
/// token counts and never says what they are a fraction of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionContextTelemetry {
    pub total_input_tokens: i64,
    pub used_percentage: Option<f64>,
}

spelled! {
    /// Whether a row is a person's thread or one an agent started for itself. Codex only.
    /// Spelled as the Swift app spells it in the sessions it remembers.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum SessionThreadKind {
        User = "user",
        Subagent = "subagent",
        Review = "review",
    }
}

spelled! {
    /// Why the app is not sure it still knows what a session is doing. Spelled as the Swift
    /// app spells it in the sessions it remembers.
    ///
    /// A fault never moves a phase. The phase says what the session is doing; the fault says
    /// how much of that is still known rather than remembered.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum MonitoringFault {
        /// Nothing under the agent's transcript root is named after this session.
        TranscriptNotFound = "transcriptNotFound",
        /// The file was found and could not be read.
        TranscriptUnreadable = "transcriptUnreadable",
        /// More had been appended than a live session can produce between two reads, so the
        /// reader skipped to the end instead of parsing it. Whatever was in between is gone.
        TranscriptResynchronized = "transcriptResynchronized",
        /// The session claims to be working, nothing is running under it, and neither source
        /// has said anything for a long time.
        UnexplainedSilence = "unexplainedSilence",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    id: String,
    source: AgentSource,
    /// Where the session belongs in a list, fixed at the moment it first appeared.
    pub arrival_index: i64,
    /// The agent's own name for the session, once it has one. What to show when there is no
    /// name is the widget's decision.
    pub title: Option<String>,
    /// The project the session is working in, as its directory's own name — never the path
    /// that leads to it. See ADR-0001.
    pub project_name: Option<String>,
    pub git_branch: Option<String>,
    pub mode: SessionMode,
    pub phase: SessionPhase,
    /// The row's own summary of `awaited_dialogs`. The two change only together.
    pub(crate) user_input_request_kind: Option<UserInputRequestKind>,
    /// Every question still unanswered, oldest first. `None` and empty say the same thing:
    /// nobody is being waited for.
    pub(crate) awaited_dialogs: Option<Vec<AwaitedDialog>>,
    /// Desktop Codex can keep working after asking a question. Only the question's identity
    /// and the moment it was asked are kept.
    pub(crate) pending_codex_questions: Option<BTreeMap<String, Moment>>,
    /// Questions asked up to here are ignored, even if the transcript brings them late.
    pub(crate) codex_questions_cleared_at: Option<Moment>,
    /// Ordinary messages and questions can share a timestamp; the transcript orders those.
    pub(crate) codex_text_submitted_at: Option<Moment>,
    /// The foreground turn's limit survives a child's dialog temporarily taking the row.
    /// Cleared by foreground resumption, another ending, or loss of the observed state.
    pub rate_limit_reached_at: Option<Moment>,
    /// What the row said when a subagent's dialog took it, if its own turn was already over: the
    /// phase to go back to, since an answer to a child starts no turn. Not remembered over a
    /// restart, as the limit above is not.
    pub(crate) resting_phase: Option<SessionPhase>,
    pub activities: Vec<SessionActivity>,
    pub last_observed_at: Moment,
    pub agent_process_id: Option<i32>,
    /// The process that holds this session among others: the background server that runs the
    /// threads of every terminal. Never beside `agent_process_id`. The session ends with it, and
    /// nothing else may be read from it: it is not this session's to end, and its folder,
    /// arguments and terminal are not this session's (ADR-0069).
    pub shared_host_process_id: Option<i32>,
    pub client_kind: Option<SessionClientKind>,
    pub context_telemetry: Option<SessionContextTelemetry>,
    /// The model the session runs on, as its own agent names it.
    pub model_name: Option<String>,
    /// How hard the model was asked to think, where the agent says so.
    pub reasoning_effort: Option<String>,
    pub thread_kind: Option<SessionThreadKind>,
    pub thread_nickname: Option<String>,
    /// How much of this row is still known rather than remembered. Never affects the phase.
    pub monitoring_fault: Option<MonitoringFault>,
    /// Set once the session has had a turn, and never taken back.
    pub worked_once: Option<bool>,
    /// The labels of the sessions that continue this one, oldest first: a copy of a
    /// conversation runs under a new identifier, and its hooks belong to this row.
    pub continued_by: Option<Vec<String>>,
    /// The labels of copies this row let go: sessions that once continued it and are rows of
    /// their own now.
    pub released_copies: Option<Vec<String>>,
    /// What the session left running when its last turn ended, one entry per task. ADR-0008.
    ///
    /// `None` is not an empty list. Only the end of a turn writes a list here; everything
    /// else puts it back to `None`, which says no turn has ended since. An empty list is the
    /// opposite claim: one ended, and said nothing is running.
    pub background_work: Option<Vec<BackgroundWorkKind>>,
    /// The terminal process a background session is on screen in, when one is.
    pub viewer_process_id: Option<i32>,
    /// Set while this row was built from a live process rather than from anything the session
    /// said. The moment the session speaks for itself the row stops being one.
    pub discovered_process: Option<DiscoveredAgentProcess>,
}

impl SessionSnapshot {
    /// A session nothing is known about yet but that it exists.
    pub fn new(
        id: &str,
        source: AgentSource,
        arrival_index: i64,
        last_observed_at: Moment,
    ) -> Self {
        Self {
            id: id.to_owned(),
            source,
            arrival_index,
            title: None,
            project_name: None,
            git_branch: None,
            mode: SessionMode::Unknown,
            phase: SessionPhase::Idle,
            user_input_request_kind: None,
            awaited_dialogs: None,
            pending_codex_questions: None,
            codex_questions_cleared_at: None,
            codex_text_submitted_at: None,
            rate_limit_reached_at: None,
            resting_phase: None,
            activities: Vec::new(),
            last_observed_at,
            agent_process_id: None,
            shared_host_process_id: None,
            client_kind: None,
            context_telemetry: None,
            model_name: None,
            reasoning_effort: None,
            thread_kind: None,
            thread_nickname: None,
            monitoring_fault: None,
            worked_once: None,
            continued_by: None,
            released_copies: None,
            background_work: None,
            viewer_process_id: None,
            discovered_process: None,
        }
    }

    /// The identifier for a session of one source, and the only place its shape is decided.
    ///
    /// Two sources can hand out the same session label, so the source is part of the key.
    pub fn id_for(source: AgentSource, session_label: &str) -> String {
        format!("{}:{session_label}", source.name())
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn source(&self) -> AgentSource {
        self.source
    }

    /// The session's own label, without the source prefix.
    pub fn session_label(&self) -> &str {
        let prefix_length = self.source.name().len() + 1;
        self.id
            .char_indices()
            .nth(prefix_length)
            .and_then(|(offset, _)| self.id.get(offset..))
            .unwrap_or("")
    }

    /// The label the session's transcript is currently written under: the newest copy's, or
    /// the session's own.
    pub fn transcript_label(&self) -> &str {
        self.continued_by
            .as_deref()
            .and_then(<[String]>::last)
            .map_or_else(|| self.session_label(), String::as_str)
    }

    pub fn attention(&self) -> SessionAttention {
        if self.needs_user_reply() {
            SessionAttention::NeedsPerson
        } else {
            self.phase.attention()
        }
    }

    pub fn needs_user_reply(&self) -> bool {
        self.phase == SessionPhase::WaitingForUser || self.has_open_codex_question()
    }

    /// Whether a question Codex asked in its transcript still waits for its answer.
    pub fn has_open_codex_question(&self) -> bool {
        self.pending_codex_questions
            .as_ref()
            .is_some_and(|questions| !questions.is_empty())
    }

    /// The kind of place a click on the row reaches: the terminal showing a background
    /// session, where there is one, and otherwise the kind of the process itself.
    pub fn host_kind(&self) -> Option<SessionClientKind> {
        if self.client_kind == Some(SessionClientKind::Background)
            && self.viewer_process_id.is_some()
        {
            Some(SessionClientKind::Cli)
        } else {
            self.client_kind
        }
    }

    /// The process a click walks up from to find the session's window: the terminal showing
    /// a background session, where there is one, and otherwise the agent's own. Never the server
    /// that holds the session: what stands above it may be one client of many, and a click on any
    /// thread would open that one's window.
    pub fn host_process_id(&self) -> Option<i32> {
        if self.client_kind == Some(SessionClientKind::Background) {
            self.viewer_process_id.or(self.agent_process_id)
        } else {
            self.agent_process_id
        }
    }

    /// The process the session lives and dies with: its own, or the server that holds it.
    pub fn living_process_id(&self) -> Option<i32> {
        self.agent_process_id.or(self.shared_host_process_id)
    }

    /// A Codex thread that runs in a server apart from the desktop application: its terminal is
    /// only a client of that server.
    pub fn runs_in_a_shared_server(&self) -> bool {
        self.agent_process_id.is_none() && self.shared_host_process_id.is_some()
    }

    /// A run a program started with no window: `claude -p`, an Agent SDK run, `codex exec`.
    pub fn is_headless_run(&self) -> bool {
        self.client_kind == Some(SessionClientKind::Headless)
    }

    /// Whether the session has had a turn since the app first saw it — as far as the app
    /// knows.
    pub fn has_worked(&self) -> bool {
        self.worked_once == Some(true)
    }

    // MARK: - Who is being waited for

    /// What the row says is being asked: the oldest unanswered question's kind.
    pub fn user_input_request_kind(&self) -> Option<UserInputRequestKind> {
        self.user_input_request_kind
    }

    /// The list as it is stored, where `None` and empty are told apart. Read
    /// `unanswered_dialogs` to ask who is being waited for.
    pub fn awaited_dialogs(&self) -> Option<&[AwaitedDialog]> {
        self.awaited_dialogs.as_deref()
    }

    /// The questions still unanswered, oldest first.
    pub fn unanswered_dialogs(&self) -> &[AwaitedDialog] {
        self.awaited_dialogs.as_deref().unwrap_or(&[])
    }

    /// Whether somebody is still being waited for.
    pub fn is_awaiting_answer(&self) -> bool {
        !self.unanswered_dialogs().is_empty()
    }

    /// Lets a dialog take the row, keeping what a finished turn had left it at.
    pub(crate) fn wait_for_user(&mut self) {
        let turn_is_over = match self.phase {
            SessionPhase::WaitingForChildren | SessionPhase::Completed => true,
            // Stopped by the person. An idle row that never worked says nothing of a turn: the
            // app may have come in the middle of one.
            SessionPhase::Idle => self.has_worked(),
            _ => false,
        };
        if turn_is_over {
            self.resting_phase = Some(self.phase);
        }
        self.phase = SessionPhase::WaitingForUser;
    }

    /// Whether this agent has a choice open whose call is known: the one kind of dialog an
    /// agent reports by name before it reports it again without one.
    pub(crate) fn has_open_choice(&self, agent_id: Option<&str>) -> bool {
        self.unanswered_dialogs().iter().any(|dialog| {
            dialog.agent_id.as_deref() == agent_id
                && dialog.kind == Some(UserInputRequestKind::Selection)
                && dialog.activity_id.is_some()
        })
    }

    /// The single place the list and the row's summary of it change together.
    ///
    /// The row names one kind, and it is the oldest unanswered question's. Kept beside the
    /// list rather than derived where a row is drawn, because an answer to one dialog has to
    /// change it: a dismissed approval leaving an unanswered choice behind must not go on
    /// reading "approval needed".
    pub fn set_awaited_dialogs(&mut self, dialogs: Vec<AwaitedDialog>) {
        self.user_input_request_kind = dialogs.first().and_then(|dialog| dialog.kind);
        self.awaited_dialogs = Some(dialogs);
    }

    /// Forgets every dialog at once: nobody is being waited for any more.
    pub fn clear_awaited(&mut self) {
        self.set_awaited_dialogs(Vec::new());
    }

    /// Records a question and leaves the row saying what it is.
    ///
    /// A second question from the same owner replaces the first rather than joining it: an
    /// agent is stopped until it is answered, so it can only be asked one thing at a time,
    /// and a repeat is the same dialog restated.
    pub(crate) fn await_answer(&mut self, dialog: AwaitedDialog) {
        let mut dialogs = self.unanswered_dialogs().to_vec();
        dialogs.retain(|known| known.agent_id != dialog.agent_id);
        dialogs.push(dialog);
        self.set_awaited_dialogs(dialogs);
    }

    /// Forgets every dialog `is_answered` names, and leaves the rest.
    ///
    /// The one way out of a wait, so that no exit can end somebody else's dialog: each rule
    /// says which dialogs it speaks for, and what is left decides the phase.
    pub(crate) fn end_dialogs(&mut self, is_answered: impl Fn(&AwaitedDialog) -> bool) {
        let left = self
            .unanswered_dialogs()
            .iter()
            .filter(|dialog| !is_answered(dialog))
            .cloned()
            .collect();
        self.set_awaited_dialogs(left);
    }

    // MARK: - Questions a desktop Codex session asked and went on working

    pub fn pending_codex_questions(&self) -> Option<&BTreeMap<String, Moment>> {
        self.pending_codex_questions.as_ref()
    }

    /// Replaces the questions the session is known to have open. For whoever reads them out
    /// of the session's transcript; the rules about when one may be tracked are
    /// `can_track_codex_question`'s.
    pub fn set_pending_codex_questions(&mut self, questions: Option<BTreeMap<String, Moment>>) {
        self.pending_codex_questions = questions;
    }

    /// Forgets every question asked up to `moment`, and any that arrives later claiming to
    /// have been. Only a Codex session has such questions.
    pub fn clear_codex_questions(&mut self, moment: Moment) {
        if self.source != AgentSource::Codex {
            return;
        }
        let boundary = self
            .codex_questions_cleared_at
            .map_or(moment, |cleared| cleared.max(moment));
        self.codex_questions_cleared_at = Some(boundary);
        self.remove_codex_questions_through(boundary);
    }

    /// A person wrote something at `moment`, which answers whatever was asked before it.
    pub fn note_codex_text_submitted(&mut self, moment: Moment) {
        if self
            .codex_text_submitted_at
            .is_some_and(|submitted| moment < submitted)
        {
            return;
        }
        self.codex_text_submitted_at = Some(moment);
        self.remove_codex_questions_through(moment);
    }

    /// Whether a question asked at `asked_at` is still one to wait on.
    pub fn can_track_codex_question(&self, asked_at: Moment) -> bool {
        self.codex_questions_cleared_at
            .is_none_or(|cleared| asked_at > cleared)
            && self
                .codex_text_submitted_at
                .is_none_or(|submitted| asked_at >= submitted)
    }

    /// Forgets where the questions were last cleared and when a person last wrote: neither
    /// outlives a restart.
    pub(crate) fn forget_codex_boundaries(&mut self) {
        self.codex_questions_cleared_at = None;
        self.codex_text_submitted_at = None;
    }

    fn remove_codex_questions_through(&mut self, boundary: Moment) {
        if let Some(questions) = &mut self.pending_codex_questions {
            questions.retain(|_, asked_at| *asked_at > boundary);
            if questions.is_empty() {
                self.pending_codex_questions = None;
            }
        }
    }
}

/// The sessions a person is shown: every one, or every one but the headless runs.
///
/// A view of the sessions, not a change to them: a hidden run is still tracked and remembered,
/// so turning the setting on shows the runs going on at that moment (ADR-0021).
pub fn shown<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
    including_headless_runs: bool,
) -> Vec<&'a SessionSnapshot> {
    sessions
        .into_iter()
        .filter(|session| is_shown(session, including_headless_runs))
        .collect()
}

/// Whether a person is shown this session.
pub fn is_shown(session: &SessionSnapshot, including_headless_runs: bool) -> bool {
    including_headless_runs || !session.is_headless_run()
}

/// How many sessions are in each of the four states a person acts on.
///
/// A value, and comparable for one reason: what reads it redraws only when it changes, and
/// sessions move constantly without moving any of these numbers.
///
/// Closed sessions are counted nowhere, so the four numbers need not add up to the list they
/// came from. See ADR-0002.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionAttentionCounts {
    pub needs_person: usize,
    pub working: usize,
    pub done: usize,
    pub quiet: usize,
}

impl SessionAttentionCounts {
    pub const EMPTY: Self = Self {
        needs_person: 0,
        working: 0,
        done: 0,
        quiet: 0,
    };

    pub fn of(sessions: &[SessionSnapshot]) -> Self {
        let mut counts = Self::EMPTY;
        for session in sessions {
            match session.attention() {
                SessionAttention::NeedsPerson => counts.needs_person += 1,
                SessionAttention::Working => counts.working += 1,
                SessionAttention::Done => counts.done += 1,
                SessionAttention::Quiet => counts.quiet += 1,
                SessionAttention::Closed => {}
            }
        }
        counts
    }

    /// The count for one state, for whatever walks `SessionAttention::COUNTED` rather than
    /// naming the four fields.
    pub const fn count_of(self, attention: SessionAttention) -> usize {
        match attention {
            SessionAttention::NeedsPerson => self.needs_person,
            SessionAttention::Working => self.working,
            SessionAttention::Done => self.done,
            SessionAttention::Quiet => self.quiet,
            SessionAttention::Closed => 0,
        }
    }

    /// How many sessions were counted at all — which is not how many there are.
    pub const fn counted(self) -> usize {
        self.needs_person + self.working + self.done + self.quiet
    }
}
