//! Which row an event belongs to, and everything that happens to the rows.
//!
//! `reducer` says what one event does to one session. This is the state around it: the rows
//! there are, which of them an event speaks for, what is kept from a row that leaves, and the
//! rules every way into a row shares — a closed session is terminal (ADR-0002), and the age
//! that drives a row's timer never moves backwards.
//!
//! The engine looks nothing up. Which processes run, what a transcript says, what Claude
//! Code's own record says and what the time is are all handed in.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::event::{EventEnvelope, EventKind};
use crate::freshness;
use crate::history::{self, RememberedWait, RememberedWaitEvidence};
use crate::process::{
    ClaudeSessionState, ClaudeSessionStatus, DiscoveredAgentProcess, DiscoveredProcessChange,
};
use crate::reducer::{SessionEvent, reduce};
use crate::session::{
    ActivityKind, AwaitedDialog, MonitoringFault, SessionActivity, SessionContextTelemetry,
    SessionPhase, SessionSnapshot, UserInputRequestKind,
};
use crate::silence;
use crate::time::Moment;
use crate::transcript::{TranscriptFact, TranscriptSignals};
use crate::usage::{AgentUsageLimits, UsageWindow};
use crate::wire::{AgentSource, SessionClientKind, SessionDescription};

/// The call an event is taken to be about when it names none.
const UNKNOWN_ACTIVITY_ID: &str = "unknown-activity";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventIngestionError {
    UnsupportedSchemaVersion(i64),
}

/// What applying an event decided about which row it belonged to, when it decided anything
/// out of the ordinary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestNote {
    /// The event's session turned out to be a copy of the row's session and joined the row —
    /// with its own row folded in when it had one.
    Continued { folded_own_row: bool },
    /// The row's own session, or a copy of it, took a turn or a call of its own beside copies
    /// that had joined after it: two live sessions, so those copies were let go and are rows
    /// of their own from here. `row_was_closed` when the newest copy had already ended and
    /// closed the row — then this is a session coming back, not two running.
    Released {
        copies: Vec<String>,
        row_was_closed: bool,
    },
}

/// Why an event was given no row at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Withholding {
    /// A background session has said it exists and nothing more. The row waits for the
    /// session to do something (ADR-0005).
    AnnouncedItself,
    /// And then it ended without ever doing it. The row it never had must not arrive as a
    /// tombstone instead.
    EndedWithoutWorking,
    /// The end of a session whose row a person took away. It does not bring the row back as
    /// a closed one to be dismissed again.
    EndedAfterItsRowWasDismissed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DepartureReason {
    /// A row the app had built from a live process, now spoken for by the session that runs
    /// on it. Its place in the list is kept.
    ClaimedByItsOwnSession,
    /// A closed row whose process now runs this session — the two-second session a resume
    /// leaves behind.
    ItsProcessNowRunsAnother,
    /// A copy's own row, folded into the row of the session it continues.
    FoldedIntoTheRowItContinues,
}

/// A row that left the widget as an event landed, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Departure {
    pub row: SessionSnapshot,
    pub reason: DepartureReason,
}

/// Everything one event did to the widget's rows.
///
/// The answer `SessionStateEngine::receive` hands back, and the whole of it. Read in place of
/// asking the engine again — a second question about an event already applied is answered by
/// an engine that has moved on.
#[derive(Debug, Clone, PartialEq)]
pub struct RowChange {
    /// The row the event landed on, or `None` when it took none — see `withheld`.
    pub row: Option<SessionSnapshot>,
    /// Set when the event was given no row, and why.
    pub withheld: Option<Withholding>,
    /// Rows that left as this one landed. The caller drops whatever it holds on each — a
    /// watcher on the process, say — and says out loud only what is news.
    pub rows_that_left: Vec<Departure>,
    /// What the engine decided about copies of this session, when it decided anything.
    pub note: Option<IngestNote>,
}

impl RowChange {
    /// The rows that left for one reason, which is how a caller names what it is looking at.
    pub fn rows_that_left_for(&self, reason: DepartureReason) -> Vec<&SessionSnapshot> {
        self.rows_that_left
            .iter()
            .filter(|departure| departure.reason == reason)
            .map(|departure| &departure.row)
            .collect()
    }
}

/// What a call did, as `SessionStateEngine::keep_open_dialog` weighs it.
#[derive(Clone, Copy)]
enum CallMark<'a> {
    Started { at: Moment },
    Ended { id: &'a str },
}

/// What the end of its agent's process did to a row (`SessionStateEngine::agent_process_ended`).
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEnd {
    Closed(SessionSnapshot),
    /// The row is gone: it was built from the process and nothing was ever heard from it.
    Withdrawn(SessionSnapshot),
}

#[derive(Debug, Clone, Default)]
pub struct SessionStateEngine {
    snapshots: BTreeMap<String, SessionSnapshot>,
    usage_limits: BTreeMap<AgentSource, AgentUsageLimits>,
    /// Only ever moves forward. A removed session's index is deliberately left unused, so a
    /// session that appears later joins at the end of the list instead of taking the place of
    /// the one that left.
    next_arrival_index: i64,
    /// The place a row built from a process leaves behind for the session that turned out to
    /// own it. See `claim_discovered_row`.
    ///
    /// It cannot grow: `reconcile_discovered_processes` never builds a row for a process some
    /// session already claims, so the only way to reserve a place is for a session that does
    /// not exist yet — and the next event for that process spends it.
    arrival_index_left_by_process: BTreeMap<i32, i64>,
    /// Waits restored sessions were remembered in, held back until each session's own file
    /// can say whether they still hold. See `restore` and `confirm_remembered_wait`.
    remembered_waits: BTreeMap<String, RememberedWait>,
    /// Background sessions that have announced themselves and nothing more. See
    /// `withholding`.
    ///
    /// Nothing sweeps it, and nothing needs to: an entry is one row identifier, it is spent by
    /// the session's next event, and a session killed without one leaves a single string
    /// behind. A timer to collect that would be polling for nothing.
    withheld_background_starts: BTreeSet<String>,
    /// Rows a person took off the widget, for this launch. The next scan for live agents
    /// would put such a row straight back, and the session's last hook often lands after it
    /// went; neither makes a row again.
    dismissed_row_ids: BTreeSet<String>,
    /// Rows whose agent a person asked to end. Each goes when its session closes, not at the
    /// answer: taken away then, a row whose agent survived the ending would hide the very
    /// process it was there to show.
    rows_leaving_on_close: BTreeSet<String>,
    /// What applying the last event decided about which row it belonged to. Reported on
    /// `RowChange` rather than read off the engine afterwards.
    last_ingest_note: Option<IngestNote>,
    /// Set by `fold_continued_row`, which runs before the `apply` it belongs to.
    note_for_next_ingest: Option<IngestNote>,
    /// Subagents the transcript named as launched in the background before their own start was
    /// heard. Spent by that start; one whose record is read after its end stays, a single string,
    /// as `withheld_background_starts` does.
    background_subagents: BTreeSet<String>,
    /// How old a row was before its subagents were heard, while nobody else has been since. See
    /// `heard_apart_from_subagents`.
    heard_from_subagents: BTreeMap<String, SubagentsHeard>,
    /// What is known of the dialog a row waits on beyond the row, while it waits. See
    /// `keep_open_dialog`.
    dialogs_on_screen: BTreeMap<String, DialogOnScreen>,
}

/// The newest dialog of a row, as `keep_open_dialog` weighs it.
#[derive(Debug, Clone, Copy)]
struct DialogOnScreen {
    asked_at: Moment,
    /// Since when Claude Code's own record has said that it waits, once it was read saying so.
    waiting_since: Option<Moment>,
}

impl DialogOnScreen {
    /// Whether what came at `at` came with the question, too soon to follow from an answer.
    fn is_together_with(&self, at: Moment) -> bool {
        at.elapsed_since(self.asked_at)
            .is_some_and(|since| since < SessionStateEngine::CALLS_SENT_TOGETHER)
    }
}

/// A row's age before and after its subagents spoke.
#[derive(Debug, Clone, Copy)]
struct SubagentsHeard {
    before: Moment,
    after: Moment,
}

impl SessionStateEngine {
    /// How long after a closed row's last word a session starting on its process number is
    /// still that row's resume. A second or two in practice; a minute leaves room for a slow
    /// machine without reaching a row that was closed on purpose earlier in the day.
    pub const RESUME_HANDOVER_WINDOW: Duration = Duration::from_secs(60);

