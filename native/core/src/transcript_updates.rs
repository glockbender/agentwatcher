//! What a read of the sessions' transcripts changes: its updates given to the engine, in the one
//! order both apps keep.

use crate::engine::SessionStateEngine;
use crate::supervisor_log;
use crate::transcript_watcher::TranscriptUpdate;

/// What the reads found, given to the engine in Swift's order (`applyTranscript`): the facts,
/// then the newest record's age, the signals, the description, a remembered wait the file answered,
/// and last the fault, which with the wait alone may move a phase and is always set, so one that
/// cleared is cleared. True when a row changed.
/// The event log's lines for what was read go into `notes`.
pub fn apply(
    engine: &mut SessionStateEngine,
    updates: &[TranscriptUpdate],
    notes: &mut Vec<String>,
) -> bool {
    let mut changed = false;
    for update in updates {
        let id = update.session_id.as_str();
        // Every fact moves the age a row shows, so any fact is worth a redraw.
        changed |= !update.facts.is_empty();
        for fact in &update.facts {
            if let Some(row) = engine.apply_fact(fact, id) {
                notes.push(supervisor_log::transcript_fact_note(&row, fact));
            } else if engine.snapshot(id).is_none() {
                // Without this line an ending that arrived too late could not be told from one
                // that never came.
                notes.push(supervisor_log::refused_fact_note(id, fact));
            }
        }
        // After the facts: a fact is weighed against the age it has to be newer than.
        if let Some(at) = update.newest_record_at {
            changed |= engine.mark_observed(at, id).is_some();
        }
        changed |= engine.apply_signals(&update.signals, id).is_some();
        if let Some(description) = &update.description {
            changed |= engine.apply_description(description, id).is_some();
        }
        // On what the three above have just read out of the same file, as Swift's.
        if engine.remembered_waits_awaiting_evidence().contains_key(id)
            && let Some(waiting) = engine.confirm_remembered_wait(id, update.wait_evidence.as_ref())
        {
            changed = true;
            notes.push(format!(
                "{} · still waiting for you, as its transcript agrees",
                supervisor_log::label(&waiting)
            ));
        }
        if let Some(row) = engine.set_monitoring_fault(update.fault, id) {
            changed = true;
            let detail = update.fault_detail.as_deref();
            notes.push(supervisor_log::fault_note(&row, update.fault, detail));
        }
    }
    changed
}
