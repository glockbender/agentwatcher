//! What the event log says about sessions: the name every line about a session starts with, and the lines the engine's decisions
//! are told in — a row withheld, a copy let go, an event refused, a fact read from a transcript,
//! a reading fault, a terminal gone.
//!
//! The lines that tell what the app did to a process or a window — a signal sent, an output
//! discarded, a tab asked for — are the words of whoever did it, not this module's.

use crate::capture::HookCaptureError;
use crate::engine::{
    AgentEnd, DepartureReason, EventIngestionError, IngestNote, RowChange, Withholding,
};
use crate::event::{EventEnvelope, EventKind, HookIngressError};
use crate::session::{MonitoringFault, SessionSnapshot};
use crate::transcript::TranscriptFact;
use crate::widget_card::monitoring_fault_summary;
use crate::wire::{AgentSource, SessionClientKind};

/// What a refused event is called when nothing better can be said about it.
pub const UNREADABLE: &str = "an event this app could not read";

/// The name every line about one session starts with: its agent, then its identifier, the
/// hashed label that crossed the wire.
pub fn label(session: &SessionSnapshot) -> String {
    label_of_id(session.id())
}

/// The same name from the identifier alone, for a row that is already gone. The identifier
/// carries its agent in front of the colon.
pub fn label_of_id(id: &str) -> String {
    let agent = id.split(':').next().unwrap_or(id);
    let agent: &str = AgentSource::named(agent).map_or(agent, |source| source.short_name());
    format!("{agent} · {id}")
}

/// What one event did to the rows beside landing on its own, in the order they
/// are told: the closed sessions its process pushed out, then why it
/// got no row, or what was decided about copies of its session. Nothing for an ordinary event.
pub fn arrival_notes(event: &EventEnvelope, change: &RowChange) -> Vec<String> {
    let mut notes: Vec<String> = change
        .rows_that_left_for(DepartureReason::ItsProcessNowRunsAnother)
        .into_iter()
        .map(|row| {
            format!(
                "{} · closed session dropped; its process now runs another",
                label(row)
            )
        })
        .collect();
    let Some(row) = &change.row else {
        notes.push(withheld_note(event, change.withheld));
        return notes;
    };
    match &change.note {
        Some(IngestNote::Continued { folded_own_row }) => {
            let in_background = event.client_kind == Some(SessionClientKind::Background);
            notes.push(continued_note(row, in_background, *folded_own_row));
        }
        Some(IngestNote::Released {
            copies,
            row_was_closed,
        }) => notes.push(release_note(row, copies.len(), *row_was_closed)),
        None if event.kind == EventKind::SessionStarted
            && event.started_as_copy
            && event.forked_from_session_id.is_none() =>
        {
            notes.push(unnamed_copy_note(row));
        }
        None => {}
    }
    notes
}

/// Why an event got no row (ADR-0005).
pub fn withheld_note(event: &EventEnvelope, withheld: Option<Withholding>) -> String {
    let label = label_of_id(&SessionSnapshot::id_for(event.source, &event.session_id));
    match withheld {
        Some(Withholding::EndedWithoutWorking) => {
            format!("{label} · background session ended without taking a turn; it never had a row")
        }
        Some(Withholding::EndedAfterItsRowWasDismissed) => {
            format!("{label} · a removed session reported its end; no row for it")
        }
        Some(Withholding::AnnouncedItself) | None => {
            format!("{label} · background session started; no row until it takes a turn")
        }
    }
}

/// A copy of the session joined its row — `in_background` when the copy runs in the
/// background — with the copy's own row folded in when it had one.
pub fn continued_note(
    session: &SessionSnapshot,
    in_background: bool,
    folded_own_row: bool,
) -> String {
    let place = if in_background {
        "in the background"
    } else {
        "in another process"
    };
    let folding = if folded_own_row {
        "; the copy's own row folded in"
    } else {
        ""
    };
    format!(
        "{} · continued {place} by a copy of the session{folding}",
        label(session)
    )
}

/// The copies that had joined the row are rows of their own again, or the copy that closed the
/// row had ended and the session itself works on.
pub fn release_note(session: &SessionSnapshot, copy_count: usize, row_was_closed: bool) -> String {
    let label = label(session);
    if row_was_closed {
        format!(
            "{label} · reopened: the copy that closed this row had ended, and the session itself works on"
        )
    } else if copy_count == 1 {
        format!("{label} · works on beside its copy; the copy is a row of its own from here on")
    } else {
        format!("{label} · works on beside its copies; they are rows of their own from here on")
    }
}

/// A session marked as a copy whose original the sender could not name.
pub fn unnamed_copy_note(session: &SessionSnapshot) -> String {
    format!(
        "{} · started as a copy of a session this app cannot name; a row of its own",
        label(session)
    )
}

/// Why a request became no event, safe to write into a local log: only the normalisation error
/// carries anything that came off the channel, and it sanitises that itself.
pub fn refusal(error: &HookIngressError) -> String {
    match error {
        HookIngressError::Capture(HookCaptureError::UnsupportedDeclaredEvent) => {
            "a hook name this app does not handle".to_owned()
        }
        HookIngressError::Capture(HookCaptureError::ExpectedJsonObject) => {
            "an event whose payload is not an object".to_owned()
        }
        HookIngressError::Normalization(error) => error.safe_description(),
        HookIngressError::UnsupportedSchemaVersion(version) => unspoken_version(*version),
    }
}

/// Why the engine took no event.
pub fn ingestion_refusal(error: &EventIngestionError) -> String {
    match error {
        EventIngestionError::UnsupportedSchemaVersion(version) => unspoken_version(*version),
    }
}

