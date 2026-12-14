//! The transcript watcher's bookkeeping.
//!
//! The cases of `TranscriptWatcherTests` on the Swift side whose bookkeeping is done here,
//! under their names, and the rules they leave open; which case has no pair here is listed in
//! `docs/rust-core-reads.md`. The Swift cases read real files; here the test plays the caller
//! and answers each read handed out with what the file would have given — what one read finds
//! from given bytes is `transcript_watch`'s and tested there.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use agent_watch_core::history::RememberedWait;
use agent_watch_core::transcript_watch::{LOCATE_GRACE, LOCATE_RETRY_INTERVAL};
use agent_watch_core::transcript_watcher::{
    ReadJob, ReadKind, ReadRequest, ReadResult, TranscriptUpdate, TranscriptWatcher, WatcherStep,
};
use agent_watch_core::{
    AgentSource, AgentUsageLimits, Moment, MonitoringFault, RememberedWaitEvidence,
    SessionDescription, SessionMode, SessionPhase, SessionSnapshot, TranscriptFact,
    TranscriptSignals, UsageWindow,
};
use support::{moment, seconds, session_at_index};

type Watcher = TranscriptWatcher<String>;
type Steps = Vec<WatcherStep<String>>;

const INTERVAL: Duration = Duration::from_secs(3);

fn start() -> Moment {
    moment(1_788_574_197)
}

fn at(count: u64) -> Moment {
    start().after(seconds(count))
}

fn watcher() -> Watcher {
    TranscriptWatcher::new(Some(INTERVAL))
}

fn working() -> SessionSnapshot {
    session_at_index(
        0,
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Executing,
        start(),
    )
}

fn working_codex() -> SessionSnapshot {
    session_at_index(
        0,
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Executing,
        start(),
    )
}

/// Another session, last heard from an hour ago.
fn row(index: i64, source: AgentSource, phase: SessionPhase) -> SessionSnapshot {
    session_at_index(
        index,
        source,
        SessionMode::Unknown,
        phase,
        start().before(seconds(3_600)),
    )
}

fn in_phase(mut row: SessionSnapshot, phase: SessionPhase) -> SessionSnapshot {
    row.phase = phase;
    row
}

/// The same session as `working()`, in the state a restart leaves it in.
fn restored() -> SessionSnapshot {
    let mut row = in_phase(working(), SessionPhase::Disconnected);
    row.last_observed_at = start().before(seconds(3_600));
    row
}

fn continued(row: SessionSnapshot, copy: &str) -> SessionSnapshot {
    let mut row = row;
    row.continued_by = Some(vec![copy.to_owned()]);
    row
}

fn is_polling(watcher: &Watcher) -> bool {
    watcher.next_read_at().is_some() || watcher.is_read_under_way()
}

fn reads(steps: &Steps) -> Vec<ReadRequest<String>> {
    steps
        .iter()
        .filter_map(|step| match step {
            WatcherStep::Read(request) => Some(request.clone()),
            _ => None,
        })
        .collect()
}

/// The one read the steps start.
fn the_read(steps: &Steps) -> ReadRequest<String> {
    let mut reads = reads(steps);
    assert_eq!(reads.len(), 1, "one read in {steps:?}");
    reads.remove(0)
}

fn the_job(steps: &Steps) -> ReadJob<String> {
    let mut read = the_read(steps);
    assert_eq!(read.jobs.len(), 1, "one job in {read:?}");
    read.jobs.remove(0)
}

fn updates(steps: &Steps) -> Vec<TranscriptUpdate> {
    steps
        .iter()
        .filter_map(|step| match step {
            WatcherStep::Updates(updates) => Some(updates.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn facts(steps: &Steps) -> Vec<TranscriptFact> {
    updates(steps)
        .into_iter()
        .flat_map(|update| update.facts)
        .collect()
}

fn nothing_found(job: &ReadJob<String>) -> ReadResult<String> {
    ReadResult {
        session_id: job.session_id.clone(),
        file: None,
        offset: 0,
        facts: Vec::new(),
        fault: job
            .reports_not_found
            .then_some(MonitoringFault::TranscriptNotFound),
        fault_detail: None,
        newest_record_at: None,
        signals: TranscriptSignals::default(),
        codex_usage: None,
        description: None,
        wait_evidence: None,
    }
}

/// The file of the job's label, found or read up to `offset`.
fn found(job: &ReadJob<String>, offset: u64) -> ReadResult<String> {
    ReadResult {
        file: Some(format!("{}.jsonl", job.session_label)),
        offset,
        fault: None,
        ..nothing_found(job)
    }
}

fn unreadable(job: &ReadJob<String>) -> ReadResult<String> {
    ReadResult {
        fault: Some(MonitoringFault::TranscriptUnreadable),
        fault_detail: Some("open: NSCocoaErrorDomain 513".to_owned()),
        ..nothing_found(job)
    }
}

/// Polls at `now` and answers the read with `answer`, as the caller would.
fn poll_and_finish(
    watcher: &mut Watcher,
    now: Moment,
    answer: impl Fn(&ReadJob<String>) -> ReadResult<String>,
) -> Steps {
    let read = the_read(&watcher.poll(now));
    let results = read.jobs.iter().map(answer).collect();
    watcher.finish(read.generation, results, now)
}

fn quota(used: f64, observed_at: Moment) -> AgentUsageLimits {
    AgentUsageLimits {
        source: AgentSource::Codex,
        five_hour: Some(UsageWindow {
            used_percentage: used,
            resets_at: None,
        }),
        seven_day: None,
        observed_at,
    }
}

fn used(watcher: &Watcher) -> Option<f64> {
    watcher
        .default_codex_usage()
        .and_then(|usage| usage.five_hour.as_ref())
        .map(|window| window.used_percentage)
}

#[test]
fn it_reads_only_what_arrives_after_it_starts_watching() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());

    let first = the_job(&watcher.poll(start()));
    assert_eq!(first.file, None, "the file is looked for first");
    assert_eq!(first.live_since, Some(start()));
    let steps = watcher.finish(0, vec![found(&first, 120)], start());
    assert!(
        facts(&steps).is_empty(),
        "everything already in the file is history"
    );

    let second = the_job(&watcher.poll(at(3)));
    assert_eq!(second.file.as_deref(), Some("session-0.jsonl"));
    assert_eq!(
        second.offset, 120,
        "read from where the first read left off"
    );
}

#[test]
fn a_row_continued_by_a_copy_is_read_from_the_copys_transcript() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 120));

    watcher.update(vec![continued(working(), "copy")], at(1));
    let switched = the_job(&watcher.poll(at(3)));

    assert_eq!(switched.session_label, "copy");
    assert_eq!(
        switched.file, None,
        "the copy's file is looked for, and read from its end"
    );
    assert_eq!(switched.live_since, Some(at(1)));
}

