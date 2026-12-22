//! Recordings of real sessions played through the app's own code: the hooks as the agent wrote
//! them, the transcript growing in a file and Claude Code's record of its process, on the clock
//! they were recorded on (`Fixtures/Recorded`). The case waits for nothing: the clock is moved.
//!
//! Two things are asked of a row. At the moments `expected.json` names it says what a person who
//! watched the session saw. And at every moment it agrees with what Claude Code says of itself.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use agent_watch_core::process::ClaudeSessionRecord;
use agent_watch_core::record_watch::{READ_INTERVAL, RecordWatch, RecordWatchChange};
use agent_watch_core::session::SessionAttention;
use agent_watch_core::transcript_updates;
use agent_watch_core::transcript_watcher::{ReadResult, TranscriptWatcher, WatcherStep};
use agent_watch_core::wire::{AgentSource, HookIngressRequest, SessionClientKind};
use agent_watch_core::{
    JsonValue, Moment, RedactedRequest, SessionFacts, SessionPhase, SessionSnapshot,
    SessionStateEngine, normalize_request,
};
use agent_watch_windows::project_sessions::status_of_process;
use agent_watch_windows::transcript_files::{TranscriptRoots, perform};
use serde_json::Value;

const PROCESS_ID: i32 = 4242;
const POLL: Duration = Duration::from_secs(5);
/// How far the clock moves at once.
const STEP: i64 = 20;
/// How long the app may take to hear of what Claude Code says it is doing: a dialog comes with a
/// hook and goes with the record's next read, the end of a stopped turn comes with a transcript
/// read, and with no hook one is due after twice the interval.
const HEARS_OF_WORK: i64 = 1_000;
const HEARS_OF_REST: i64 = 10_100;
/// A hook may come this long before the record it goes with.
const RECORD_LAG: i64 = 300;

struct Recording {
    name: String,
    source: AgentSource,
    headless: bool,
    entries: Vec<(i64, Value)>,
}

impl Recording {
    fn read(path: &Path) -> Self {
        let text = fs::read_to_string(path).expect("a recording");
        let mut lines = text
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a line of JSON"));
        let about = lines.next().expect("what the recording is");
        let entries: Vec<(i64, Value)> = lines
            .map(|entry| (entry["at"].as_i64().expect("a moment"), entry))
            .collect();
        Self {
            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
            source: match about["agent"].as_str() {
                Some("claude") => AgentSource::Claude,
                Some("codex") => AgentSource::Codex,
                other => panic!("no such agent: {other:?}"),
            },
            headless: about["headless"].as_bool().expect("headless or not"),
            entries,
        }
    }

    fn start(&self) -> i64 {
        self.entries[0].0
    }

    fn end(&self) -> i64 {
        self.entries[self.entries.len() - 1].0
    }

    fn session(&self) -> &str {
        self.entries
            .iter()
            .find_map(|(_, entry)| entry["hook"]["session_id"].as_str())
            .expect("a hook names the session")
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/Recorded")
}

fn recordings() -> Vec<Recording> {
    let mut paths: Vec<PathBuf> = fs::read_dir(fixtures())
        .expect("Fixtures/Recorded")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .collect();
    paths.sort_by_key(|path| path.file_stem().map(ToOwned::to_owned));
    paths.iter().map(|path| Recording::read(path)).collect()
}

fn moment(milliseconds: i64) -> Moment {
    Moment::from_unix_nanoseconds(milliseconds * 1_000_000)
}

/// The app without its window: the engine, the two watches and the files they read.
struct App {
    engine: SessionStateEngine,
    transcripts: TranscriptWatcher<PathBuf>,
    told: Vec<SessionSnapshot>,
    transcript_timer: Option<(Moment, u64)>,
    /// A read's results on their way back, and when they arrive.
    reading: Option<(i64, u64, Vec<ReadResult<PathBuf>>)>,
    /// How long a read takes to come back.
    read_takes: i64,
    records: RecordWatch,
    next_record_read: Option<i64>,
    claude: PathBuf,
    roots: TranscriptRoots,
    transcript: PathBuf,
}

impl App {
    fn new(recording: &Recording, folder: &Path, read_takes: i64) -> Self {
        let claude = folder.join(".claude");
        let codex = folder.join(".codex");
        let session = recording.session();
        let transcript = match recording.source {
            AgentSource::Claude => claude.join(format!("projects/work/{session}.jsonl")),
            AgentSource::Codex => codex.join(format!(
                "sessions/2026/12/22/rollout-2026-12-22T22-14-58-{session}.jsonl"
            )),
        };
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::create_dir_all(claude.join(ClaudeSessionRecord::FOLDER)).unwrap();
        Self {
            engine: SessionStateEngine::new(),
            transcripts: TranscriptWatcher::new(Some(POLL)),
            told: Vec::new(),
            transcript_timer: None,
            reading: None,
            read_takes,
            records: RecordWatch::default(),
            next_record_read: None,
            roots: TranscriptRoots::in_folders([&claude], [&codex]),
            claude,
            transcript,
        }
    }