fn unspoken_version(version: i64) -> String {
    format!("an event in protocol version {version}, which this app does not speak")
}

/// The line about a refused event.
pub fn refused_note(source: AgentSource, refusal: &str) -> String {
    format!("{} · refused {refusal}", source.short_name())
}

/// What a fact read from a transcript is called in the log.
pub fn fact_name(fact: &TranscriptFact) -> String {
    match fact {
        TranscriptFact::CodexQuestionAsked { .. } => "Codex question opened".to_owned(),
        TranscriptFact::CodexQuestionAnswered { .. } => "Codex question answered".to_owned(),
        TranscriptFact::CodexTextSubmitted { .. } => "text submitted in Codex".to_owned(),
        TranscriptFact::CallStarted { kind, .. } => format!("{} call started", kind.name()),
        TranscriptFact::CallReturned { .. } => "call ended".to_owned(),
        TranscriptFact::CallFailed { .. } => "call failed".to_owned(),
        TranscriptFact::WorkEnded { .. } => "background work ended".to_owned(),
        TranscriptFact::TurnInterrupted { .. } => "turn interrupted".to_owned(),
        TranscriptFact::TurnRateLimited { .. } => "usage limit reached".to_owned(),
        TranscriptFact::TurnFailed { .. } => "turn failed".to_owned(),
    }
}

/// A fact read from a session's transcript and applied to its row.
pub fn transcript_fact_note(session: &SessionSnapshot, fact: &TranscriptFact) -> String {
    format!("{} · transcript · {}", label(session), fact_name(fact))
}

/// A fact read for a session this app does not have, thrown away. Named by the transcript's
/// session alone: there is no row to take the agent from.
pub fn refused_fact_note(session_id: &str, fact: &TranscriptFact) -> String {
    format!(
        "{session_id} · transcript · refused {} — no such session",
        fact_name(fact)
    )
}

/// A session's reading fault came or went. The detail comes only with a fault, from a read that
/// failed at a named step.
pub fn fault_note(
    session: &SessionSnapshot,
    fault: Option<MonitoringFault>,
    detail: Option<&str>,
) -> String {
    let name = label(session);
    match fault {
        Some(fault) => [
            Some(name.as_str()),
            Some(monitoring_fault_summary(fault)),
            detail,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
        None => format!("{name} · monitoring recovered"),
    }
}

/// The sessions a launch put back, of those the last one remembered.
pub fn restored_note(restored: usize, remembered: usize) -> String {
    format!("restored {restored} of {remembered} session(s) from the last launch")
}

/// A settings file that could not be read was kept under `name`, and a new one begun. Said out loud,
/// because the alternative is a person's settings apparently reset for no reason.
pub fn settings_kept_note(name: &str) -> String {
    format!("Settings · the settings file could not be read; kept as {name}")
}

/// An agent was found running that no hook has spoken for.
pub fn unheard_agent_note(row: &SessionSnapshot) -> String {
    format!("{} · agent running, nothing heard from it", label(row))
}

/// The process behind such a row is no longer among the live ones. The row is gone already.
pub fn withdrawn_note(id: &str) -> String {
    format!("{} · agent gone; row withdrawn", label_of_id(id))
}

/// The agent's process ended, and its session closed or its row went.
pub fn agent_end_note(end: &AgentEnd) -> String {
    match end {
        AgentEnd::Closed(session) => format!("{} · session closed", label(session)),
        AgentEnd::Withdrawn(row) => format!("{} · agent process ended", label(row)),
    }
}

/// An agent's desktop application quit, and the sessions it held closed with it.
pub fn desktop_app_closed_note(source: AgentSource, sessions: usize) -> String {
    format!(
        "{} · desktop app closed {sessions} session(s)",
        source.short_name()
    )
}

/// Claude Code's own record says the session waits for nobody any more (ADR-0010). The same shape
/// as the transcript's lines, because the two are read side by side.
pub fn dialog_gone_note(session: &SessionSnapshot) -> String {
    format!("{} · record · the dialog is gone", label(session))
}

/// A session nobody watches has been silent too long to be called working.
pub fn no_signal_note(session: &SessionSnapshot) -> String {
    format!("{} · no signal", label(session))
}

/// A person took a stopped session's row away.
pub fn removed_note(session: &SessionSnapshot) -> String {
    format!("{} · session removed", label(session))
}

/// An agent a person asked to end has ended, and its row went with it.
pub fn ended_as_asked_note(session: &SessionSnapshot) -> String {
    format!(
        "{} · its agent ended as asked; session removed",
        label(session)
    )
}

/// A person put out the beacon of a Codex chat that waited for an answer.
pub fn beacon_reset_note(session: &SessionSnapshot) -> String {
    format!("{} · Codex question beacon reset", label(session))
}

/// A session's terminal was found gone with its agent left behind (ADR-0013).
pub fn terminal_closed_note(session: &SessionSnapshot) -> String {
    format!(
        "{} · terminal closed; its agent hangs without it",
        label(session)
    )
}

/// The terminal showing a background session is gone, and a click now opens the session again.
pub fn viewer_gone_note(session: &SessionSnapshot) -> String {
    format!(
        "{} · its terminal is gone; a click now opens it with `claude attach`",
        label(session)
    )
}

/// A terminal was found showing a background session.
pub fn viewer_found_note(session: &SessionSnapshot) -> String {
    format!(
        "{} · on screen in the terminal that sent it to the background; a click goes there",
        label(session)
    )
}