#[test]
fn a_read_in_flight_when_the_row_is_continued_does_not_stamp_the_old_file_on_the_new_watch() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    let read = the_read(&watcher.poll(start()));

    watcher.update(vec![continued(working(), "copy")], at(1));
    let old = read.jobs.first().expect("the old file's job");
    let steps = watcher.finish(read.generation, vec![found(old, 120)], at(1));

    assert!(
        updates(&steps).is_empty(),
        "the old watch's result belongs to nobody"
    );
    assert_eq!(watcher.transcript_file(working().id()), None);
    let next = the_job(&watcher.poll(at(3)));
    assert_eq!(next.session_label, "copy");
    assert_eq!(next.file, None);
}

fn question_at_stop(file_already_located: bool) {
    let mut watcher = watcher();
    watcher.note_hook(start(), start());
    watcher.update(vec![working_codex()], start());
    if file_already_located {
        poll_and_finish(&mut watcher, start(), |job| found(job, 300));
    }

    let stopped = in_phase(working_codex(), SessionPhase::Completed);
    watcher.note_hook(at(2), at(2));
    watcher.update(vec![stopped.clone()], at(2));
    assert!(
        watcher.next_read_at().is_some(),
        "a Codex turn gets one read after its Stop"
    );

    let last = the_job(&watcher.poll(at(3)));
    assert!(last.is_final_read);
    watcher.finish(0, vec![found(&last, 400)], at(3));

    let mut pending = stopped.clone();
    pending.set_pending_codex_questions(Some(BTreeMap::from([("q".to_owned(), at(1))])));
    watcher.update(vec![pending], at(3));
    assert!(is_polling(&watcher), "an open question keeps the row read");

    watcher.update(vec![stopped], at(4));
    assert!(
        !is_polling(&watcher),
        "answered, the finished row is read no more"
    );
}

#[test]
fn codex_stop_before_first_read_still_shows_the_question_and_reads_its_reply() {
    question_at_stop(false);
}

#[test]
fn codex_stop_between_reads_still_shows_the_question_and_reads_its_reply() {
    question_at_stop(true);
}

#[test]
fn codex_stop_during_a_read_still_schedules_one_last_attempt_for_a_missing_file() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    let read = the_read(&watcher.poll(start()));
    let stopped = in_phase(working_codex(), SessionPhase::Completed);
    watcher.update(vec![stopped.clone()], start());
    let job = read.jobs.first().expect("the job");
    watcher.finish(read.generation, vec![nothing_found(job)], start());
    assert!(watcher.next_read_at().is_some());

    // The first look failed; the last attempt is allowed inside the usual minute.
    let last = the_job(&watcher.poll(at(3)));
    assert!(last.is_final_read);
    assert_eq!(last.file, None);
    let steps = watcher.finish(read.generation, vec![nothing_found(&last)], at(3));

    assert_eq!(
        updates(&steps)
            .iter()
            .map(|update| update.session_id.clone())
            .collect::<Vec<_>>(),
        [stopped.id().to_owned()]
    );
    assert!(!is_polling(&watcher));
    watcher.update(vec![stopped], at(4));
    assert_eq!(watcher.next_read_at(), None);
}

/// Each read's signals add to what the session said before: a field a read is silent about
/// keeps what an earlier read found.
#[test]
fn claude_context_is_read_on_discovery_and_after_the_next_reply() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    let opening = TranscriptSignals {
        git_branch: Some("survey-foundation".to_owned()),
        context_input_tokens: Some(5_002),
        ..TranscriptSignals::default()
    };
    let initial = poll_and_finish(&mut watcher, start(), |job| ReadResult {
        signals: opening.clone(),
        ..found(job, 100)
    });
    assert_eq!(
        updates(&initial)
            .first()
            .map(|update| update.signals.clone()),
        Some(opening)
    );

    let next = poll_and_finish(&mut watcher, at(3), |job| ReadResult {
        signals: TranscriptSignals {
            model_name: Some("gpt-5.6-terra".to_owned()),
            context_input_tokens: Some(5_701),
            ..TranscriptSignals::default()
        },
        ..found(job, 200)
    });
    let signals = updates(&next)
        .first()
        .map(|update| update.signals.clone())
        .expect("an update");
    assert_eq!(signals.context_input_tokens, Some(5_701));
    assert_eq!(signals.model_name.as_deref(), Some("gpt-5.6-terra"));
    assert_eq!(
        signals.git_branch.as_deref(),
        Some("survey-foundation"),
        "the opening was read a poll ago and is not read again"
    );
}