    /// How long after a question the asked agent's next call is still one it sent together with
    /// the call it asks about, rather than a sign of the answer. Such a call came 15 ms after.
    /// Measured on Claude Code 2.1.354. By the end of it the record was read twice.
    const CALLS_SENT_TOGETHER: Duration = Duration::from_secs(1);

    pub fn new() -> Self {
        Self::default()
    }

    /// Every row, by its identifier.
    pub fn snapshots(&self) -> &BTreeMap<String, SessionSnapshot> {
        &self.snapshots
    }

    pub fn snapshot(&self, id: &str) -> Option<&SessionSnapshot> {
        self.snapshots.get(id)
    }

    /// What one account is known to have spent.
    pub fn usage_limits(&self, source: AgentSource) -> Option<&AgentUsageLimits> {
        self.usage_limits.get(&source)
    }

    // MARK: - One event

    /// One event, and everything it did to the widget's rows.
    ///
    /// The only way in for an event (ADR-0004). Applying one is five steps that have to run
    /// in this order: whether the event gets a row at all, a row the app had built from a
    /// process being handed over to the session that owns it, a closed row whose process now
    /// runs this session being retired, a copy's own row being folded into the row it
    /// continues, and only then the event itself.
    ///
    /// What the caller still owns is what this engine cannot know: the watcher on each row
    /// that left, and what is worth saying out loud. Both are reported here rather than
    /// worked out again from the rows before and after.
    ///
    /// # Errors
    ///
    /// An event of a schema version this engine does not read is refused whole.
    pub fn receive(&mut self, event: &EventEnvelope) -> Result<RowChange, EventIngestionError> {
        if event.schema_version != EventEnvelope::CURRENT_SCHEMA_VERSION {
            return Err(EventIngestionError::UnsupportedSchemaVersion(
                event.schema_version,
            ));
        }

        if let Some(withheld) = self.withholding(event) {
            return Ok(RowChange {
                row: None,
                withheld: Some(withheld),
                rows_that_left: Vec::new(),
                note: None,
            });
        }

        let mut left = Vec::new();
        // Before the session is created, so it can take the place of the row the app had
        // built from its process.
        if let Some(claimed) = self.claim_discovered_row(event) {
            left.push(Departure {
                row: claimed,
                reason: DepartureReason::ClaimedByItsOwnSession,
            });
        }
        // Before it too: the row this retires is a closed session whose process now runs
        // this one.
        for retired in self.retire_sessions_superseded(event) {
            left.push(Departure {
                row: retired,
                reason: DepartureReason::ItsProcessNowRunsAnother,
            });
        }
        // Before it too: a copy that already has a row of its own folds into the original's
        // row here.
        if let Some(folded) = self.fold_continued_row(event) {
            left.push(Departure {
                row: folded,
                reason: DepartureReason::FoldedIntoTheRowItContinues,
            });
        }

        let row = self.apply(event);
        Ok(RowChange {
            row: Some(row),
            withheld: None,
            rows_that_left: left,
            note: self.last_ingest_note.clone(),
        })
    }

    /// Whether this event belongs to a background session that has no row yet — and gets
    /// none from this event (ADR-0005).
    ///
    /// A background session starts before it is anybody's conversation. Measured on Claude
    /// Code 2.1.270: the agents view always holds one live background session and refills it
    /// from a pre-warmed process the instant the current one settles — `~/.claude/daemon.log`
    /// shows `bg settled … (done)` and, eight milliseconds later, `bg claimed-spare <new id>
    /// (spare)`. Every one of those sends `SessionStart` and, seconds later, `SessionEnd`,
    /// and every one of them was a row: three empty rows in fifteen seconds for one `/stop`.
    /// So the row waits for the session to do something. Any event but a start or an end is enough, because a session that works is
    /// a conversation whatever started it.
    ///
    /// Only a session with no row of its own is held. A copy continuing a row, a job the file
    /// remembers, a session already on the widget — all speak for rows that exist.
    ///
    /// The first step of `receive`, and private for a reason worth stating: it spends what it
    /// reads. Asking twice about one event gives two different answers.
    fn withholding(&mut self, event: &EventEnvelope) -> Option<Withholding> {
        let own = SessionSnapshot::id_for(event.source, &event.session_id);
        if event.kind == EventKind::SessionEnded
            && !self.snapshots.contains_key(&own)
            && self.dismissed_row_ids.contains(&own)
            // The session it was copied from came back as a new row, and this copy goes on in it.
            && self
                .row_continued(&event.session_id, event.source)
                .is_none()
        {
            return Some(Withholding::EndedAfterItsRowWasDismissed);
        }
        if self.withheld_background_starts.remove(&own) {
            // The end of a session nobody ever saw is nothing to report: without this the
            // row it never had would arrive as a tombstone instead.
            return (event.kind == EventKind::SessionEnded)
                .then_some(Withholding::EndedWithoutWorking);
        }
        let announces_itself = event.kind == EventKind::SessionStarted
            && event.client_kind == Some(SessionClientKind::Background)
            && !self.snapshots.contains_key(&own)
            && event.forked_from_session_id.is_none()
            && self
                .row_continued(&event.session_id, event.source)
                .is_none();
        if !announces_itself {
            return None;
        }
        self.withheld_background_starts.insert(own);
        Some(Withholding::AnnouncedItself)
    }

    /// The row under this identifier, unless it has closed.
    ///
    /// Closed is terminal — ADR-0002. Said once here, so every way into a row gets the rule
    /// for free. The places that still spell it out are spelling out a different rule:
    /// `row_id` and `fold_continued_row` refuse a closed row unless the event is a start,
    /// which is the one way back in, and `apply` keeps a late event's description while
    /// dropping its lifecycle meaning.
    fn live_row(&self, id: &str) -> Option<&SessionSnapshot> {
        self.snapshots
            .get(id)
            .filter(|row| row.phase != SessionPhase::SessionClosed)
    }

