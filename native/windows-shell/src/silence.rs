//! "No signal" after a long silence: the core's `mark_unwatched_sessions_disconnected`, asked on
//! each tick of the widget's clock with the sessions whose end a watch on their process will tell.

use std::collections::BTreeSet;
use std::time::Duration;

use agent_watch_core::freshness::DEFAULT_DISCONNECT_AFTER;
use agent_watch_core::session_reach;
use agent_watch_core::{Moment, SessionSnapshot, SessionStateEngine};
use agent_watch_lookup::exit_watcher::ExitWatcher;

use crate::desktop_app;

/// The silence after which a session nobody watches says "no signal": the core's half hour. A
/// debug build takes `AGENT_WATCH_DISCONNECT_AFTER` in seconds instead, so a check need not wait
/// half an hour; a value that is not a whole number of seconds is no value.
pub fn threshold(debug: bool) -> Duration {
    debug
        .then(|| std::env::var("AGENT_WATCH_DISCONNECT_AFTER").ok())
        .flatten()
        .and_then(|seconds| seconds.parse::<u64>().ok())
        .map_or(DEFAULT_DISCONNECT_AFTER, Duration::from_secs)
}

/// Demotes the sessions silent for `after` whose process nobody watches, and answers with them.
///
/// The watched ones are Swift's `externallyWatchedSessionIDs`: those whose process is watched, and
/// the threads of Codex Desktop while the application itself is. A process the system would not
/// let us wait on is not watched.
pub fn mark_silent(
    engine: &mut SessionStateEngine,
    exits: &ExitWatcher,
    now: Moment,
    after: Duration,
) -> Vec<SessionSnapshot> {
    let app_is_watched = desktop_app::is_watched(exits);
    let watched: BTreeSet<String> = engine
        .snapshots()
        .iter()
        .filter(|(id, row)| {
            exits.watched_process(id).is_some()
                || (app_is_watched && session_reach::lives_in_its_app(row))
        })
        .map(|(id, _)| id.clone())
        .collect();
    engine.mark_unwatched_sessions_disconnected(now, after, &watched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::event::{EventEnvelope, EventKind};
    use agent_watch_core::session::SessionPhase;
    use agent_watch_core::wire::{AgentSource, SessionClientKind};
    use agent_watch_lookup::exit_watcher::Watch;

    /// A turn of a Codex session, and the identifier of the row the core keeps it under.
    fn turn(
        engine: &mut SessionStateEngine,
        session: &str,
        at: Moment,
        kind: Option<SessionClientKind>,
    ) -> String {
        let mut event = EventEnvelope::new(AgentSource::Codex, session, EventKind::TurnStarted, at);
        event.client_kind = kind;
        engine.receive(&event).expect("the engine takes a turn");
        SessionSnapshot::id_for(AgentSource::Codex, session)
    }

    fn phase(engine: &SessionStateEngine, id: &str) -> SessionPhase {
        engine.snapshot(id).expect("the session has a row").phase
    }

    #[test]
    fn a_long_silence_demotes_only_the_sessions_nobody_watches() {
        let heard = Moment::from_unix_seconds(1_700_000_000);
        let mut engine = SessionStateEngine::new();
        let cli = Some(SessionClientKind::Cli);
        let watched = turn(&mut engine, "watched", heard, cli);
        let processless = turn(&mut engine, "processless", heard, cli);
        let desktop = turn(
            &mut engine,
            "desktop",
            heard,
            Some(SessionClientKind::Desktop),
        );
        let exits = ExitWatcher::new(|_| {});
        let ours = i32::try_from(std::process::id()).expect("a process number fits");
        assert_eq!(exits.watch(&watched, ours), Watch::Watching);
        let working = phase(&engine, &watched);
        assert!(working.claims_work());

        let almost = heard.after(DEFAULT_DISCONNECT_AFTER.saturating_sub(Duration::from_secs(1)));
        assert!(mark_silent(&mut engine, &exits, almost, DEFAULT_DISCONNECT_AFTER).is_empty());

        let later = heard.after(DEFAULT_DISCONNECT_AFTER);
        let demoted: BTreeSet<String> =
            mark_silent(&mut engine, &exits, later, DEFAULT_DISCONNECT_AFTER)
                .iter()
                .map(|row| row.id().to_owned())
                .collect();
        assert_eq!(
            demoted,
            BTreeSet::from([desktop.clone(), processless.clone()])
        );
        assert_eq!(phase(&engine, &watched), working);
        assert_eq!(phase(&engine, &processless), SessionPhase::Disconnected);
        // Dated at the last thing heard: a timeout observes nothing.
        let row = engine.snapshot(&processless).expect("still a row");
        assert_eq!(row.last_observed_at, heard);

        // One event brings it straight back.
        turn(&mut engine, "processless", later, cli);
        assert!(phase(&engine, &processless).claims_work());
        // An end told after the demotion still closes the row.
        assert!(engine.mark_session_closed(&desktop, later).is_some());
        assert_eq!(phase(&engine, &desktop), SessionPhase::SessionClosed);
    }

    /// While the application is watched its threads are quiet, not lost: its end will be told.
    #[test]
    fn a_desktop_thread_is_watched_through_its_app() {
        let heard = Moment::from_unix_seconds(1_700_000_000);
        let mut engine = SessionStateEngine::new();
        let desktop = Some(SessionClientKind::Desktop);
        let thread = turn(&mut engine, "thread", heard, desktop);
        let terminal = turn(&mut engine, "terminal", heard, Some(SessionClientKind::Cli));
        let exits = ExitWatcher::new(|_| {});
        let ours = i32::try_from(std::process::id()).expect("a process number fits");
        assert_eq!(desktop_app::watch_process(&exits, ours), Watch::Watching);

        let later = heard.after(DEFAULT_DISCONNECT_AFTER);
        let demoted = mark_silent(&mut engine, &exits, later, DEFAULT_DISCONNECT_AFTER);
        let ids: Vec<&str> = demoted.iter().map(SessionSnapshot::id).collect();
        assert_eq!(ids, [terminal.as_str()]);
        assert!(phase(&engine, &thread).claims_work());
    }

    #[test]
    fn only_a_debug_build_takes_a_shorter_silence() {
        assert_eq!(threshold(false), DEFAULT_DISCONNECT_AFTER);
    }
}