#[test]
fn default_codex_quota_comes_from_live_reads_and_clears_when_reading_stops() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());

    poll_and_finish(&mut watcher, start(), |job| ReadResult {
        codex_usage: Some(quota(23.0, at(2))),
        ..found(job, 100)
    });
    assert_eq!(used(&watcher), Some(23.0));

    poll_and_finish(&mut watcher, at(3), |job| ReadResult {
        codex_usage: Some(quota(41.0, at(3))),
        ..found(job, 200)
    });
    poll_and_finish(&mut watcher, at(6), |job| ReadResult {
        codex_usage: Some(quota(9.0, at(1))),
        ..found(job, 300)
    });
    assert_eq!(
        used(&watcher),
        Some(41.0),
        "an older reading does not replace a newer one"
    );

    watcher.set_poll_interval(None, at(7));
    assert_eq!(used(&watcher), None);
}

#[test]
fn restoring_an_observed_codex_chat_reads_quota_before_the_menu_is_enabled() {
    let mut watcher = watcher();
    let row = in_phase(working_codex(), SessionPhase::Disconnected);
    watcher.update(vec![row.clone()], start());

    let catch_up = watcher.catch_up(std::slice::from_ref(&row), &BTreeMap::new(), start());
    let read = the_read(&catch_up.steps);
    assert_eq!(read.kind, ReadKind::CatchUp);
    let job = read.jobs.first().expect("the job");
    watcher.finish(
        read.generation,
        vec![ReadResult {
            codex_usage: Some(quota(23.0, at(2))),
            ..found(job, 100)
        }],
        start(),
    );
    assert_eq!(used(&watcher), Some(23.0));
    assert!(!is_polling(&watcher));

    watcher.set_poll_interval(None, at(1));
    assert_eq!(used(&watcher), None);

    let steps = watcher.set_poll_interval(Some(Duration::from_secs(10)), at(2));
    let read = the_read(&steps);
    assert_eq!(
        read.kind,
        ReadKind::CatchUp,
        "reading resumes for the idle Codex transcript"
    );
    let job = read.jobs.first().expect("the job");
    watcher.finish(
        read.generation,
        vec![ReadResult {
            codex_usage: Some(quota(23.0, at(2))),
            ..found(job, 100)
        }],
        at(2),
    );
    assert_eq!(used(&watcher), Some(23.0));
    assert!(!is_polling(&watcher));
}

#[test]
fn a_session_with_no_transcript_is_reported_only_once_its_grace_has_passed() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());

    let early = poll_and_finish(&mut watcher, start(), nothing_found);
    assert_eq!(
        updates(&early).first().and_then(|update| update.fault),
        None,
        "a session this young has no file yet, and that is normal"
    );

    // Past the grace, and past the back-off that keeps a hopeless scan off every tick.
    let late = poll_and_finish(
        &mut watcher,
        start().after(LOCATE_GRACE + LOCATE_RETRY_INTERVAL),
        nothing_found,
    );
    assert_eq!(
        updates(&late).first().and_then(|update| update.fault),
        Some(MonitoringFault::TranscriptNotFound)
    );
}

/// The grace is counted from when the row began to be watched, to the second.
#[test]
fn the_grace_ends_exactly_thirty_seconds_after_watching_began() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), nothing_found);

    let short = the_job(&watcher.poll(start().after(LOCATE_RETRY_INTERVAL)));
    assert!(short.reports_not_found, "a minute is past the grace");

    let mut young = TranscriptWatcher::<String>::new(Some(INTERVAL));
    young.update(vec![working()], start());
    let before = young
        .clone()
        .poll(start().after(LOCATE_GRACE).before(seconds(1)));
    assert!(!the_job(&before).reports_not_found);
    let exactly = young.poll(start().after(LOCATE_GRACE));
    assert!(the_job(&exactly).reports_not_found);
}

#[test]
fn a_file_that_cannot_be_read_is_not_searched_for_again_on_the_next_tick() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), unreadable);

    let next_tick = watcher.poll(at(5));
    assert!(reads(&next_tick).is_empty(), "the minute's back-off holds");

    let recovered = poll_and_finish(&mut watcher, start().after(LOCATE_RETRY_INTERVAL), |job| {
        found(job, 100)
    });
    assert_eq!(
        updates(&recovered).first().and_then(|update| update.fault),
        None,
        "the minute is up and the file reads again"
    );
}

#[test]
fn a_session_nobody_is_reading_is_not_also_reported_as_silent() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    let failed = poll_and_finish(&mut watcher, start(), unreadable);
    assert_eq!(
        updates(&failed).first().and_then(|update| update.fault),
        Some(MonitoringFault::TranscriptUnreadable)
    );

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let tried_again = poll_and_finish(&mut watcher, start().after(silence), unreadable);
    assert_eq!(
        updates(&tried_again)
            .first()
            .and_then(|update| update.fault),
        Some(MonitoringFault::TranscriptUnreadable)
    );

    let between = watcher.poll(start().after(silence).after(seconds(5)));
    assert!(reads(&between).is_empty());
    assert!(
        updates(&between).is_empty(),
        "nobody listening is not silence"
    );
}

#[test]
fn silence_nothing_accounts_for_is_reported() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let steps = poll_and_finish(&mut watcher, start().after(silence), |job| found(job, 100));

    assert_eq!(
        updates(&steps).first().and_then(|update| update.fault),
        Some(MonitoringFault::UnexplainedSilence)
    );
}