    fn store(&mut self, snapshot: SessionSnapshot) -> SessionSnapshot {
        if snapshot.phase != SessionPhase::WaitingForUser {
            self.dialogs_on_screen.remove(snapshot.id());
        }
        self.snapshots
            .insert(snapshot.id().to_owned(), snapshot.clone());
        snapshot
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the steps of one event, in the order they have to run"
    )]
    fn apply(&mut self, event: &EventEnvelope) -> SessionSnapshot {
        self.last_ingest_note = self.note_for_next_ingest.take();
        let snapshot_id = self.row_id(event);
        let mut snapshot = if let Some(known) = self.snapshots.get(&snapshot_id).cloned() {
            let mut snapshot = known.clone();
            // A row a copy continues has more than one session behind it, and only the newest
            // copy is the conversation now. Anything an earlier one says changes nothing here
            // — the original goes on to report the end of the turn that finished in the copy,
            // and its own end when its terminal closes — with one exception: a turn or a call
            // of its own means it is alive after all. Two live sessions are two rows, so the
            // copies that joined after the speaker are let go, and stay let go, since every
            // hook of theirs goes on naming a session here.
            //
            // Who spoke is the event's label against the row's chain, never the process
            // number, which a hook can arrive without. A start is deliberately not a sign of
            // life: reading it as one would split one conversation in two.
            if let Some(copies) = &known.continued_by {
                let joined_after_speaker: &[String] = if event.session_id == known.session_label() {
                    copies
                } else {
                    copies
                        .iter()
                        .position(|copy| *copy == event.session_id)
                        .and_then(|index| copies.get(index + 1..))
                        .unwrap_or(&[])
                };
                if !joined_after_speaker.is_empty() {
                    if !matches!(
                        event.kind,
                        EventKind::TurnStarted | EventKind::ActivityStarted
                    ) {
                        return known;
                    }
                    let kept = copies
                        .get(..copies.len() - joined_after_speaker.len())
                        .unwrap_or(&[]);
                    snapshot.continued_by = (!kept.is_empty()).then(|| kept.to_vec());
                    let mut released = snapshot.released_copies.take().unwrap_or_default();
                    released.extend_from_slice(joined_after_speaker);
                    snapshot.released_copies = Some(released);
                    snapshot.viewer_process_id = None;
                    let was_closed = snapshot.phase == SessionPhase::SessionClosed;
                    self.last_ingest_note = Some(IngestNote::Released {
                        copies: joined_after_speaker.to_vec(),
                        row_was_closed: was_closed,
                    });
                    if was_closed {
                        // Reopened exactly as a start reopens a row, which also clears the
                        // activities the copy left open — they were never this session's.
                        // The age is the newer of the two: a late event is evidence of life,
                        // not a younger row.
                        let at = snapshot.last_observed_at.max(event.observed_at);
                        snapshot = reduce(
                            snapshot,
                            SessionEvent::SessionStarted {
                                mode: event.mode,
                                at,
                            },
                        );
                    }
                }
            }
            // A row that was found by its process and is now speaking for itself stops being
            // a row found by its process. Everything the row had is kept.
            snapshot.discovered_process = None;
            // The place a claimed row left behind is spent here too, by dropping it: this
            // session already has a place of its own and moving it would be the shuffling the
            // index exists to stop. A resume keeps the session's identifier and gives it a
            // new process, so without this the reservation would outlive its process and be
            // handed to whatever session next landed on that number.
            if let Some(agent_process_id) = event.agent_process_id {
                self.arrival_index_left_by_process.remove(&agent_process_id);
            }
            snapshot
        } else {
            // A session whose process already had a row of its own takes that row's place
            // rather than joining at the end of the list.
            let left_behind = event
                .agent_process_id
                .and_then(|process_id| self.arrival_index_left_by_process.remove(&process_id));
            let snapshot = SessionSnapshot::new(
                &snapshot_id,
                event.source,
                left_behind.unwrap_or(self.next_arrival_index),
                event.observed_at,
            );
            if left_behind.is_none() {
                self.next_arrival_index += 1;
            }
            snapshot
        };

        // The row is speaking for itself, so the memory of what it was waiting for has nothing
        // left to add — whatever the transcript is about to say about it is older than this.
        //
        // Here rather than beside `row_id` above: the copy-chain rule returns without applying
        // anything when an earlier session of the row speaks, and a wait spent by an event the
        // row refused would leave a restored row saying `no signal` for good.
        if let Some(remembered) = self.remembered_waits.remove(&snapshot_id)
            && !remembered.codex_questions.is_empty()
            && !matches!(
                event.kind,
                EventKind::SessionStarted
                    | EventKind::SessionEnded
                    | EventKind::TurnInterrupted
                    | EventKind::TurnFailed
            )
        {
            // A new command can run while an earlier desktop question is still on screen.
            self.remembered_waits.insert(
                snapshot_id.clone(),
                RememberedWait {
                    dialogs: Vec::new(),
                    observed_at: remembered.observed_at,
                    codex_questions: remembered.codex_questions,
                },
            );
        }

        if let Some(agent_process_id) = event.agent_process_id {
            snapshot.agent_process_id = Some(agent_process_id);
            snapshot.shared_host_process_id = None;
        } else if let Some(shared_host_process_id) = event.shared_host_process_id {
            // Taken up in a server, the session has left the process it had.
            snapshot.shared_host_process_id = Some(shared_host_process_id);
            snapshot.agent_process_id = None;
        }
        if let Some(client_kind) = event.client_kind {
            snapshot.client_kind = Some(client_kind);
            // A viewer is a terminal showing a session that runs elsewhere. A session speaking
            // from a terminal of its own again has its window in `agent_process_id`, and a
            // viewer left over from before would point the click at a process the row no
            // longer runs on.
            if client_kind != SessionClientKind::Background {
                snapshot.viewer_process_id = None;
            }
            // The desktop application's threads share one process and name none of their own. A
            // thread begun in a terminal and taken up there would otherwise keep the terminal's
            // `codex`, whose end is not the thread's.
            if event.source == AgentSource::Codex && client_kind == SessionClientKind::Desktop {
                snapshot.agent_process_id = None;
                snapshot.shared_host_process_id = None;
            }
        }
        if let Some(description) = &event.description {
            merge(&mut snapshot, description);
        }

        // Closed is terminal: no edge leaves it. Events do arrive out of order, and an end of
        // a turn landing after the end of its session used to put the session back to work.
        // What the late event still carries about the session is merged above; only its
        // lifecycle meaning is dropped. A start is the one way back: the same identifier
        // really is reused when a session is cleared and started again. A second end is
        // dropped with the rest, so a repeated death signal cannot restart the retention
        // clock.
        if snapshot.phase == SessionPhase::SessionClosed && event.kind != EventKind::SessionStarted
        {
            return self.store(snapshot);
        }

        let previously_observed_at = snapshot.last_observed_at;
        let open_dialogs = snapshot.unanswered_dialogs().to_vec();
        let at = event.observed_at;
        // Tool calls can carry a mode too, so apply it before handling the event kind.
        //
        // Not for the two kinds that state the mode themselves, and each with a rule of its
        // own: a start without a mode resets it to unknown, because that is a new session and
        // nobody has said; a turn without one keeps what the session already knows.
        if let Some(mode) = event.mode
            && !matches!(
                event.kind,
                EventKind::SessionStarted | EventKind::TurnStarted
            )
        {
            snapshot = reduce(snapshot, SessionEvent::ModeChanged { mode, at });
        }

        let activity_id = || {
            event
                .activity_id
                .clone()
                .unwrap_or_else(|| UNKNOWN_ACTIVITY_ID.to_owned())
        };
        snapshot = match event.kind {
            EventKind::SessionStarted => reduce(
                snapshot,
                SessionEvent::SessionStarted {
                    mode: event.mode,
                    at,
                },
            ),
            EventKind::SessionEnded => reduce(snapshot, SessionEvent::SessionClosed { at }),
            EventKind::TurnStarted => {
                // An event that does not state a mode keeps the one the session already
                // knows. A missing mode means the mode is unknown and is never guessed —
                // guessing `Standard` here turned a session that had started in plan mode
                // into a working one on its next prompt.
                let mode = event.mode.unwrap_or(snapshot.mode);
                reduce(snapshot, SessionEvent::TurnStarted { mode, at })
            }
            EventKind::ActivityStarted => {
                let activity = SessionActivity {
                    id: activity_id(),
                    kind: event.activity_kind.unwrap_or(ActivityKind::Tool),
                    started_at: at,
                    // Which agent made this call, when it was not the session's main thread.
                    // It is what lets a permission dialog belong to one subagent while the
                    // others go on working.
                    parent_id: event.agent_id.clone(),
                    outlives_turn: event.activity_outlives_turn,
                    outlives_its_call: event.activity_outlives_its_call
                        || self.background_subagents.remove(&activity_id()),
                };
                reduce(snapshot, SessionEvent::ActivityStarted { activity, at })
            }
            EventKind::ActivityCompleted => reduce(
                snapshot,
                SessionEvent::ActivityCompleted {
                    id: activity_id(),
                    at,
                },
            ),
            EventKind::ActivityFailed => reduce(
                snapshot,
                SessionEvent::ActivityFailed {
                    id: activity_id(),
                    at,
                },
            ),
            EventKind::UserInputRequired => reduce(
                snapshot,
                SessionEvent::UserInputRequired {
                    reason: event
                        .user_input_request_kind
                        .unwrap_or(UserInputRequestKind::Approval),
                    activity_id: event.activity_id.clone(),
                    agent_id: event.agent_id.clone(),
                    at,
                },
            ),
            EventKind::TurnCompleted => {
                let completed = reduce(snapshot, SessionEvent::TurnCompleted { at });
                // Second, and only when the hook actually said something: the end of a turn
                // is the one event that lists what the session left running, so an event
                // silent on the subject must leave the list as it is rather than empty it.
                match &event.background_work {
                    Some(kinds) => reduce(
                        completed,
                        SessionEvent::BackgroundWorkReported {
                            kinds: kinds.clone(),
                            at,
                        },
                    ),
                    None => completed,
                }
            }
            EventKind::TurnRateLimited => reduce(snapshot, SessionEvent::RateLimited { at }),
            EventKind::TurnFailed => reduce(snapshot, SessionEvent::Failed { at }),
            EventKind::TurnInterrupted => reduce(snapshot, SessionEvent::TurnInterrupted { at }),
        };

        match event.kind {
            EventKind::UserInputRequired => {
                // Claude tells of one question of its own twice, and the record may have been
                // read between the two; read the same again, it would not be news.
                let told_again = snapshot.unanswered_dialogs() == open_dialogs
                    && self
                        .dialogs_on_screen
                        .get(&snapshot_id)
                        .is_some_and(|known| known.is_together_with(at));
                if !told_again {
                    self.dialogs_on_screen.insert(
                        snapshot_id.clone(),
                        DialogOnScreen {
                            asked_at: at,
                            waiting_since: None,
                        },
                    );
                }
            }
            EventKind::ActivityStarted => {
                self.keep_open_dialog(&mut snapshot, open_dialogs, CallMark::Started { at });
            }
            EventKind::ActivityCompleted | EventKind::ActivityFailed => {
                let id = activity_id();
                self.keep_open_dialog(&mut snapshot, open_dialogs, CallMark::Ended { id: &id });
            }
            _ => {}
        }

        // Never backwards. A late event is still evidence of activity, but the age this
        // drives — the row's timer and the retention clock — is the age of the newest thing
        // heard, not of the last packet to arrive.
        snapshot.last_observed_at = previously_observed_at.max(snapshot.last_observed_at);
        // A subagent's start and stop name it as the activity rather than as the agent, and no
        // hook that is asked for reports the end of the session's own call.
        if event.agent_id.is_some()
            || event.activity_kind == Some(ActivityKind::Subagent)
            || event.kind == EventKind::ActivityCompleted
        {
            self.heard_from_subagents
                .entry(snapshot_id)
                .and_modify(|heard| {
                    if heard.after != previously_observed_at {
                        heard.before = previously_observed_at;
                    }
                    heard.after = snapshot.last_observed_at;
                })
                .or_insert(SubagentsHeard {
                    before: previously_observed_at,
                    after: snapshot.last_observed_at,
                });
        }
        self.store(snapshot)
    }

    /// Puts back the one dialog a call's start or end has just taken off a Claude row, when it
    /// is still on screen (ADR-0066).
    ///
    /// Both are read as answers by inference: an agent that is asked starts nothing new, and a
    /// permission request, which names no call, is about the agent's last one. Calls sent in one
    /// message break both: another of them starts, or ends, with the dialog open. So the record
    /// Claude Code keeps of itself is asked first, and before it can have been read, the time.
    fn keep_open_dialog(
        &self,
        row: &mut SessionSnapshot,
        open: Vec<AwaitedDialog>,
        mark: CallMark<'_>,
    ) {
        let [dialog] = open.as_slice() else {
            return;
        };
        if row.source() != AgentSource::Claude || row.is_awaiting_answer() {
            return;
        }
        let Some(on_screen) = self.dialogs_on_screen.get(row.id()) else {
            return;
        };
        let is_open = match mark {
            CallMark::Started { at } => {
                on_screen.waiting_since.is_some() || on_screen.is_together_with(at)
            }
            // A question and a server's form name their own call, and the end of the asked
            // subagent takes its dialog with it: none of the three is a guess.
            CallMark::Ended { id } => {
                on_screen.waiting_since.is_some()
                    && dialog.kind == Some(UserInputRequestKind::Approval)
                    && dialog.agent_id.as_deref() != Some(id)
            }
        };
        if is_open {
            row.wait_for_user();
            row.set_awaited_dialogs(open);
        }
    }

    /// The age of the newest thing heard from anybody but the row's subagents.
    ///
    /// A background subagent goes on after the turn is stopped, so its next call is newer than
    /// the interruption and answers nothing: only the session's own word does.
    fn heard_apart_from_subagents(&self, row: &SessionSnapshot) -> Moment {
        self.heard_from_subagents
            .get(row.id())
            .filter(|heard| heard.after == row.last_observed_at)
            .map_or(row.last_observed_at, |heard| heard.before)
    }

    // MARK: - Copies of a conversation

    /// The row an event belongs to: its own session's, or the row its session continues.
    ///
    /// A copy of a conversation runs in a new process under a new identifier, and the copy's
    /// events arrive under that identifier. Any of them may name the original — the sender
    /// puts it on every event, because the app may hear of a copy for the first time
    /// mid-conversation — and from then on the copy's identifier is one more name for the
    /// original's row (`SessionSnapshot::continued_by`). The original may itself be a copy of
    /// something older, so it is looked up the same way.
    ///
    /// A closed original is continued only by a start. Closed is terminal and a start is the
    /// one event that reopens it; a turn aliased onto a tombstone would be dropped as a late
    /// event, and the copy's whole conversation would vanish with it. Such a copy gets a row
    /// of its own instead, until a start of its own says otherwise.
    ///
    /// A copy that already has a row of its own is not aliased here — `fold_continued_row`
    /// deals with that case first, because the caller has to hear about the row that goes.
    fn row_id(&mut self, event: &EventEnvelope) -> String {
        let own = SessionSnapshot::id_for(event.source, &event.session_id);
        if self.snapshots.contains_key(&own) {
            return own;
        }
        if let Some(continued) = self.row_continued(&event.session_id, event.source) {
            return continued.id().to_owned();
        }
        let Some(original_id) = event
            .forked_from_session_id
            .as_deref()
            .and_then(|original| self.continued_row_id(original, event.source))
        else {
            return own;
        };
        let Some(row) = self.snapshots.get_mut(&original_id) else {
            return own;
        };
        if !may_be_continued(row, event) {
            return own;
        }
        row.continued_by
            .get_or_insert_with(Vec::new)
            .push(event.session_id.clone());
        // A viewer shows one job, and the row is a new job's from here: the terminal that
        // showed the copy before is not known to show this one. Dropped, and asked again.
        row.viewer_process_id = None;
        self.last_ingest_note = Some(IngestNote::Continued {
            folded_own_row: false,
        });
        original_id
    }

    /// Folds a copy's own row into the row of the session it continues, and answers with the
    /// row that went.
    ///
    /// The case is a session list remembered from before this rule existed: it holds a row
    /// for the original and a row for the copy, and the copy's next event names the original.
    /// Without this the two would stand side by side for as long as both ran. Called with the
    /// event about to be applied, because the caller holds what the engine does not: the
    /// watcher on the copy's process, which now reports for the original's row.
    ///
    /// The original's row is the one kept — its place in the list, its name, everything its
    /// transcript told it — and the event that follows brings the copy's present state to it.
    fn fold_continued_row(&mut self, event: &EventEnvelope) -> Option<SessionSnapshot> {
        let original = event.forked_from_session_id.as_deref()?;
        let own = SessionSnapshot::id_for(event.source, &event.session_id);
        if !self.snapshots.contains_key(&own) {
            return None;
        }
        let original_id = self.continued_row_id(original, event.source)?;
        if original_id == own || !may_be_continued(self.snapshots.get(&original_id)?, event) {
            return None;
        }
        let duplicate = self.remove_session(&own)?;
        let row = self.snapshots.get_mut(&original_id)?;
        let mut continued = row.continued_by.take().unwrap_or_default();
        continued.push(event.session_id.clone());
        continued.extend(duplicate.continued_by.iter().flatten().cloned());
        row.continued_by = Some(continued);
        // What the copy's row knew goes with it: the copies it let go, which must not join
        // this row through the copy's name once the copy's row is gone, and the terminal
        // showing it, which is the terminal showing this row now.
        let mut released = row.released_copies.take().unwrap_or_default();
        released.extend(duplicate.released_copies.iter().flatten().cloned());
        row.released_copies = (!released.is_empty()).then_some(released);
        row.viewer_process_id = duplicate.viewer_process_id;
        self.note_for_next_ingest = Some(IngestNote::Continued {
            folded_own_row: true,
        });
        Some(duplicate)
    }

    /// The row a session label names: its own, or the one it continues.
    fn continued_row_id(&self, label: &str, source: AgentSource) -> Option<String> {
        let own = SessionSnapshot::id_for(source, label);
        if self.snapshots.contains_key(&own) {
            return Some(own);
        }
        self.row_continued(label, source)
            .map(|row| row.id().to_owned())
    }

    fn row_continued(&self, session_label: &str, source: AgentSource) -> Option<&SessionSnapshot> {
        self.snapshots.values().find(|row| {
            row.source() == source
                && row
                    .continued_by
                    .as_ref()
                    .is_some_and(|copies| copies.iter().any(|copy| copy == session_label))
        })
    }

    // MARK: - What is told rather than heard

    /// Takes an account's limits unless something newer is already known, and answers whether
    /// what the widget shows changed.
    ///
    /// A partial report can leave out a window or its reset time. What is known is kept while
    /// that window is still current.
    pub fn merge_usage_limits(&mut self, incoming: AgentUsageLimits) -> bool {
        let known = self.usage_limits(incoming.source).copied();
        if known.is_some_and(|known| known.observed_at > incoming.observed_at) {
            return false;
        }
        let still_current = |window: Option<UsageWindow>| {
            window
                .and_then(|window| window.resets_at)
                .filter(|resets_at| *resets_at > incoming.observed_at)
        };
        let carried = |window: Option<UsageWindow>, known_window: Option<UsageWindow>| {
            let Some(window) = window else {
                return known_window.filter(|_| still_current(known_window).is_some());
            };
            if window.resets_at.is_some() {
                return Some(window);
            }
            Some(UsageWindow {
                used_percentage: window.used_percentage,
                resets_at: still_current(known_window),
            })
        };
        let merged = AgentUsageLimits {
            source: incoming.source,
            five_hour: carried(incoming.five_hour, known.and_then(|known| known.five_hour)),
            seven_day: carried(incoming.seven_day, known.and_then(|known| known.seven_day)),
            observed_at: incoming.observed_at,
        };
        self.usage_limits.insert(incoming.source, merged);
        Some(merged) != known
    }

    /// Marks a terminal session whose terminal was closed while its agent stayed behind, and
    /// answers with the row when that changed it.
    ///
    /// Told rather than found: whether a process still has its terminal is the system's to
    /// say, and the app asks. Only a `Cli` row can lose one, and a closed row is left alone.
    ///
    /// So is a thread of the server terminals share: its client's terminal is not its own, and
    /// after a client quits in the middle of a turn the turn goes on in the server (ADR-0069).
    pub fn mark_terminal_closed(&mut self, id: &str) -> Option<SessionSnapshot> {
        let snapshot = self.live_row(id)?;
        if snapshot.client_kind != Some(SessionClientKind::Cli)
            || snapshot.runs_in_a_shared_server()
            || snapshot.phase == SessionPhase::TerminalClosed
        {
            return None;
        }
        let marked = reduce(snapshot.clone(), SessionEvent::TerminalClosed);
        Some(self.store(marked))
    }

    /// Records which terminal process shows this session, or that none does.
    ///
    /// Told rather than found. What the engine keeps is the answer, on the row. A closed row
    /// is left alone — nothing is reached through it either way.
    pub fn set_viewer(&mut self, process_id: Option<i32>, id: &str) -> Option<SessionSnapshot> {
        let mut snapshot = self.live_row(id)?.clone();
        snapshot.viewer_process_id = process_id;
        Some(self.store(snapshot))
    }

    /// Applies what Claude Code's own record of the process says, and answers with the row
    /// when that changed it.
    ///
    /// One thing only: the dialog this row was waiting on is gone. The record never starts a
    /// wait, never moves any other phase and never reaches a Codex row — an undocumented
    /// file belonging to another product is allowed to retract a claim this app made, not to
    /// make one. ADR-0010.
    ///
    /// The age comparison is the load-bearing half of the rule, and it is about ordering
    /// rather than freshness: the request for permission reaches this app before the dialog
    /// is put on screen, so at the moment a wait is raised the record still says `busy` from
    /// whenever the turn began. A rule that read the state alone would clear every wait as
    /// it was raised.
    pub fn apply_status(
        &mut self,
        status: ClaudeSessionStatus,
        id: &str,
    ) -> Option<SessionSnapshot> {
        let previous = self.live_row(id)?;
        if previous.source() != AgentSource::Claude
            || previous.phase != SessionPhase::WaitingForUser
        {
            return None;
        }
        let asked_at = previous.last_observed_at;
        if status.state == ClaudeSessionState::Waiting {
            self.dialogs_on_screen
                .entry(id.to_owned())
                .or_insert(DialogOnScreen {
                    asked_at,
                    waiting_since: None,
                })
                .waiting_since = Some(status.updated_at);
            return None;
        }
        // Once the record was seen waiting on this dialog, any later word of its own is the
        // answer, however much the row has heard from other calls since.
        let since = self
            .dialogs_on_screen
            .get(id)
            .and_then(|dialog| dialog.waiting_since)
            .unwrap_or(asked_at);
        if status.updated_at < since {
            return None;
        }
        let previously_observed_at = previous.last_observed_at;
        // At rest right after a dialog means the answer ended the turn. The transcript says how,
        // in a marker written some milliseconds before this record, and `apply_fact` drops an
        // interruption older than the row. So this word leaves the row its age.
        let is_at_rest = matches!(
            status.state,
            ClaudeSessionState::Idle | ClaudeSessionState::Shell
        );
        let mut next = reduce(
            previous.clone(),
            SessionEvent::UserInputResolved {
                at: status.updated_at,
            },
        );
        next.last_observed_at = if is_at_rest {
            previously_observed_at
        } else {
            previously_observed_at.max(next.last_observed_at)
        };
        Some(self.store(next))
    }

    /// Applies one fact read out of a session's own transcript, and answers with the row
    /// when it changed anything but the row's age.
    ///
    /// Deliberately not a direct call into the reducer. A transcript read is structurally a
    /// source of late facts — the read is seconds behind by design, and a re-sync arrives as
    /// a burst — so it passes through the same two rules an event does: a closed session is
    /// terminal, and the age never moves backwards.
    ///
    /// `None` for a session that is unknown, closed, or left as it was in every respect but
    /// its age. Most facts are that last case: the transcript records the end of every call,
    /// including the ones a hook already reported. The age is excluded from the comparison on
    /// purpose: it moves for every fact, so including it would make every fact look like a
    /// disagreement and bury the real ones.
    pub fn apply_fact(&mut self, fact: &TranscriptFact, id: &str) -> Option<SessionSnapshot> {
        let previous = self.live_row(id)?;

        let mut next = match fact {
            TranscriptFact::CodexQuestionAsked { activity_id, at } => {
                with_codex_question(previous, activity_id, *at)?
            }
            TranscriptFact::CodexQuestionAnswered { activity_id, at } => {
                let mut pending = previous.pending_codex_questions().cloned()?;
                pending.remove(activity_id)?;
                let mut next = previous.clone();
                next.set_pending_codex_questions((!pending.is_empty()).then_some(pending));
                next.last_observed_at = *at;
                next
            }
            TranscriptFact::CodexTextSubmitted { at } => {
                if previous.source() != AgentSource::Codex {
                    return None;
                }
                let mut next = previous.clone();
                next.note_codex_text_submitted(*at);
                next.last_observed_at = *at;
                next
            }
            TranscriptFact::CallReturned { activity_id, at } => reduce(
                previous.clone(),
                SessionEvent::ActivityCompleted {
                    id: activity_id.clone(),
                    at: *at,
                },
            ),
            TranscriptFact::CallFailed { activity_id, at } => reduce(
                previous.clone(),
                SessionEvent::ActivityFailed {
                    id: activity_id.clone(),
                    at: *at,
                },
            ),
            TranscriptFact::WorkEnded { activity_id, at } => reduce(
                previous.clone(),
                SessionEvent::WorkEnded {
                    id: activity_id.clone(),
                    at: *at,
                },
            ),
            // Marks the subagent and never adds it: one that is not in the row has not been
            // announced yet, or has already ended.
            TranscriptFact::CallStarted {
                activity_id,
                kind: ActivityKind::Subagent,
                ..
            } => {
                let Some(next) = launched_in_background(previous, activity_id) else {
                    self.background_subagents.insert(activity_id.clone());
                    return None;
                };
                next
            }
            // Through `ActivityObserved`, not `ActivityStarted`: a call read out of the
            // transcript is a late witness and must not move the phase.
            TranscriptFact::CallStarted {
                activity_id,
                kind,
                at,
            } => reduce(
                previous.clone(),
                SessionEvent::ActivityObserved {
                    activity: SessionActivity::new(activity_id, *kind, *at),
                    at: *at,
                },
            ),
            TranscriptFact::TurnInterrupted { at } => {
                self.stopped(previous, SessionEvent::TurnInterrupted { at: *at }, *at)?
            }
            TranscriptFact::TurnRateLimited { at } => {
                self.stopped(previous, SessionEvent::RateLimited { at: *at }, *at)?
            }
            TranscriptFact::TurnFailed { at } => {
                self.stopped(previous, SessionEvent::Failed { at: *at }, *at)?
            }
        };
        if let TranscriptFact::CallReturned { activity_id, .. }
        | TranscriptFact::CallFailed { activity_id, .. }
        | TranscriptFact::WorkEnded { activity_id, .. } = fact
        {
            let open = previous.unanswered_dialogs().to_vec();
            self.keep_open_dialog(&mut next, open, CallMark::Ended { id: activity_id });
        }
        // Compared with the age set aside, and the age put back after.
        let observed_at = previous.last_observed_at.max(next.last_observed_at);
        next.last_observed_at = previous.last_observed_at;
        let changed = next != *previous;
        next.last_observed_at = observed_at;

        // Reading the file is itself evidence the session is alive, so a fact that changed
        // nothing else still moves the age forward. A session whose hooks have died but whose
        // transcript is being read is being watched, and must not be reported as silent.
        if changed {
            Some(self.store(next))
        } else {
            self.snapshots.insert(next.id().to_owned(), next);
            None
        }
    }

    /// The row after `stop`, a turn's end the transcript told at `at`; `None` when something was
    /// heard since.
    ///
    /// These facts retract state wholesale rather than closing one named call, so they are the
    /// ones that have to be in order. A person who stops a turn and immediately types the next
    /// one is ahead of the reader: the marker is still unread when the new turn's hook lands, and
    /// applying it a read later would empty a turn that had just begun. Anything heard after the
    /// end was written means the end is already answered.
    fn stopped(
        &self,
        previous: &SessionSnapshot,
        stop: SessionEvent,
        at: Moment,
    ) -> Option<SessionSnapshot> {
        (at >= self.heard_apart_from_subagents(previous)).then(|| reduce(previous.clone(), stop))
    }

    /// Forgets the questions a Codex session had open, because something outside its
    /// transcript says they are gone.
    pub fn reset_codex_question_beacon(&mut self, id: &str, at: Moment) -> Option<SessionSnapshot> {
        let mut snapshot = self.live_row(id)?.clone();
        if snapshot.source() != AgentSource::Codex || !snapshot.has_open_codex_question() {
            return None;
        }
        snapshot.clear_codex_questions(at);
        Some(self.store(snapshot))
    }

    /// Applies what a session said about itself in its own transcript.
    ///
    /// Never a lifecycle fact: not one field here can move a phase, which is why it is a
    /// separate way in rather than another kind of fact. A field the reading is silent about
    /// keeps what the row had.
    ///
    /// The context percentage is computed here and only here, out of two numbers the agent
    /// wrote in one record.
    pub fn apply_signals(
        &mut self,
        signals: &TranscriptSignals,
        id: &str,
    ) -> Option<SessionSnapshot> {
        let previous = self.live_row(id)?;
        if signals.is_empty() {
            return None;
        }

        let mut next = previous.clone();
        if let Some(model_name) = &signals.model_name {
            next.model_name = Some(model_name.clone());
        }
        if let Some(reasoning_effort) = &signals.reasoning_effort {
            next.reasoning_effort = Some(reasoning_effort.clone());
        }
        if let Some(git_branch) = &signals.git_branch {
            next.git_branch = Some(git_branch.clone());
        }
        next.thread_kind = signals.thread_kind.or(next.thread_kind);
        if let Some(thread_nickname) = &signals.thread_nickname {
            next.thread_nickname = Some(thread_nickname.clone());
        }
        if let Some(tokens) = signals.context_input_tokens {
            next.context_telemetry = Some(SessionContextTelemetry {
                total_input_tokens: tokens,
                // Held at a full context rather than dropped beyond it. The count and the
                // window are written at different moments of the same turn, so a little over
                // is a rounding of the truth — and going quiet exactly as the context fills
                // would lose the number at the moment it matters most.
                used_percentage: signals
                    .context_window_tokens
                    .map(|window| percentage_used(tokens, window)),
            });
        }

        if next == *previous {
            return None;
        }
        Some(self.store(next))
    }

    /// Takes what a session says about itself from somewhere other than an event.
    ///
    /// Separate from `receive` for the reason `apply_signals` is: nothing here is a lifecycle
    /// fact, so none of it may move a phase.
    pub fn apply_description(
        &mut self,
        description: &SessionDescription,
        id: &str,
    ) -> Option<SessionSnapshot> {
        let previous = self.live_row(id)?;
        if description.is_empty() {
            return None;
        }
        let mut next = previous.clone();
        merge(&mut next, description);
        if next == *previous {
            return None;
        }
        Some(self.store(next))
    }

    /// Records that a session was heard from, without saying anything about what it said.
    ///
    /// A transcript that grew is evidence its session is alive even when not one line in it
    /// was a fact this app takes: a turn spent thinking, or writing a long answer, calls
    /// nothing and delivers no hook, and its file grows the whole time.
    ///
    /// Takes the time the record was written rather than the time it was read, so the age
    /// stays comparable with every other observation.
    pub fn mark_observed(&mut self, at: Moment, id: &str) -> Option<SessionSnapshot> {
        let mut snapshot = self.live_row(id)?.clone();
        if at <= snapshot.last_observed_at {
            return None;
        }
        snapshot.last_observed_at = at;
        Some(self.store(snapshot))
    }

    /// Records how much of a session is still known rather than remembered.
    ///
    /// A fault is not a lifecycle fact: it never moves a phase. `None` when nothing changed,
    /// so a caller that recomputes this on every tick does not report a change on every tick.
    ///
    /// A fault is refused outright once the session's quiet explains itself. The reader works
    /// a read behind, so a complaint computed while a turn was running can arrive after it
    /// ended — and nothing would clear it, because a session at rest is not watched any more.
    pub fn set_monitoring_fault(
        &mut self,
        fault: Option<MonitoringFault>,
        id: &str,
    ) -> Option<SessionSnapshot> {
        let mut snapshot = self.snapshots.get(id)?.clone();
        if snapshot.monitoring_fault == fault
            || (fault.is_some() && silence::is_expected(&snapshot))
        {
            return None;
        }
        snapshot.monitoring_fault = fault;
        Some(self.store(snapshot))
    }

    /// The agent's process ended. A session closes; a row built from a process goes, since it was
    /// never more than the process it named: closed, it would leave a tombstone for a session
    /// nobody ever saw anything about.
    pub fn agent_process_ended(&mut self, id: &str, at: Moment) -> Option<AgentEnd> {
        if self.snapshots.get(id)?.discovered_process.is_some() {
            return self.remove_session(id).map(AgentEnd::Withdrawn);
        }
        self.mark_session_closed(id, at).map(AgentEnd::Closed)
    }

    /// Closes a session because something other than its own event says it ended.
    pub fn mark_session_closed(&mut self, id: &str, at: Moment) -> Option<SessionSnapshot> {
        // Already closed is left exactly as it was, so a second signal about the same death
        // does not restart the retention clock that is about to retire it.
        let snapshot = self.live_row(id)?.clone();
        let previously_observed_at = snapshot.last_observed_at;
        let mut closed = reduce(snapshot, SessionEvent::SessionClosed { at });
        // Never backwards: the retention clock counts from here, so a close dated earlier
        // than the newest thing heard would retire the row sooner than the setting promises.
        closed.last_observed_at = previously_observed_at.max(closed.last_observed_at);
        Some(self.store(closed))
    }

    // MARK: - Between launches

    /// Puts back sessions a previous launch knew about, and answers with what came back.
    ///
    /// Every one of them passes through `history::remembered`, so no caller can restore a
    /// phase however carefully it built the snapshot.
    ///
    /// A session already known is left exactly as it is: an event that arrived first is the
    /// live truth and a memory must never overwrite it.
    pub fn restore(&mut self, remembered: &[SessionSnapshot]) -> Vec<SessionSnapshot> {
        let mut candidates: Vec<&SessionSnapshot> = remembered.iter().collect();
        candidates.sort_by_key(|candidate| candidate.arrival_index);
        let mut restored_rows = Vec::new();
        for candidate in candidates {
            if self.snapshots.contains_key(candidate.id()) {
                continue;
            }
            let mut restored = history::remembered(candidate, None);
            // What the file keeps and what a row may claim are two different rules, and this
            // is where they part. A wait comes back through the file — nothing else could
            // bring it back, since no hook announces a wait a second time — but a row saying
            // "waiting for you" is a claim about a person, and this app has heard nothing at
            // all. So the wait is set aside until the session's own transcript answers for
            // it, and until then the row says only `no signal`.
            if restored.needs_user_reply() {
                self.remembered_waits.insert(
                    restored.id().to_owned(),
                    RememberedWait {
                        dialogs: restored.unanswered_dialogs().to_vec(),
                        observed_at: restored.last_observed_at,
                        codex_questions: restored
                            .pending_codex_questions()
                            .cloned()
                            .unwrap_or_default(),
                    },
                );
                restored.phase = SessionPhase::Disconnected;
                restored.clear_awaited();
                restored.set_pending_codex_questions(None);
            }
            // Its own place, unless the engine has already handed that index out. The list is
            // sorted by this, so two rows sharing an index would leave their order to chance.
            restored.arrival_index = restored.arrival_index.max(self.next_arrival_index);
            // Past the highest index restored, so the next new session joins at the end of
            // the list rather than taking the place of a row that is already there.
            self.next_arrival_index = restored.arrival_index.saturating_add(1);
            restored_rows.push(self.store(restored));
        }
        restored_rows
    }

    pub fn remove_session(&mut self, id: &str) -> Option<SessionSnapshot> {
        self.remembered_waits.remove(id);
        self.heard_from_subagents.remove(id);
        self.snapshots.remove(id)
    }

    /// Takes a row off the widget because a person did, and remembers it: the session's end,
    /// when it comes later, makes no row again. Neither does the end of a copy that went on in
    /// the row.
    pub fn dismiss_session(&mut self, id: &str) -> Option<SessionSnapshot> {
        let removed = self.remove_session(id)?;
        self.dismissed_row_ids.insert(id.to_owned());
        for copy in removed.continued_by.iter().flatten() {
            self.dismissed_row_ids
                .insert(SessionSnapshot::id_for(removed.source(), copy));
        }
        Some(removed)
    }

    pub fn was_dismissed(&self, id: &str) -> bool {
        self.dismissed_row_ids.contains(id)
    }

    /// A person asked to end this row's agent: the row goes when its session closes.
    pub fn remove_when_closed(&mut self, id: &str) {
        self.rows_leaving_on_close.insert(id.to_owned());
    }

    /// Takes away each row whose session closed after a person asked to end its agent,
    /// whichever way the close arrived, and answers which went. A row back at work is no
    /// longer the one the person asked about, and is not taken away later — except a headless
    /// run's: it was at work when it was asked about, and only its end answers the question.
    pub fn take_rows_ended_as_asked(&mut self) -> Vec<SessionSnapshot> {
        let mut taken = Vec::new();
        for id in self.rows_leaving_on_close.clone() {
            let row = self.snapshots.get(&id).cloned();
            let still_to_come = row.as_ref().is_some_and(|row| {
                row.phase == SessionPhase::TerminalClosed
                    || (row.is_headless_run() && row.phase != SessionPhase::SessionClosed)
            });
            if still_to_come {
                continue;
            }
            self.rows_leaving_on_close.remove(&id);
            if let Some(row) = row
                && row.phase == SessionPhase::SessionClosed
            {
                self.dismiss_session(&id);
                taken.push(row);
            }
        }
        taken
    }

    /// The sessions whose remembered wait is still unanswered, and what each was waiting on.
    ///
    /// Read by the caller that owns the transcripts: it is the one that can ask a file
    /// whether the wait holds, and it needs the awaited call's identifier to ask.
    pub fn remembered_waits_awaiting_evidence(&self) -> &BTreeMap<String, RememberedWait> {
        &self.remembered_waits
    }

    /// Gives up the remembered waits whose session's transcript no read was started for: nothing
    /// was read, so nothing is claimed.
    pub fn give_up_unread_waits(&mut self, read: &BTreeSet<String>) {
        self.remembered_waits.retain(|id, _| read.contains(id));
    }

    /// Puts back a wait that was remembered, once the session's own transcript has answered
    /// for it — or drops it when nothing can.
    ///
    /// Answering is compulsory, whatever the answer: a wait nobody resolves would sit in this
    /// engine for the life of the process, and the row it belongs to would stay `no signal`
    /// with no way to find out otherwise. `None` is a complete answer meaning the file could
    /// not be asked.
    ///
    /// Refused for a session that is no longer `Disconnected`: an event that arrived while
    /// the file was being read is the live truth, and it is younger than anything here.
    pub fn confirm_remembered_wait(
        &mut self,
        id: &str,
        evidence: Option<&RememberedWaitEvidence>,
    ) -> Option<SessionSnapshot> {
        let wait = self.remembered_waits.remove(id)?;
        let mut snapshot = self.live_row(id)?.clone();
        let evidence = evidence?;
        let verified: BTreeMap<String, Moment> = wait
            .codex_questions
            .iter()
            .filter(|(question, asked_at)| {
                evidence.open_codex_questions.contains(*question)
                    && snapshot.can_track_codex_question(**asked_at)
            })
            .map(|(question, asked_at)| (question.clone(), *asked_at))
            .collect();
        let blocking = snapshot.phase == SessionPhase::Disconnected
            && history::wait_still_holds(&wait, Some(evidence));
        if !blocking && verified.is_empty() {
            return None;
        }
        if blocking {
            snapshot.phase = SessionPhase::WaitingForUser;
            snapshot.set_awaited_dialogs(wait.dialogs);
        }
        if !verified.is_empty() {
            let mut pending = snapshot
                .pending_codex_questions()
                .cloned()
                .unwrap_or_default();
            for (question, asked_at) in verified {
                pending.entry(question).or_insert(asked_at);
            }
            snapshot.set_pending_codex_questions(Some(pending));
        }
        snapshot.worked_once = Some(true);
        Some(self.store(snapshot))
    }

    // MARK: - Rows built from live processes

    /// Brings the rows built from live agent processes in step with what is running now.
    ///
    /// A process no session accounts for becomes a row; a row whose process is gone leaves.
    /// Nothing here touches a session the app has actually heard from — those rows are the
    /// agent's own account of itself, and a process scan is a much poorer one.
    ///
    /// A process a session already claims gets no row of its own. That is what keeps the
    /// widget from showing the same agent twice. Nor does one whose row a person dismissed.
    ///
    /// `processes` is every live agent process, as the caller found them. The caller supplies
    /// the list rather than the engine looking for it, so every rule here can be exercised
    /// without a machine that happens to be running an agent.
    pub fn reconcile_discovered_processes(
        &mut self,
        processes: &[DiscoveredAgentProcess],
    ) -> DiscoveredProcessChange {
        // A closed session is excluded from the claim, and that is not tidiness. Where closed
        // sessions are removed by hand a tombstone never retires, so it would hold its
        // process number for good — and a system hands those out again. The terminal showing
        // a background session is claimed with it: a live process with no hooks of its own,
        // which is exactly what a scan would otherwise take for an agent nobody has heard
        // from.
        let claimed_process_ids: BTreeSet<i32> = self
            .snapshots
            .values()
            .filter(|row| {
                row.discovered_process.is_none() && row.phase != SessionPhase::SessionClosed
            })
            .flat_map(|row| [row.agent_process_id, row.viewer_process_id])
            .flatten()
            .collect();
        let mut wanted: BTreeMap<String, &DiscoveredAgentProcess> = BTreeMap::new();
        for process in processes {
            let id = process.snapshot_id();
            if !claimed_process_ids.contains(&process.process_id)
                && !self.dismissed_row_ids.contains(&id)
            {
                wanted.entry(id).or_insert(process);
            }
        }

        let removed_ids: Vec<String> = self
            .snapshots
            .values()
            .filter(|row| row.discovered_process.is_some() && !wanted.contains_key(row.id()))
            .map(|row| row.id().to_owned())
            .collect();
        for id in &removed_ids {
            self.snapshots.remove(id);
        }

        // Sorted by process number so the rows of one scan always join in the same order:
        // the arrival index handed out here is what fixes a row's place for the rest of its
        // life.
        let mut arriving: Vec<&DiscoveredAgentProcess> = wanted
            .into_iter()
            .filter(|(id, _)| !self.snapshots.contains_key(id))
            .map(|(_, process)| process)
            .collect();
        arriving.sort_by_key(|process| process.process_id);
        let mut added = Vec::new();
        for process in arriving {
            let row = process.row(self.next_arrival_index);
            self.next_arrival_index += 1;
            added.push(self.store(row));
        }

        DiscoveredProcessChange { added, removed_ids }
    }

    /// Hands the row built from a process over to the session that has just proved it owns
    /// it, and answers with the row that stepped aside.
    ///
    /// Called with the event that is about to be applied: the session is about to appear
    /// under its own identifier, and the row built from its process is the same session
    /// described worse. The row's place in the list is kept for it.
    ///
    /// A row that already carries this session's identifier is not claimed, because there is
    /// nothing to hand over: it is the session, recognised from a pairing a hook made
    /// earlier. Taking it away and building it again would throw away what its own transcript
    /// had already told the row — starting with its name.
    fn claim_discovered_row(&mut self, event: &EventEnvelope) -> Option<SessionSnapshot> {
        let arriving_id = SessionSnapshot::id_for(event.source, &event.session_id);
        let process_id = event.agent_process_id?;
        let row_id = self
            .snapshots
            .values()
            .find(|row| {
                row.discovered_process
                    .as_ref()
                    .is_some_and(|process| process.process_id == process_id)
            })
            .map(|row| row.id().to_owned())
            .filter(|id| *id != arriving_id)?;
        let row = self.snapshots.remove(&row_id)?;
        self.arrival_index_left_by_process
            .insert(process_id, row.arrival_index);
        Some(row)
    }

    /// Drops a closed session whose process has moved on to another one.
    ///
    /// A resume is the case this exists for: starting an agent and resuming an earlier
    /// conversation is two sessions in one process. The first lives for about two seconds —
    /// long enough to send a start and an end — and then the resumed session starts under its
    /// own identifier on the same process. The row left behind has no name, no turn and
    /// nothing to say.
    ///
    /// Only a closed row is dropped, and only one closed moments ago. The first makes the
    /// rule safe against events arriving out of order: a late start from an old session
    /// cannot take away the row of a live one that now holds its process number. The second
    /// keeps it from reaching rows it was never about: process numbers are handed out again,
    /// and a row closed this morning still holds the number it had.
    fn retire_sessions_superseded(&mut self, event: &EventEnvelope) -> Vec<SessionSnapshot> {
        let Some(process_id) = event.agent_process_id else {
            return Vec::new();
        };
        // The event's own row, and the row it continues: a copy's late end of turn after the
        // copy's own end arrives on the same process under the copy's identifier, and must
        // not turn this rule against the row it belongs to.
        let mut protected =
            BTreeSet::from([SessionSnapshot::id_for(event.source, &event.session_id)]);
        protected.extend(self.continued_row_id(&event.session_id, event.source));
        protected.extend(
            event
                .forked_from_session_id
                .as_deref()
                .and_then(|original| self.continued_row_id(original, event.source)),
        );
        let superseded: Vec<String> = self
            .snapshots
            .values()
            .filter(|row| {
                !protected.contains(row.id())
                    && row.source() == event.source
                    && row.phase == SessionPhase::SessionClosed
                    && row.agent_process_id == Some(process_id)
                    && event.observed_at <= row.last_observed_at.after(Self::RESUME_HANDOVER_WINDOW)
            })
            .map(|row| row.id().to_owned())
            .collect();
        superseded
            .iter()
            .filter_map(|id| self.remove_session(id))
            .collect()
    }

    // MARK: - Sweeps

    /// Closes every session of `source` running in its desktop app. Quitting the app is an
    /// observed fact, unlike a check of one process: helper processes outlive the app itself.
    pub fn mark_desktop_sessions_closed(
        &mut self,
        source: AgentSource,
        at: Moment,
    ) -> Vec<SessionSnapshot> {
        let candidates: Vec<String> = self
            .snapshots
            .values()
            .filter(|row| {
                row.source() == source
                    && row.client_kind == Some(SessionClientKind::Desktop)
                    && row.phase != SessionPhase::SessionClosed
            })
            .map(|row| row.id().to_owned())
            .collect();
        candidates
            .iter()
            .filter_map(|id| self.mark_session_closed(id, at))
            .collect()
    }

    /// Demotes sessions nobody can vouch for to `Disconnected` — a reversible "no signal",
    /// not a claim that the session ended. The disconnect is dated at the last thing actually
    /// observed, because a timeout observes nothing.
    ///
    /// `watched_session_ids` are the sessions whose death some watcher will report on its
    /// own. The caller supplies this rather than the engine inferring it: which watchers
    /// exist is the app's to know. A threshold of nothing demotes nothing.
    pub fn mark_unwatched_sessions_disconnected(
        &mut self,
        now: Moment,
        after: Duration,
        watched_session_ids: &BTreeSet<String>,
    ) -> Vec<SessionSnapshot> {
        if after.is_zero() {
            return Vec::new();
        }
        let candidates: Vec<SessionSnapshot> = self
            .snapshots
            .values()
            .filter(|row| {
                !watched_session_ids.contains(row.id())
                    && freshness::tracks_freshness(row.phase)
                    && now
                        .elapsed_since(row.last_observed_at)
                        .is_some_and(|quiet_for| quiet_for >= after)
            })
            .cloned()
            .collect();
        candidates
            .into_iter()
            .map(|row| {
                let at = row.last_observed_at;
                let disconnected = reduce(row, SessionEvent::Disconnected { at });
                self.store(disconnected)
            })
            .collect()
    }

    /// Drops closed sessions once they have been visible long enough to notice, and answers
    /// with their identifiers.
    pub fn remove_expired_closed_sessions(
        &mut self,
        now: Moment,
        retention: Duration,
    ) -> Vec<String> {
        let expired: Vec<String> = self
            .snapshots
            .values()
            .filter(|row| {
                row.phase == SessionPhase::SessionClosed
                    && now
                        .elapsed_since(row.last_observed_at)
                        .is_some_and(|closed_for| closed_for >= retention)
            })
            .map(|row| row.id().to_owned())
            .collect();
        for id in &expired {
            self.remove_session(id);
        }
        expired
    }
}