    fn row(&self) -> Option<&SessionSnapshot> {
        self.engine.snapshots().values().next()
    }

    fn receive(&mut self, recording: &Recording, hook: &Value, now: i64) {
        let event = hook["hook_event_name"].as_str().expect("a named event");
        let payload: JsonValue = serde_json::from_value(hook.clone()).expect("a payload");
        let facts = SessionFacts {
            agent_process_id: Some(PROCESS_ID),
            client_kind: recording.headless.then_some(SessionClientKind::Headless),
            ..SessionFacts::default()
        };
        let sent = RedactedRequest::make(recording.source, event, &payload, facts)
            .and_then(|request| request.to_message().ok())
            .expect("a request the sender sends");
        let request = HookIngressRequest::from_message(&sent).expect("a request the app reads");
        let event = normalize_request(&request, moment(now)).expect("an event");
        self.engine.receive(&event).expect("an event the app takes");
        let steps = self.transcripts.note_hook(event.observed_at, moment(now));
        self.run(steps, now);
        self.rows_changed(now);
    }

    /// Adds a line to the session's transcript, or to the file of its Codex subagent `thread`.
    fn append(&self, thread: Option<&str>, line: &Value) {
        let path = thread.map_or_else(
            || self.transcript.clone(),
            |thread| {
                self.transcript
                    .with_file_name(format!("rollout-2026-12-22T22-14-59-{thread}.jsonl"))
            },
        );
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn write_record(&self, record: &Value) {
        let file = self
            .claude
            .join(ClaudeSessionRecord::FOLDER)
            .join(ClaudeSessionRecord::file_name(PROCESS_ID));
        fs::write(file, record.to_string()).unwrap();
    }

    fn run(&mut self, steps: Vec<WatcherStep<PathBuf>>, now: i64) {
        let mut updates = Vec::new();
        for step in steps {
            match step {
                WatcherStep::StartTimer { at, generation } => {
                    self.transcript_timer = Some((at, generation));
                }
                WatcherStep::StopTimer => self.transcript_timer = None,
                WatcherStep::Read(request) => {
                    let results =
                        perform(&request, &self.roots, moment(now), &AtomicBool::new(false));
                    self.reading = Some((now + self.read_takes, request.generation, results));
                }
                WatcherStep::CancelRead => {}
                WatcherStep::Updates(found) => updates.extend(found),
            }
        }
        if !updates.is_empty() {
            transcript_updates::apply(&mut self.engine, &updates, &mut Vec::new());
            self.rows_changed(now);
        }
    }

    fn rows_changed(&mut self, now: i64) {
        let sessions: Vec<SessionSnapshot> = self.engine.snapshots().values().cloned().collect();
        if sessions == self.told {
            return;
        }
        self.told.clone_from(&sessions);
        match self.records.update(&sessions) {
            RecordWatchChange::Stop => self.next_record_read = None,
            RecordWatchChange::Keep => {}
            RecordWatchChange::StartAndReadNow => self.next_record_read = Some(now),
        }
        let steps = self.transcripts.update(sessions, moment(now));
        self.run(steps, now);
    }

    fn read_records(&mut self, now: i64) {
        let watched: Vec<(String, i32)> = self
            .records
            .watched()
            .into_iter()
            .map(|(id, process_id)| (id.to_owned(), process_id))
            .collect();
        for (id, process_id) in watched {
            let claude = std::slice::from_ref(&self.claude);
            if let Some(status) = status_of_process(claude, process_id, &|_| None)
                && self.records.reading(&id, status)
            {
                self.engine.apply_status(status, &id);
            }
        }
        self.next_record_read = Some(now + i64::try_from(READ_INTERVAL.as_millis()).unwrap());
        self.rows_changed(now);
    }

    /// Everything due by `now`: a read that is back, the two timers.
    fn tick(&mut self, now: i64) {
        if let Some((_, generation, results)) = self.reading.take_if(|(back, ..)| *back <= now) {
            let steps = self.transcripts.finish(generation, results, moment(now));
            self.run(steps, now);
        }
        if let Some((_, generation)) = self.transcript_timer.take_if(|(at, _)| *at <= moment(now)) {
            let steps = self.transcripts.timer_fired(generation, moment(now));
            self.run(steps, now);
        }
        if self.next_record_read.is_some_and(|due| due <= now) {
            self.read_records(now);
        }
    }
}

/// What a row says at one moment, in the words `expected.json` uses.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    phase: Option<SessionPhase>,
    words: String,
}

impl Shown {
    fn of(row: Option<&SessionSnapshot>) -> Self {
        let Some(row) = row else {
            return Self {
                phase: None,
                words: "no row".to_owned(),
            };
        };
        let mut words = row.phase.name().to_owned();
        for dialog in row.unanswered_dialogs() {
            let kind = dialog.kind.map_or("unnamed", |kind| kind.name());
            let who = if dialog.agent_id.is_some() {
                " by a subagent"
            } else {
                ""
            };
            write!(words, ", asks {kind}{who}").unwrap();
        }
        let mut running: BTreeMap<_, usize> = BTreeMap::new();
        for activity in &row.activities {
            *running.entry(activity.kind).or_default() += 1;
        }
        for (kind, count) in running {
            write!(words, ", {count} {}", kind.name()).unwrap();
        }
        let behind = row.background_work.as_ref().map_or(0, Vec::len);
        if behind > 0 {
            write!(words, ", {behind} left running").unwrap();
        }
        Self {
            phase: Some(row.phase),
            words,
        }
    }
}

/// Plays a recording and answers with what the row said at every step of the clock, from its
/// first entry to its last.
fn play(recording: &Recording, read_takes: i64) -> Vec<(i64, Shown)> {
    static PLAYS: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "AgentWatchRecorded.{}.{}",
        std::process::id(),
        PLAYS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&folder);
    let mut app = App::new(recording, &folder, read_takes);
    let mut said = Vec::new();
    let mut entries = recording.entries.iter().peekable();
    let mut now = recording.start();
    while now < recording.end() + STEP {
        while let Some((at, entry)) = entries.next_if(|(at, _)| *at <= now) {
            app.tick(*at);
            if entry["hook"].is_object() {
                app.receive(recording, &entry["hook"], *at);
            } else if entry["line"].is_object() {
                app.append(entry["thread"].as_str(), &entry["line"]);
            } else if entry["record"].is_object() {
                app.write_record(&entry["record"]);
            }
        }
        app.tick(now);
        said.push((now - recording.start(), Shown::of(app.row())));
        now += STEP;
    }
    let _ = fs::remove_dir_all(&folder);
    said
}