#[test]
fn a_growing_file_is_not_a_silent_session() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let steps = poll_and_finish(&mut watcher, start().after(silence), |job| ReadResult {
        newest_record_at: Some(at(63)),
        ..found(job, 200)
    });

    let update = updates(&steps).first().cloned().expect("an update");
    assert!(update.facts.is_empty(), "nothing in that line is a fact");
    assert_eq!(update.newest_record_at, Some(at(63)));
    assert_eq!(
        update.fault, None,
        "a file still being written to is not silence"
    );
}

/// Silence is judged at the moment the read started: a read that came back late does not make
/// a session silent that was not when it was read.
#[test]
fn silence_is_judged_when_the_read_started() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;

    let read = the_read(&watcher.poll(start().after(silence).before(seconds(1))));
    let job = read.jobs.first().expect("the job");
    let steps = watcher.finish(
        read.generation,
        vec![found(job, 100)],
        start().after(silence),
    );

    assert_eq!(
        updates(&steps).first().and_then(|update| update.fault),
        None
    );
}

#[test]
fn the_timer_runs_only_while_some_session_claims_to_be_working() {
    let mut watcher = watcher();
    assert!(!is_polling(&watcher));

    watcher.update(vec![working()], start());
    assert!(is_polling(&watcher));

    let steps = watcher.update(vec![in_phase(working(), SessionPhase::Completed)], start());
    assert!(!is_polling(&watcher));
    assert_eq!(steps, [WatcherStep::StopTimer]);
}

/// The generation of the timer the steps armed, as the caller learns it.
fn armed(steps: &Steps) -> u64 {
    steps
        .iter()
        .find_map(|step| match step {
            WatcherStep::StartTimer { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("a timer is armed")
}

#[test]
fn a_tick_during_a_read_still_leaves_the_next_read_scheduled() {
    let mut watcher = watcher();
    let generation = armed(&watcher.update(vec![working()], start()));
    let read = the_read(&watcher.poll(start()));

    let fired = watcher.timer_fired(generation, start());
    assert!(fired.is_empty(), "the read under way is the read");
    assert!(
        is_polling(&watcher),
        "a read in flight is reading, whatever the timer holds"
    );

    let job = read.jobs.first().expect("the job");
    let finished = watcher.finish(read.generation, vec![found(job, 100)], start());

    // The spent timer is gone: the read's end arms a new one even for the moment it held.
    armed(&finished);
    assert_eq!(watcher.next_read_at(), Some(at(6)));
}

#[test]
fn a_hook_brings_the_next_read_forward_of_the_idle_deadline() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    let deadline = watcher.next_read_at().expect("a read is due");
    assert_eq!(deadline, at(6), "twice the interval with nothing heard");

    let steps = watcher.note_hook(at(4), at(4));

    let brought = at(4).after(Duration::from_millis(500));
    assert_eq!(watcher.next_read_at(), Some(brought));
    assert!(brought < deadline);
    assert!(steps.contains(&WatcherStep::StartTimer {
        at: brought,
        generation: 2,
    }));
}

#[test]
fn turning_reading_off_stops_the_timer_and_clears_what_it_had_reported() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    assert!(is_polling(&watcher));

    let steps = watcher.set_poll_interval(None, at(1));

    assert!(!is_polling(&watcher));
    assert!(steps.contains(&WatcherStep::StopTimer));
    let cleared = updates(&steps);
    assert_eq!(cleared.len(), 1);
    assert_eq!(
        cleared.first().and_then(|update| update.fault),
        None,
        "a warning left by a reader that has stopped is a claim about nobody"
    );
}

#[test]
fn a_queued_timer_cannot_read_after_switching_off() {
    let mut watcher = watcher();
    let generation = armed(&watcher.update(vec![working()], start()));

    watcher.set_poll_interval(None, at(1));
    watcher.update(vec![working()], at(1));
    let fired = watcher.timer_fired(generation, at(6));

    assert!(fired.is_empty());
    assert!(!watcher.is_read_under_way());
    assert_eq!(watcher.transcript_file(working().id()), None);
}

#[test]
fn a_read_from_before_switching_off_cannot_update_the_same_row_when_reenabled() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let old = the_read(&watcher.poll(at(3)));
    let off = watcher.set_poll_interval(None, at(4));
    assert!(off.contains(&WatcherStep::CancelRead));
    watcher.set_poll_interval(Some(INTERVAL), at(4));
    let job = old.jobs.first().expect("the job");
    let late = watcher.finish(old.generation, vec![found(job, 200)], at(5));

    assert_eq!(watcher.transcript_file(working().id()), None);
    assert!(updates(&late).is_empty());
    poll_and_finish(&mut watcher, at(6), |job| found(job, 300));
    assert_eq!(
        watcher.transcript_file(working().id()).map(String::as_str),
        Some("session-0.jsonl")
    );
}

#[test]
fn changing_profiles_retries_a_cancelled_catch_up_for_an_idle_row() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let catch_up = watcher.catch_up(std::slice::from_ref(&row), &BTreeMap::new(), start());
    assert_eq!(catch_up.taken.iter().collect::<Vec<_>>(), [row.id()]);
    let old = the_read(&catch_up.steps);

    let changed = watcher.folders_changed(at(1), |_, _| true);
    assert!(changed.contains(&WatcherStep::CancelRead));
    let old_job = old.jobs.first().expect("the job");
    let retried = watcher.finish(old.generation, vec![found(old_job, 100)], at(1));
    let retry = the_read(&retried);
    assert_eq!(retry.kind, ReadKind::CatchUp);

    let job = retry.jobs.first().expect("the job");
    let steps = watcher.finish(
        retry.generation,
        vec![ReadResult {
            newest_record_at: Some(moment(4_800)),
            ..found(job, 100)
        }],
        at(1),
    );

    assert!(watcher.transcript_file(row.id()).is_some());
    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.session_id, row.id());
    assert_eq!(update.newest_record_at, Some(moment(4_800)));
    assert!(!is_polling(&watcher));
}

