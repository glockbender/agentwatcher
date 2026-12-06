//! A row's age never moves backwards, whichever way the news arrives.
//!
//! It drives the row's timer and the retention clock, and both answer "how long since the
//! newest thing anybody heard" — not "how long since the last packet to arrive". Events do
//! arrive late and out of order, and a transcript read is late by design.
//!
//! The rule is written once per way into a row. This asks every one of them at once.

mod support;

use agent_watch_core::{ActivityKind, EventKind, Moment, SessionStateEngine, TranscriptFact};
use support::{claude_event, ingest, moment, seconds};

type Write = fn(&mut SessionStateEngine, Moment);

/// Every way a dated fact reaches a row. Named so a failure says which one.
const WRITES: [(&str, Write); 4] = [
    ("receive", |engine, at| {
        let mut event = claude_event("abc", EventKind::TurnCompleted, at);
        event.agent_process_id = Some(501);
        ingest(engine, &event);
    }),
    ("apply_fact", |engine, at| {
        let fact = TranscriptFact::CallStarted {
            activity_id: "late".to_owned(),
            kind: ActivityKind::Tool,
            at,
        };
        engine.apply_fact(&fact, "claude:abc");
    }),
    ("mark_observed", |engine, at| {
        engine.mark_observed(at, "claude:abc");
    }),
    ("mark_session_closed", |engine, at| {
        engine.mark_session_closed("claude:abc", at);
    }),
];

#[test]
fn no_way_into_the_engine_moves_a_rows_age_backwards() {
    let start = moment(4_000);
    let newest = start.after(seconds(600));
    let stale = start.after(seconds(60));

    for (name, write) in WRITES {
        let mut engine = SessionStateEngine::new();
        let mut started = claude_event("abc", EventKind::SessionStarted, start);
        started.agent_process_id = Some(501);
        ingest(&mut engine, &started);
        let mut turn = claude_event("abc", EventKind::TurnStarted, newest);
        turn.agent_process_id = Some(501);
        ingest(&mut engine, &turn);
        assert_eq!(
            engine
                .snapshot("claude:abc")
                .map(|row| row.last_observed_at),
            Some(newest),
            "{name}"
        );

        write(&mut engine, stale);

        assert_eq!(
            engine
                .snapshot("claude:abc")
                .map(|row| row.last_observed_at),
            Some(newest),
            "{name} took the row's age back to the late news it carried"
        );
    }
}