/// The moments the row changed what it says: what a failed case prints.
fn changes(said: &[(i64, Shown)]) -> String {
    let mut text = String::new();
    let mut last = None;
    for (at, shown) in said {
        if last != Some(shown) {
            write!(text, "\n  {at:>6}  {}", shown.words).unwrap();
            last = Some(shown);
        }
    }
    text
}

fn at(said: &[(i64, Shown)], moment: i64) -> &Shown {
    said.iter()
        .rev()
        .find(|(at, _)| *at <= moment)
        .map(|(_, shown)| shown)
        .expect("a moment inside the recording")
}

/// Whether what the row says fits the word in Claude Code's record.
fn agrees(status: &str, shown: &Shown) -> bool {
    let attention = shown.phase.map(SessionPhase::attention);
    match status {
        "waiting" => shown.phase == Some(SessionPhase::WaitingForUser),
        // A turn the person stopped is at rest with its background subagent still counted, and
        // Claude Code calls that busy.
        "busy" => {
            attention == Some(SessionAttention::Working)
                || (shown.phase == Some(SessionPhase::Idle) && shown.words.contains(" subagent"))
        }
        // A command runs on after its turn: the row waits for it and asks for nothing.
        "shell" => shown.phase != Some(SessionPhase::WaitingForUser),
        "idle" => {
            attention != Some(SessionAttention::Working)
                && shown.phase != Some(SessionPhase::WaitingForUser)
        }
        other => panic!("a word nobody has seen: {other}"),
    }
}