/// A cancelled catch-up for a row that moved on is not asked again; a wait it carried is
/// answered with nothing, so the caller settles it.
#[test]
fn a_cancelled_catch_up_for_a_row_that_moved_on_answers_its_wait_with_nothing() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let wait = RememberedWait {
        dialogs: Vec::new(),
        observed_at: start(),
        codex_questions: BTreeMap::new(),
    };
    let catch_up = watcher.catch_up(
        std::slice::from_ref(&row),
        &BTreeMap::from([(row.id().to_owned(), wait)]),
        start(),
    );
    let old = the_read(&catch_up.steps);
    assert!(
        old.jobs
            .first()
            .is_some_and(|job| job.remembered_wait.is_some())
    );

    watcher.folders_changed(at(1), |_, _| true);
    watcher.update(vec![continued(row.clone(), "copy")], at(1));
    let steps = watcher.finish(old.generation, Vec::new(), at(1));

    assert!(reads(&steps).is_empty());
    let unanswered = updates(&steps);
    assert_eq!(unanswered.len(), 1);
    assert_eq!(
        unanswered
            .first()
            .and_then(|update| update.wait_evidence.clone()),
        None
    );
}

#[test]
fn changing_profiles_rearms_a_cancelled_final_codex_read() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let stopped = in_phase(working_codex(), SessionPhase::Completed);
    watcher.update(vec![stopped], at(1));
    let old = the_read(&watcher.poll(at(1)));
    watcher.folders_changed(at(2), |_, _| true);
    watcher.finish(old.generation, Vec::new(), at(2));

    assert!(watcher.next_read_at().is_some());
    let last = the_job(&watcher.poll(at(3)));
    assert!(last.is_final_read);
    watcher.finish(old.generation + 1, vec![found(&last, 200)], at(3));
    assert_eq!(watcher.next_read_at(), None);
}

#[test]
fn removing_folder_invalidates_its_located_file() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    assert!(watcher.transcript_file(working().id()).is_some());

    watcher.folders_changed(at(1), |_, _| false);

    assert_eq!(watcher.transcript_file(working().id()), None);
    let job = the_job(&watcher.poll(at(3)));
    assert_eq!(
        job.file, None,
        "looked for again, under the folders listed now"
    );
    assert_eq!(job.live_since, Some(at(1)));
}

/// A file still listed keeps its place; a row still looking may look at once.
#[test]
fn a_folder_change_keeps_a_listed_file_and_lets_a_waiting_search_run() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    watcher.folders_changed(at(1), |_, _| true);
    let job = the_job(&watcher.poll(at(3)));
    assert_eq!(job.offset, 100);
    assert_eq!(job.file.as_deref(), Some("session-0.jsonl"));

    let mut looking = TranscriptWatcher::<String>::new(Some(INTERVAL));
    looking.update(vec![working()], start());
    poll_and_finish(&mut looking, start(), nothing_found);
    assert!(
        reads(&looking.poll(at(5))).is_empty(),
        "the minute's back-off"
    );
    looking.folders_changed(at(6), |_, _| true);
    assert!(
        !reads(&looking.poll(at(6))).is_empty(),
        "new folders are worth a look now"
    );
}

#[test]
fn catching_up_is_declined_while_reading_is_turned_off() {
    let mut watcher = TranscriptWatcher::<String>::new(None);

    let asked = watcher.catch_up(&[restored()], &BTreeMap::new(), start());

    assert!(
        asked.taken.is_empty(),
        "no session was read, so none is claimed to have been"
    );
    assert!(
        asked.steps.is_empty(),
        "and nothing is reported about a file nobody opened"
    );
}

#[test]
fn a_catch_up_declined_while_another_read_runs_is_asked_again_when_it_ends() {
    let mut watcher = watcher();
    let restored_row = restored();
    let found_row = in_phase(
        session_at_index(
            1,
            AgentSource::Claude,
            SessionMode::Unknown,
            SessionPhase::Disconnected,
            start().before(seconds(3_600)),
        ),
        SessionPhase::Disconnected,
    );
    watcher.update(vec![restored_row.clone(), found_row.clone()], start());

    let first = watcher.catch_up(
        std::slice::from_ref(&restored_row),
        &BTreeMap::new(),
        start(),
    );
    assert_eq!(first.taken.iter().collect::<Vec<_>>(), [restored_row.id()]);
    let declined = watcher.catch_up(std::slice::from_ref(&found_row), &BTreeMap::new(), start());
    assert!(declined.taken.is_empty(), "a read is running");

    let read = the_read(&first.steps);
    let job = read.jobs.first().expect("the job");
    let ended = watcher.finish(read.generation, vec![found(job, 100)], start());
    let again = the_read(&ended);
    assert_eq!(again.kind, ReadKind::CatchUp);
    let job = again.jobs.first().expect("the job");
    assert_eq!(job.session_id, found_row.id());
    assert_eq!(job.remembered_wait, None, "the waits are not kept");
    let steps = watcher.finish(again.generation, vec![found(job, 50)], start());
    assert_eq!(
        updates(&steps)
            .iter()
            .map(|update| update.session_id.clone())
            .collect::<Vec<_>>(),
        [found_row.id().to_owned()]
    );
}