/// Whether `row` may take `event`'s session as one more copy of itself: not a closed row,
/// unless the event is a start, and not a copy the row has let go — that is two rows on
/// purpose.
fn may_be_continued(row: &SessionSnapshot, event: &EventEnvelope) -> bool {
    (row.phase != SessionPhase::SessionClosed || event.kind == EventKind::SessionStarted)
        && !row
            .released_copies
            .as_ref()
            .is_some_and(|released| released.contains(&event.session_id))
}

/// Each field is merged on its own: a reading that resolved a branch but not a title must not
/// blank the title the session already had.
fn merge(snapshot: &mut SessionSnapshot, description: &SessionDescription) {
    if let Some(title) = &description.title {
        snapshot.title = Some(title.clone());
    }
    if let Some(project_name) = &description.project_name {
        snapshot.project_name = Some(project_name.clone());
    }
    if let Some(git_branch) = &description.git_branch {
        snapshot.git_branch = Some(git_branch.clone());
    }
}

/// How much of a window `tokens` fill, in percent and never past a hundred.
fn percentage_used(tokens: i64, window: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "token counts are far below the 2^53 a double holds exactly"
    )]
    let used = 100.0 * tokens as f64 / window as f64;
    100.0_f64.min(used)
}

/// `previous` with a question Codex asked at `at`; `None` where the row cannot hold one.
fn with_codex_question(
    previous: &SessionSnapshot,
    activity_id: &str,
    at: Moment,
) -> Option<SessionSnapshot> {
    if previous.source() != AgentSource::Codex
        || matches!(
            previous.phase,
            SessionPhase::Disconnected | SessionPhase::TerminalClosed
        )
        || !previous.can_track_codex_question(at)
    {
        return None;
    }
    let mut next = previous.clone();
    let mut pending = next.pending_codex_questions().cloned().unwrap_or_default();
    pending.insert(activity_id.to_owned(), at);
    next.set_pending_codex_questions(Some(pending));
    next.last_observed_at = at;
    Some(next)
}

/// The row with its subagent `id` marked as launched in the background, or `None` when the row does
/// not hold it.
fn launched_in_background(row: &SessionSnapshot, id: &str) -> Option<SessionSnapshot> {
    let mut next = row.clone();
    let subagent = next
        .activities
        .iter_mut()
        .find(|activity| activity.id == id)?;
    subagent.outlives_its_call = true;
    Some(next)
}