#[test]
fn a_recorded_session_says_what_a_person_saw() {
    let expected: BTreeMap<String, Vec<Value>> =
        serde_json::from_slice(&fs::read(fixtures().join("expected.json")).unwrap()).unwrap();
    let recordings = recordings();
    let names: Vec<&str> = recordings.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(
        names,
        expected.keys().collect::<Vec<_>>(),
        "a table for each"
    );
    let mut wrong = String::new();
    for recording in &recordings {
        for read_takes in [0, 1_500] {
            let said = play(recording, read_takes);
            for moment in &expected[&recording.name] {
                let when = moment["at"].as_i64().unwrap();
                let words = moment["says"].as_str().unwrap();
                let shown = at(&said, when);
                if shown.words != words {
                    write!(
                        wrong,
                        "\n{}, a read takes {read_takes} ms, at {when}: `{}`, not `{words}`{}",
                        recording.name,
                        shown.words,
                        changes(&said)
                    )
                    .unwrap();
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_recorded_row_agrees_with_claudes_own_record() {
    let mut wrong = String::new();
    let mut compared = 0;
    for recording in recordings() {
        let records: Vec<(i64, &str)> = recording
            .entries
            .iter()
            .filter_map(|(at, entry)| Some((*at, entry["record"]["status"].as_str()?)))
            .collect();
        // Past the last hook of a session that ended there is no process to agree with. A
        // headless one goes from its turn straight to its exit and never writes `idle`: on macOS
        // the exit took half a second (Claude Code 2.1.354).
        let newest = |name: &str| {
            recording
                .entries
                .iter()
                .rfind(|(_, entry)| entry["hook"]["hook_event_name"] == name)
                .map(|(at, _)| *at)
        };
        let stopped = recording.headless.then(|| newest("Stop")).flatten();
        let end = stopped
            .or_else(|| newest("SessionEnd"))
            .unwrap_or_else(|| recording.end());
        for read_takes in [0, 1_500] {
            let said = play(&recording, read_takes);
            for (index, (since, status)) in records.iter().enumerate() {
                let until = records.get(index + 1).map_or(end, |(at, _)| *at) - RECORD_LAG;
                let settles = match *status {
                    "idle" | "shell" => HEARS_OF_REST + read_takes,
                    _ => HEARS_OF_WORK,
                };
                let window = said.iter().filter(|(at, _)| {
                    let at = at + recording.start();
                    since + settles <= at && at < until
                });
                let mut window = window.inspect(|_| compared += 1);
                if let Some((at, shown)) = window.find(|(_, shown)| !agrees(status, shown)) {
                    write!(
                        wrong,
                        "\n{}, a read takes {read_takes} ms, at {at}: Claude says `{status}`, the \
                         row `{}`{}",
                        recording.name,
                        shown.words,
                        changes(&said)
                    )
                    .unwrap();
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(compared > 1_000, "only {compared} moments were compared");
}

/// A recording is cleaned before it is kept: of every text only the words the app reads by stay.
#[test]
fn a_recording_holds_nothing_of_the_person_or_the_machine() {
    for recording in recordings() {
        for (at, entry) in &recording.entries {
            let text = entry.to_string();
            for mark in ["\\\\", "Users", "/home/", "@", "http", "aw-trial"] {
                assert!(!text.contains(mark), "{} at {at}: {mark}", recording.name);
            }
        }
    }
}