#[test]
fn catching_up_leaves_the_reader_at_the_end_of_the_file() {
    let mut watcher = watcher();
    let catch_up = watcher.catch_up(&[restored()], &BTreeMap::new(), start());
    let read = the_read(&catch_up.steps);
    let job = read.jobs.first().expect("the job");
    watcher.finish(read.generation, vec![found(job, 120)], start());

    watcher.update(vec![working()], at(1));
    let next = the_job(&watcher.poll(at(1)));

    assert_eq!(next.offset, 120);
    assert_eq!(next.file.as_deref(), Some("session-0.jsonl"));
}

#[test]
fn catching_up_takes_the_age_from_the_file_and_no_fact_from_it() {
    let mut watcher = watcher();
    let catch_up = watcher.catch_up(&[restored()], &BTreeMap::new(), start());
    let read = the_read(&catch_up.steps);
    assert_eq!(
        read.kind,
        ReadKind::CatchUp,
        "the file is dated, not read for facts"
    );
    let job = read.jobs.first().expect("the job");
    assert!(
        !job.reports_not_found,
        "a session from a previous launch is nothing to complain about"
    );
    assert_eq!(job.live_since, None);

    let steps = watcher.finish(
        read.generation,
        vec![ReadResult {
            newest_record_at: Some(moment(4_800)),
            ..found(job, 120)
        }],
        start(),
    );

    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.newest_record_at, Some(moment(4_800)));
    assert_eq!(update.fault, None);
}

/// A row already watched is not caught up: its file is read on the timer.
#[test]
fn a_row_already_watched_is_not_caught_up() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let asked = watcher.catch_up(&[working()], &BTreeMap::new(), at(1));

    assert!(asked.taken.is_empty());
    assert!(asked.steps.is_empty());
}

#[test]
fn an_ordinary_poll_does_not_read_the_tail_for_a_description() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());

    let read = the_read(&watcher.poll(start()));

    assert_eq!(read.kind, ReadKind::Live);
}

/// One read at a time: a poll while a read runs hands out nothing and schedules nothing.
#[test]
fn a_poll_during_a_read_does_nothing() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    let _ = watcher.poll(start());

    assert!(watcher.poll(at(1)).is_empty());
}

#[test]
fn stopping_forgets_every_row() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    let _ = watcher.poll(at(3));

    let steps = watcher.stop(at(4));

    assert!(steps.contains(&WatcherStep::CancelRead));
    assert!(steps.contains(&WatcherStep::StopTimer));
    assert_eq!(watcher.transcript_file(working().id()), None);
    assert!(watcher.poll(at(5)).is_empty());
}

/// The rows are kept while reading is off, and read once it is on.
#[test]
fn rows_given_while_reading_is_off_are_read_once_it_is_on() {
    let mut watcher = TranscriptWatcher::<String>::new(None);
    assert!(watcher.update(vec![working()], start()).is_empty());
    assert!(!is_polling(&watcher));

    armed(&watcher.set_poll_interval(Some(INTERVAL), at(1)));
    assert_eq!(the_job(&watcher.poll(at(1))).session_id, working().id());
}

#[test]
fn a_poll_while_reading_is_off_does_nothing() {
    let mut watcher = TranscriptWatcher::<String>::new(None);
    watcher.update(vec![working()], start());

    assert!(watcher.poll(start()).is_empty());
    assert!(!watcher.is_read_under_way());
}

#[test]
fn a_row_that_leaves_the_list_is_looked_for_afresh_when_it_returns() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    watcher.update(Vec::new(), at(1));
    assert_eq!(watcher.transcript_file(working().id()), None);

    watcher.update(vec![working()], at(2));
    let job = the_job(&watcher.poll(at(2)));
    assert_eq!(job.file, None);
    assert_eq!(job.live_since, Some(at(2)));
}

/// The read after Stop is owed only to a turn that was being read when it stopped.
#[test]
fn a_codex_row_no_longer_read_before_its_stop_gets_no_last_read() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    watcher.update(
        vec![in_phase(working_codex(), SessionPhase::Disconnected)],
        at(1),
    );
    watcher.update(
        vec![in_phase(working_codex(), SessionPhase::Completed)],
        at(2),
    );

    assert!(!is_polling(&watcher));
}

/// A Stop that comes together with a copy taking the row over owes the old file nothing.
#[test]
fn a_codex_stop_continued_by_a_copy_gets_no_last_read_of_the_old_file() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let stopped = in_phase(working_codex(), SessionPhase::Completed);
    watcher.update(vec![continued(stopped, "copy")], at(1));

    assert!(!is_polling(&watcher));
}

/// A last read cancelled after the row moved to a copy is not owed to the copy.
#[test]
fn a_cancelled_last_read_is_not_owed_to_the_copy_that_continued_the_row() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    let stopped = in_phase(working_codex(), SessionPhase::Completed);
    watcher.update(vec![stopped.clone()], at(1));
    let old = the_read(&watcher.poll(at(1)));
    assert!(old.jobs.first().is_some_and(|job| job.is_final_read));

    watcher.folders_changed(at(2), |_, _| true);
    let mut asking = continued(stopped.clone(), "copy");
    asking.set_pending_codex_questions(Some(BTreeMap::from([("q".to_owned(), at(2))])));
    watcher.update(vec![asking], at(2));
    watcher.finish(old.generation, Vec::new(), at(2));
    watcher.update(vec![continued(stopped, "copy")], at(3));

    assert!(!is_polling(&watcher));
}

/// A file outside the folders now is looked for again, and the read owed after Stop stays owed.
#[test]
fn a_folder_change_keeps_the_last_read_owed_after_a_stop() {
    let mut watcher = watcher();
    watcher.update(vec![working_codex()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    watcher.folders_changed(at(1), |_, _| false);
    watcher.update(
        vec![in_phase(working_codex(), SessionPhase::Completed)],
        at(2),
    );

    let last = the_job(&watcher.poll(at(3)));
    assert!(last.is_final_read);
    assert_eq!(last.file, None);
}

/// Switching on asks only the Codex rows at rest: a working one is read on the timer, a closed
/// one never.
#[test]
fn switching_on_catches_up_only_codex_rows_at_rest() {
    let mut watcher = TranscriptWatcher::<String>::new(None);
    let closed = row(1, AgentSource::Codex, SessionPhase::SessionClosed);
    let claude = row(2, AgentSource::Claude, SessionPhase::Disconnected);
    let resting = row(3, AgentSource::Codex, SessionPhase::Disconnected);
    watcher.update(vec![closed, claude, resting.clone()], start());

    let read = the_read(&watcher.set_poll_interval(Some(INTERVAL), at(1)));

    assert_eq!(read.kind, ReadKind::CatchUp);
    assert_eq!(
        read.jobs
            .iter()
            .map(|job| job.session_id.clone())
            .collect::<Vec<_>>(),
        [resting.id().to_owned()]
    );
}

fn declined_then(reset: impl Fn(&mut Watcher)) {
    let mut watcher = watcher();
    let resting = row(1, AgentSource::Claude, SessionPhase::Disconnected);
    watcher.update(vec![working(), resting.clone()], start());
    let read = the_read(&watcher.poll(start()));
    let declined = watcher.catch_up(std::slice::from_ref(&resting), &BTreeMap::new(), start());
    assert!(declined.taken.is_empty());

    reset(&mut watcher);
    watcher.update(vec![working(), resting], at(2));
    // The cancelled read is under way until it comes back.
    let steps = watcher.finish(read.generation, Vec::new(), at(2));

    assert!(reads(&steps).is_empty(), "the declined row was forgotten");
}

#[test]
fn stopping_forgets_a_declined_catch_up() {
    declined_then(|watcher| {
        watcher.stop(at(1));
    });
}

#[test]
fn switching_off_forgets_a_declined_catch_up() {
    declined_then(|watcher| {
        watcher.set_poll_interval(None, at(1));
        watcher.set_poll_interval(Some(INTERVAL), at(1));
    });
}

/// Rows declined during a read that was then cancelled are asked again as it ends, and only they.
#[test]
fn a_catch_up_declined_during_a_cancelled_read_is_asked_again() {
    let mut watcher = watcher();
    let declined_row = row(1, AgentSource::Claude, SessionPhase::Disconnected);
    let other = row(2, AgentSource::Claude, SessionPhase::Disconnected);
    watcher.update(vec![working(), declined_row.clone(), other], start());
    let read = the_read(&watcher.poll(start()));
    watcher.catch_up(
        std::slice::from_ref(&declined_row),
        &BTreeMap::new(),
        start(),
    );

    watcher.folders_changed(at(1), |_, _| true);
    let again = the_read(&watcher.finish(read.generation, Vec::new(), at(1)));

    assert_eq!(again.kind, ReadKind::CatchUp);
    assert_eq!(
        again
            .jobs
            .iter()
            .map(|job| job.session_id.clone())
            .collect::<Vec<_>>(),
        [declined_row.id().to_owned()]
    );
}

fn remembered() -> RememberedWait {
    RememberedWait {
        dialogs: Vec::new(),
        observed_at: start(),
        codex_questions: BTreeMap::new(),
    }
}

#[test]
fn a_retried_catch_up_still_asks_about_the_wait() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let old = the_read(
        &watcher
            .catch_up(
                std::slice::from_ref(&row),
                &BTreeMap::from([(row.id().to_owned(), remembered())]),
                start(),
            )
            .steps,
    );

    watcher.folders_changed(at(1), |_, _| true);
    let retry = the_job(&watcher.finish(old.generation, Vec::new(), at(1)));

    assert_eq!(retry.remembered_wait, Some(remembered()));
}

/// A row that left and came back working has a new watch: the old catch-up is not its own.
#[test]
fn a_cancelled_catch_up_is_not_asked_again_for_a_row_watched_anew() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let old = the_read(
        &watcher
            .catch_up(
                std::slice::from_ref(&row),
                &BTreeMap::from([(row.id().to_owned(), remembered())]),
                start(),
            )
            .steps,
    );

    watcher.update(Vec::new(), at(1));
    watcher.update(vec![working()], at(1));
    watcher.folders_changed(at(1), |_, _| true);
    let steps = watcher.finish(old.generation, Vec::new(), at(2));

    assert!(reads(&steps).is_empty());
    assert_eq!(
        updates(&steps).len(),
        1,
        "the wait is answered with nothing"
    );
    assert!(is_polling(&watcher), "the new watch is read on the timer");
}

/// A read that ends after reading was switched off says nothing, not even about its wait.
#[test]
fn a_read_that_ends_after_switching_off_says_nothing() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let read = the_read(
        &watcher
            .catch_up(
                std::slice::from_ref(&row),
                &BTreeMap::from([(row.id().to_owned(), remembered())]),
                start(),
            )
            .steps,
    );

    watcher.set_poll_interval(None, at(1));
    let job = read.jobs.first().expect("the job");
    let steps = watcher.finish(read.generation, vec![found(job, 100)], at(2));

    assert!(steps.is_empty());
}

#[test]
fn a_timer_replaced_by_another_does_not_read() {
    let mut watcher = watcher();
    let first = armed(&watcher.update(vec![working()], start()));
    let second = armed(&watcher.note_hook(at(1), at(1)));
    assert_ne!(first, second);

    assert!(watcher.timer_fired(first, at(1)).is_empty());
    assert!(!watcher.is_read_under_way());
    assert_eq!(reads(&watcher.timer_fired(second, at(3))).len(), 1);
}

/// After a read the idle deadline counts from it, and a hook it already covered brings nothing
/// forward.
#[test]
fn the_next_read_is_counted_from_the_last_one() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    watcher.note_hook(at(1), at(1));

    poll_and_finish(&mut watcher, at(4), |job| found(job, 100));

    assert_eq!(watcher.next_read_at(), Some(at(10)));
}

/// After a pause the schedule starts over: the hook that woke the row counts as before a first
/// read.
#[test]
fn reading_again_after_a_pause_counts_from_when_it_was_needed() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    watcher.update(vec![in_phase(working(), SessionPhase::Completed)], at(1));
    assert!(!is_polling(&watcher));

    watcher.note_hook(at(100), at(100));
    watcher.update(vec![working()], at(100));

    assert_eq!(watcher.next_read_at(), Some(at(103)));
}

#[test]
fn an_unchanged_due_moment_leaves_the_timer_alone() {
    let mut watcher = watcher();
    armed(&watcher.update(vec![working()], start()));

    assert!(watcher.update(vec![working()], at(1)).is_empty());
}

#[test]
fn stopping_a_watcher_with_nothing_running_says_nothing() {
    assert!(watcher().stop(start()).is_empty());
}

/// The next search for a missing file is a minute from when the read began, not from when it
/// came back.
#[test]
fn the_next_search_is_a_minute_from_when_the_read_began() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    let read = the_read(&watcher.poll(start()));
    let job = read.jobs.first().expect("the job");
    watcher.finish(read.generation, vec![nothing_found(job)], at(10));

    assert_eq!(
        reads(&watcher.poll(start().after(LOCATE_RETRY_INTERVAL))).len(),
        1
    );
}

#[test]
fn a_read_that_reports_a_problem_is_not_also_called_silent() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let steps = poll_and_finish(&mut watcher, start().after(silence), |job| ReadResult {
        fault: Some(MonitoringFault::TranscriptResynchronized),
        ..found(job, 500)
    });

    assert_eq!(
        updates(&steps).first().and_then(|update| update.fault),
        Some(MonitoringFault::TranscriptResynchronized)
    );
}

#[test]
fn silence_keeps_the_facts_the_read_found() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));
    let fact = TranscriptFact::CallReturned {
        activity_id: "call-1".to_owned(),
        at: start(),
    };

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let steps = poll_and_finish(&mut watcher, start().after(silence), |job| ReadResult {
        facts: vec![fact.clone()],
        ..found(job, 200)
    });

    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.fault, Some(MonitoringFault::UnexplainedSilence));
    assert_eq!(update.facts, [fact]);
}

/// Which step of a read failed travels with the fault, for the log line; the words are the
/// system's and the caller's.
#[test]
fn which_step_of_a_read_failed_reaches_the_row() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());

    let steps = poll_and_finish(&mut watcher, start(), unreadable);

    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.fault, Some(MonitoringFault::TranscriptUnreadable));
    assert_eq!(
        update.fault_detail.as_deref(),
        Some("open: NSCocoaErrorDomain 513")
    );
}

/// What catching up is for — the session's name and what the file says about its wait — reaches
/// the row.
#[test]
fn catching_up_hands_the_description_and_the_wait_evidence_to_the_row() {
    let mut watcher = watcher();
    let row = restored();
    watcher.update(vec![row.clone()], start());
    let read = the_read(
        &watcher
            .catch_up(
                std::slice::from_ref(&row),
                &BTreeMap::from([(row.id().to_owned(), remembered())]),
                start(),
            )
            .steps,
    );
    let description = SessionDescription {
        title: Some("Survey".to_owned()),
        project_name: Some("agentwatcher".to_owned()),
        git_branch: Some("survey-foundation".to_owned()),
    };
    let evidence = RememberedWaitEvidence {
        dialogs: Vec::new(),
        newest_interruption_at: Some(at(1)),
        open_codex_questions: BTreeSet::from(["q".to_owned()]),
    };
    let job = read.jobs.first().expect("the job");

    let steps = watcher.finish(
        read.generation,
        vec![ReadResult {
            description: Some(description.clone()),
            wait_evidence: Some(evidence.clone()),
            ..found(job, 100)
        }],
        start(),
    );

    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.description, Some(description));
    assert_eq!(update.wait_evidence, Some(evidence));
}

/// A silent session's update says that it is silent and what was read, and nothing else the read
/// carried: Swift builds it from the facts and the fault alone.
#[test]
fn a_silent_sessions_update_carries_only_its_facts_and_the_fault() {
    let mut watcher = watcher();
    watcher.update(vec![working()], start());
    poll_and_finish(&mut watcher, start(), |job| found(job, 100));

    let silence = agent_watch_core::silence::DEFAULT_UNEXPLAINED_AFTER;
    let steps = poll_and_finish(&mut watcher, start().after(silence), |job| ReadResult {
        signals: TranscriptSignals {
            model_name: Some("gpt-5.6-terra".to_owned()),
            ..TranscriptSignals::default()
        },
        fault_detail: Some("read: detail".to_owned()),
        ..found(job, 200)
    });

    let update = updates(&steps).first().cloned().expect("an update");
    assert_eq!(update.fault, Some(MonitoringFault::UnexplainedSilence));
    assert_eq!(update.signals, TranscriptSignals::default());
    assert_eq!(update.fault_detail, None);
}
