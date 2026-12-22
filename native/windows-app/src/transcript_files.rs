//! The file half of the transcript watcher: running a read the core's watcher hands out
//! (`agent_watch_core::transcript_watcher`) against the files themselves, the twin of the
//! `perform` half of Swift's `TranscriptWatcher`.
//!
//! The core decides which session is read, when and from where; this finds the session's file
//! among the names under its agent's transcript roots (`transcript_locator`), reads the bytes
//! the rules of `transcript_watch` ask for and hands back what was found. Nothing here keeps
//! state between reads, and nothing here names a path in what it reports: a failure is a step
//! and the system's code for it.
//!
//! Plain `std::fs`, so it builds and is tested on every system. A read runs away from the
//! app's main thread; `cancelled` is looked at between jobs and during a walk, and a cancelled
//! read still answers, with what it has, because the watcher waits for every read to come back.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use agent_watch_core::agent_folders::transcript_root_name;
use agent_watch_core::codex_quota::latest_in_tail;
use agent_watch_core::codex_recovery;
use agent_watch_core::session::MonitoringFault;
use agent_watch_core::session_description::{
    TRANSCRIPT_TAIL_BYTE_COUNT, claude_description_in_transcript_tail, codex_thread_name,
};
use agent_watch_core::text::sanitized_description;
use agent_watch_core::time::Moment;
use agent_watch_core::transcript::{TranscriptFact, TranscriptSignals};
use agent_watch_core::transcript_locator::{
    CODEX_ARCHIVE_NAME, CODEX_THREAD_INDEX_NAME, locate, root_containing, transcript_label,
    unique_matches,
};
use agent_watch_core::transcript_reader::{OPENING_BYTE_COUNT, read_opening};
use agent_watch_core::transcript_watch::{
    TranscriptRead, codex_wait_evidence, first_read, first_read_start, is_default_codex_transcript,
    needs_tail, ordinary, resynchronized, subagent_end, tail_wait_evidence,
};
use agent_watch_core::transcript_watcher::{ReadJob, ReadKind, ReadRequest, ReadResult};
use agent_watch_core::usage::AgentUsageLimits;
use agent_watch_core::wire::{AgentSource, SessionDescription};

/// Where each agent keeps its transcripts, the default folder's root first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptRoots {
    pub claude: Vec<PathBuf>,
    pub codex: Vec<PathBuf>,
}

impl TranscriptRoots {
    /// The roots of these folders: `projects` in each of Claude Code's and `sessions` in each of
    /// Codex's, the default folder of each agent first (`agent_folders`).
    pub fn in_folders<'a>(
        claude: impl IntoIterator<Item = &'a PathBuf>,
        codex: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Self {
        let root = |source| move |folder: &PathBuf| folder.join(transcript_root_name(source));
        Self {
            claude: claude.into_iter().map(root(AgentSource::Claude)).collect(),
            codex: codex.into_iter().map(root(AgentSource::Codex)).collect(),
        }
    }

    /// Whether `file` lies under one of the agent's roots: a transcript found in a folder that is
    /// no longer listed is not read any more.
    pub fn hold(&self, file: &Path, source: AgentSource) -> bool {
        owner(file, source, self.of(source)).is_some()
    }

    pub fn of(&self, source: AgentSource) -> &[PathBuf] {
        match source {
            AgentSource::Claude => &self.claude,
            AgentSource::Codex => &self.codex,
        }
    }
}

/// Runs every job of `request` and answers with what each found, in order. `observed_at` dates
/// the lines that carry no time of their own: the moment the read was started.
pub fn perform(
    request: &ReadRequest<PathBuf>,
    roots: &TranscriptRoots,
    observed_at: Moment,
    cancelled: &AtomicBool,
) -> Vec<ReadResult<PathBuf>> {
    let mut results = Vec::new();
    for job in &request.jobs {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let roots = roots.of(job.source);
        let mut result = match (request.kind, &job.file) {
            (ReadKind::Live, Some(file)) => read_on(job, file, roots, observed_at),
            (ReadKind::Live, None) => locate_live(job, roots, cancelled),
            (ReadKind::CatchUp, _) => locate_and_date(job, roots, cancelled),
        };
        let ended = ended_subagents(job, result.file.as_deref(), roots, cancelled);
        result.facts.extend(ended);
        results.push(result);
    }
    results
}

/// How many of a root's newest day folders may hold the file of a subagent that asks now: today's,
/// and yesterday's for one started before midnight.
const NEWEST_DAYS: usize = 2;

/// The subagents among `job.asking_subagents` whose own files say they stopped. `beside` is the
/// session's file. Codex keeps the threads begun on one day in one folder, so a subagent's file is
/// in that of its session or in one of the newest; the whole history is not walked, because this
/// is asked at every read while the dialog is open.
fn ended_subagents(
    job: &ReadJob<PathBuf>,
    beside: Option<&Path>,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> Vec<TranscriptFact> {
    if job.asking_subagents.is_empty() {
        return Vec::new();
    }
    let mut days: Vec<PathBuf> = beside
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    days.extend(roots.iter().flat_map(|root| newest_days(root)));
    job.asking_subagents
        .iter()
        .take_while(|_| !cancelled.load(Ordering::Relaxed))
        .filter_map(|label| {
            let file = days
                .iter()
                .find_map(|day| in_folder(label, job.source, day))?;
            subagent_end(label, &tail(&file)?)
        })
        .collect()
}

/// The newest day folders of a Codex root, which are `year/month/day` in digits.
fn newest_days(root: &Path) -> Vec<PathBuf> {
    let mut level = vec![root.to_path_buf()];
    for _ in ["year", "month", "day"] {
        level = level
            .iter()
            .flat_map(|folder| newest_numbered(folder))
            .take(NEWEST_DAYS)
            .collect();
    }
    level
}

/// The folders in `folder` whose names are digits, the last first.
fn newest_numbered(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let digits = name.to_string_lossy();
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        .map(|entry| entry.path())
        .collect();
    folders.sort_unstable_by(|one, other| other.cmp(one));
    folders
}

/// The thread's file directly in `folder`.
fn in_folder(label: &str, source: AgentSource, folder: &Path) -> Option<PathBuf> {
    let names = fs::read_dir(folder).ok()?.flatten();
    names.map(|entry| entry.path()).find(|file| {
        file.file_name().is_some_and(|name| {
            transcript_label(&name.to_string_lossy(), source).as_deref() == Some(label)
        })
    })
}

/// A result with nothing found and `fault`, which may be none.
fn bare(job: &ReadJob<PathBuf>, fault: Option<MonitoringFault>) -> ReadResult<PathBuf> {
    ReadResult {
        session_id: job.session_id.clone(),
        file: None,
        offset: 0,
        facts: Vec::new(),
        fault,
        fault_detail: None,
        newest_record_at: None,
        signals: TranscriptSignals::default(),
        codex_usage: None,
        description: None,
        wait_evidence: None,
    }
}

/// A read that failed at `step`: the file is dropped with the fault, so the next attempt looks
/// for it again — a transcript can be moved, and a path kept forever would report the same
/// failure for a session whose file is fine somewhere else.
fn unreadable(job: &ReadJob<PathBuf>, step: &str, error: &io::Error) -> ReadResult<PathBuf> {
    ReadResult {
        fault_detail: Some(failure_detail(step, error)),
        ..bare(job, Some(MonitoringFault::TranscriptUnreadable))
    }
}

/// Which step failed and the system's code for it, never the message: a message can quote the
/// path, and a path is what the app keeps out of its records.
pub fn failure_detail(step: &str, error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("{step}: os error {code}"),
        None => format!("{step}: {:?}", error.kind()),
    }
}

fn found(job: &ReadJob<PathBuf>, file: &Path, read: TranscriptRead) -> ReadResult<PathBuf> {
    ReadResult {
        file: Some(file.to_path_buf()),
        offset: read.offset,
        facts: read.facts,
        fault: read.fault,
        newest_record_at: read.newest_record_at,
        signals: read.signals,
        ..bare(job, None)
    }
}

/// The file found, its end as the offset and its opening's signals; no line of it is read.
///
/// The read starts at the end, never at the beginning: the file holds the session's whole
/// history. So a file whose end cannot be found is not one to start reading.
fn locate_at_end(
    job: &ReadJob<PathBuf>,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> ReadResult<PathBuf> {
    let Some(file) = find(&job.session_label, job.source, roots, cancelled) else {
        let fault = job
            .reports_not_found
            .then_some(MonitoringFault::TranscriptNotFound);
        return bare(job, fault);
    };
    let end = match File::open(&file).and_then(|mut handle| handle.seek(SeekFrom::End(0))) {
        Ok(end) => end,
        Err(error) => return unreadable(job, "size", &error),
    };
    ReadResult {
        file: Some(file.clone()),
        offset: end,
        signals: opening(&file, job.source),
        ..bare(job, None)
    }
}

/// The first live read: the file found, and its tail since the session began to be watched,
/// so what the hooks announced before the file was found is not lost.
fn locate_live(
    job: &ReadJob<PathBuf>,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> ReadResult<PathBuf> {
    let located = locate_at_end(job, roots, cancelled);
    let (Some(file), Some(boundary)) = (located.file.clone(), job.live_since) else {
        return located;
    };
    if cancelled.load(Ordering::Relaxed) {
        return located;
    }
    let start = first_read_start(located.offset);
    let bytes = match bytes_between(&file, start, located.offset) {
        Ok(bytes) => bytes,
        Err((step, error)) => return unreadable(job, step, &error),
    };
    match first_read(start, &bytes, job.source, boundary) {
        Ok(read) => {
            let signals = located.signals.merging(&read.signals);
            let codex_usage = codex_usage(job, &file, roots, bytes.get(read.parsed.clone()));
            ReadResult {
                signals,
                codex_usage,
                ..found(job, &file, read)
            }
        }
        Err(_) => unreadable(job, "parse", &io::Error::from(io::ErrorKind::InvalidData)),
    }
}

/// A poll of a file found before: everything from the saved offset to its end.
fn read_on(
    job: &ReadJob<PathBuf>,
    file: &Path,
    roots: &[PathBuf],
    observed_at: Moment,
) -> ReadResult<PathBuf> {
    let end = match File::open(file).and_then(|mut handle| handle.seek(SeekFrom::End(0))) {
        Ok(end) => end,
        Err(error) => return unreadable(job, "size", &error),
    };
    if let Some(read) = resynchronized(job.offset, end) {
        return found(job, file, read);
    }
    let bytes = match bytes_between(file, job.offset, end) {
        Ok(bytes) => bytes,
        Err((step, error)) => return unreadable(job, step, &error),
    };
    match ordinary(job.offset, &bytes, job.source, observed_at) {
        Ok(read) => ReadResult {
            codex_usage: codex_usage(job, file, roots, bytes.get(read.parsed.clone())),
            ..found(job, file, read)
        },
        Err(_) => unreadable(job, "parse", &io::Error::from(io::ErrorKind::InvalidData)),
    }
}

/// Catching up after a restart, as Swift's `locateAndDate`: the file found and when it was last
/// written, which for a transcript is when its session last said anything; then from one tail
/// what a Claude session calls itself and what the file says of the wait it was remembered in,
/// with a Codex wait's questions read back from the end, and the default folder's Codex quota. A
/// Codex thread is named by the index beside its transcript.
fn locate_and_date(
    job: &ReadJob<PathBuf>,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> ReadResult<PathBuf> {
    let mut result = locate_at_end(job, roots, cancelled);
    let Some(file) = result.file.clone() else {
        return result;
    };
    result.newest_record_at = modified(&file);
    if cancelled.load(Ordering::Relaxed) {
        return result;
    }
    let tail = needs_tail(
        job.source,
        job.remembered_wait
            .as_ref()
            .is_some_and(|wait| !wait.dialogs.is_empty()),
        is_default_codex(job, &file, roots),
    )
    .then(|| bytes_between(&file, result.offset.saturating_sub(TAIL), result.offset).ok())
    .flatten();
    // Read on a restart too, so the quota row has a reading while every restored chat is idle.
    result.codex_usage = codex_usage(job, &file, roots, tail.as_deref());
    let described = match job.source {
        AgentSource::Claude => tail.as_deref().map(claude_description_in_transcript_tail),
        AgentSource::Codex => codex_description(job, &file, roots),
    };
    result.description = sanitized_description(described.as_ref());
    if let Some(wait) = &job.remembered_wait {
        let evidence = tail_wait_evidence(tail.as_deref(), wait, job.source);
        result.wait_evidence =
            if job.source == AgentSource::Codex && !wait.codex_questions.is_empty() {
                let questions = wait.codex_questions.keys().cloned().collect();
                let recovered = codex_recovery::read(result.offset, &questions, |start, count| {
                    bytes_between(
                        &file,
                        start,
                        start + u64::try_from(count).unwrap_or(u64::MAX),
                    )
                })
                .ok();
                if let Some(recovered) = &recovered {
                    result.offset = recovered.offset;
                }
                Some(codex_wait_evidence(evidence, recovered.as_ref()))
            } else {
                evidence
            };
    }
    result
}

/// The thread's name in the index of the folder its transcript lies in: a thread of a listed
/// folder is named in that folder's index and in no other. One short record per thread, so the
/// file is read whole.
fn codex_description(
    job: &ReadJob<PathBuf>,
    file: &Path,
    roots: &[PathBuf],
) -> Option<SessionDescription> {
    let root = owner(file, job.source, roots)?;
    let index = fs::read(root.with_file_name(CODEX_THREAD_INDEX_NAME)).ok()?;
    let title = codex_thread_name(&job.session_label, &index)?;
    Some(SessionDescription {
        title: Some(title),
        ..SessionDescription::default()
    })
}

/// The root of `roots` that holds `file`.
fn owner<'a>(file: &Path, source: AgentSource, roots: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let parts: Vec<Vec<String>> = roots.iter().map(|root| components(root)).collect();
    roots.get(root_containing(&components(file), source, &parts)?)
}

/// The account's Codex quota in `bytes`, when the file is a Codex transcript in the default
/// folder: only that folder's quota is the account's own, as Swift's `codexUsage(from:at:)`.
fn codex_usage(
    job: &ReadJob<PathBuf>,
    file: &Path,
    roots: &[PathBuf],
    bytes: Option<&[u8]>,
) -> Option<AgentUsageLimits> {
    if !is_default_codex(job, file, roots) {
        return None;
    }
    latest_in_tail(bytes?, &job.session_label).map(|reading| reading.limits)
}

fn is_default_codex(job: &ReadJob<PathBuf>, file: &Path, roots: &[PathBuf]) -> bool {
    let roots: Vec<Vec<String>> = roots.iter().map(|root| components(root)).collect();
    is_default_codex_transcript(&components(file), job.source, &roots)
}

/// The tail a catch-up reads: the one the description is read from, as on macOS.
const TAIL: u64 = TRANSCRIPT_TAIL_BYTE_COUNT as u64;

/// The bytes from `start` to `end`, or the step that failed.
fn bytes_between(file: &Path, start: u64, end: u64) -> Result<Vec<u8>, (&'static str, io::Error)> {
    let mut handle = File::open(file).map_err(|error| ("open", error))?;
    handle
        .seek(SeekFrom::Start(start))
        .map_err(|error| ("seek", error))?;
    let mut bytes = Vec::new();
    handle
        .take(end.saturating_sub(start))
        .read_to_end(&mut bytes)
        .map_err(|error| ("read", error))?;
    Ok(bytes)
}

/// The transcript's last bytes, as many as a catch-up reads, or `None` when it cannot be read.
pub(crate) fn tail(file: &Path) -> Option<Vec<u8>> {
    let length = fs::metadata(file).ok()?.len();
    bytes_between(file, length.saturating_sub(TAIL), length).ok()
}

/// The opening record, read once when a file is first found: what it says is said once at the
/// top and never again. A head that cannot be read costs these signals and nothing else.
fn opening(file: &Path, source: AgentSource) -> TranscriptSignals {
    let mut head = Vec::new();
    let read = File::open(file).and_then(|handle| {
        handle
            .take(u64::try_from(OPENING_BYTE_COUNT).unwrap_or(u64::MAX))
            .read_to_end(&mut head)
    });
    match read {
        Ok(_) => read_opening(&head, source),
        Err(_) => TranscriptSignals::default(),
    }
}

fn modified(file: &Path) -> Option<Moment> {
    let since = fs::metadata(file)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    Moment::from_unix_milliseconds(since.as_secs_f64() * 1000.0)
}

/// The session's transcript in the first root that has it. Every name is put through the
/// session label's hash and compared; nothing is opened.
pub fn find(
    session_label: &str,
    source: AgentSource,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        let root_parts = components(root);
        let files = Walk::new(root, cancelled).map(|file| (components(&file), file));
        locate(session_label, source, &root_parts, files.map(Named)).map(|named| named.0.1)
    })
}

/// The transcript a click on a Codex thread needs, looked for now, as Swift's
/// `transcriptOfSession` looks when the watcher holds none: the watcher reads only rows whose
/// quiet might end without a hook, so a finished turn's file may never have been found. Codex's
/// archive is searched too: a thread archived in the desktop app takes its file there while its
/// row stays. Nothing is opened.
pub fn find_with_archive(
    session_label: &str,
    source: AgentSource,
    roots: &[PathBuf],
) -> Option<PathBuf> {
    let searched: Vec<PathBuf> = roots
        .iter()
        .flat_map(|root| {
            let archive =
                (source == AgentSource::Codex).then(|| root.with_file_name(CODEX_ARCHIVE_NAME));
            std::iter::once(root.clone()).chain(archive)
        })
        .collect();
    find(session_label, source, &searched, &AtomicBool::new(false))
}

/// The transcripts of these sessions under these roots, from one walk of each. A session whose
/// transcript is there twice has neither (`transcript_locator::unique_matches`).
pub(crate) fn find_each(
    session_labels: &BTreeSet<String>,
    source: AgentSource,
    roots: &[PathBuf],
    cancelled: &AtomicBool,
) -> BTreeMap<String, PathBuf> {
    let roots = roots.iter().map(|root| {
        let files = Walk::new(root, cancelled).map(|file| Named((components(&file), file)));
        (components(root), files)
    });
    unique_matches(session_labels, source, roots)
        .into_iter()
        .map(|(label, named)| (label, named.0.1))
        .collect()
}

/// A file of its own, not a link to one elsewhere, as Swift's `isRegularTranscript`.
pub(crate) fn is_regular(file: &Path) -> bool {
    fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file())
}

/// The first `count` bytes of a file, or `None` when it cannot be read.
pub(crate) fn head(file: &Path, count: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(file)
        .ok()?
        .take(u64::try_from(count).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// A file as the locator asks for it: its path's components, and the path itself.
pub(crate) struct Named(pub(crate) (Vec<String>, PathBuf));

impl AsRef<[String]> for Named {
    fn as_ref(&self) -> &[String] {
        &self.0.0
    }
}

pub(crate) fn components(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The files under a root, depth first, skipping hidden names and not following links into
/// folders: a link could lead back up and walk forever. A folder that cannot be listed is
/// passed over. Stops when the read is cancelled.
pub(crate) struct Walk<'a> {
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
    cancelled: &'a AtomicBool,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(root: &Path, cancelled: &'a AtomicBool) -> Self {
        Self {
            folders: vec![root.to_path_buf()],
            files: Vec::new(),
            cancelled,
        }
    }
}

impl Iterator for Walk<'_> {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(file) = self.files.pop() {
                return Some(file);
            }
            let folder = self.folders.pop()?;
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    self.folders.push(entry.path());
                } else if kind.is_file() || kind.is_symlink() {
                    self.files.push(entry.path());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::Duration;

    use agent_watch_core::capture::label_for_raw_identifier;
    use agent_watch_core::session::AwaitedDialog;
    use agent_watch_core::transcript_watcher::{TranscriptWatcher, WatcherStep};
    use agent_watch_core::{SessionPhase, SessionSnapshot};

    use super::*;

    const RAW: &str = "0b5f3d2e-7c1a-4e8b-9f60-2d4c8a1e6b37";

    /// A home of the test's own, removed when it ends.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "agent-watch-transcripts-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// The default folders' roots, as the app hands them over.
        fn roots(&self) -> TranscriptRoots {
            TranscriptRoots::in_folders([&self.0.join(".claude")], [&self.0.join(".codex")])
        }

        fn transcript(&self) -> PathBuf {
            self.0
                .join(".claude")
                .join("projects")
                .join("C--work-demo")
                .join(format!("{RAW}.jsonl"))
        }

        fn append(&self, line: &str) {
            let file = self.transcript();
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let mut handle = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)
                .unwrap();
            writeln!(handle, "{line}").unwrap();
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 2027-01-15T08:00:00Z.
    fn at(seconds: i64) -> Moment {
        Moment::from_unix_seconds(1_800_000_000 + seconds)
    }

    fn interruption(timestamp: &str) -> String {
        format!(
            r#"{{"type":"user","timestamp":"{timestamp}","interruptedMessageId":"m1","message":{{"role":"user","content":[{{"type":"text","text":"[Request interrupted by user]"}}]}}}}"#
        )
    }

    fn working() -> SessionSnapshot {
        let id = SessionSnapshot::id_for(AgentSource::Claude, &label_for_raw_identifier(RAW));
        let mut snapshot = SessionSnapshot::new(&id, AgentSource::Claude, 1, at(0));
        snapshot.phase = SessionPhase::Executing;
        snapshot
    }

    fn request(steps: Vec<WatcherStep<PathBuf>>) -> ReadRequest<PathBuf> {
        steps
            .into_iter()
            .find_map(|step| match step {
                WatcherStep::Read(request) => Some(request),
                _ => None,
            })
            .expect("a read")
    }

    fn updates(steps: Vec<WatcherStep<PathBuf>>) -> Vec<TranscriptFact> {
        steps
            .into_iter()
            .filter_map(|step| match step {
                WatcherStep::Updates(updates) => Some(updates),
                _ => None,
            })
            .flatten()
            .flat_map(|update| update.facts)
            .collect()
    }

    /// The watcher's own read, run here and handed back, as the app does it.
    fn run(
        watcher: &mut TranscriptWatcher<PathBuf>,
        home: &Home,
        now: Moment,
    ) -> (Vec<ReadResult<PathBuf>>, Vec<TranscriptFact>) {
        let request = request(watcher.poll(now));
        let results = perform(&request, &home.roots(), now, &AtomicBool::new(false));
        let facts = updates(watcher.finish(request.generation, results.clone(), now));
        (results, facts)
    }

    #[test]
    fn a_file_is_found_by_its_name_and_read_from_where_watching_began() {
        let home = Home::new("found");
        // Before the session was watched: history, not news.
        home.append(&interruption("2027-01-15T07:00:00Z"));
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        watcher.update(vec![working()], at(0));

        let (results, facts) = run(&mut watcher, &home, at(1));
        assert_eq!(
            results[0].file.as_deref(),
            Some(home.transcript().as_path())
        );
        assert_eq!(results[0].fault, None);
        assert_eq!(facts, []);

        home.append(&interruption("2027-01-15T08:00:10Z"));
        let (results, facts) = run(&mut watcher, &home, at(12));
        assert_eq!(
            results[0].offset,
            fs::metadata(home.transcript()).unwrap().len()
        );
        assert_eq!(facts, [TranscriptFact::TurnInterrupted { at: at(10) }]);
    }

    #[test]
    fn a_catch_up_dates_the_file_and_reads_the_remembered_wait_from_its_tail() {
        let home = Home::new("catch-up");
        home.append(&interruption("2027-01-15T08:00:10Z"));
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        let restored = working();
        let wait = agent_watch_core::history::RememberedWait {
            dialogs: Vec::new(),
            observed_at: at(0),
            codex_questions: std::collections::BTreeMap::new(),
        };
        let waits = std::collections::BTreeMap::from([(restored.id().to_owned(), wait)]);
        let catch_up = watcher.catch_up(std::slice::from_ref(&restored), &waits, at(20));
        assert!(catch_up.taken.contains(restored.id()));
        let request = request(catch_up.steps);
        let results = perform(&request, &home.roots(), at(20), &AtomicBool::new(false));
        assert!(results[0].newest_record_at.is_some());
        let evidence = results[0]
            .wait_evidence
            .as_ref()
            .expect("the wait answered");
        assert_eq!(evidence.newest_interruption_at, Some(at(10)));
    }

    #[test]
    fn a_catch_up_reads_a_codex_wait_s_questions_back_from_the_end() {
        let home = Home::new("codex-questions");
        let file = home
            .0
            .join(".codex")
            .join("sessions")
            .join("2026")
            .join("09")
            .join("05")
            .join(format!("rollout-2026-09-05T00-00-00-{RAW}.jsonl"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let question = |index: u32| {
            label_for_raw_identifier(&format!("request_user_input_async:call_saved:{index}"))
        };
        let asked = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"call_saved","delivery":"async","questions":[{"title":"First"},{"title":"Second"}]}}}"#;
        // As the core's own cases build it: Codex names a call `call_…`, and the reply names its
        // question inside a JSON text.
        let question_id =
            serde_json::json!(["request_user_input_async", "call_saved", 1]).to_string();
        let answers = serde_json::json!([{"questionItemId": question_id, "answer": "ok"}]);
        let text = format!(
            "<send_user_message_question_reply>\n{answers}\n</send_user_message_question_reply>\n"
        );
        let reply = serde_json::json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {
            "type": "UserMessage", "id": "item_reply", "content": [{"type": "text", "text": text}],
        }}});
        let opening = r#"{"type":"session_meta","timestamp":"2026-09-05T00:00:00.000Z","payload":{"session_id":"s"}}"#;
        let quota = r#"{"type":"event_msg","timestamp":"2027-01-15T08:00:05Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":30,"window_minutes":300}}}}"#;
        fs::write(&file, format!("{opening}\n{asked}\n{quota}\n{reply}\n")).unwrap();

        let id = SessionSnapshot::id_for(AgentSource::Codex, &label_for_raw_identifier(RAW));
        let restored = SessionSnapshot::new(&id, AgentSource::Codex, 1, at(0));
        let wait = agent_watch_core::history::RememberedWait {
            dialogs: Vec::new(),
            observed_at: at(0),
            codex_questions: std::collections::BTreeMap::from([
                (question(0), at(0)),
                (question(1), at(0)),
            ]),
        };
        let waits = std::collections::BTreeMap::from([(id.clone(), wait)]);
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        let catch_up = watcher.catch_up(std::slice::from_ref(&restored), &waits, at(20));
        let results = perform(
            &request(catch_up.steps),
            &home.roots(),
            at(20),
            &AtomicBool::new(false),
        );
        // The default folder's quota comes with the catch-up, from the same tail.
        let usage = results[0].codex_usage.expect("the quota read");
        assert_eq!(usage.observed_at, at(5));
        let evidence = results[0]
            .wait_evidence
            .as_ref()
            .expect("the wait answered");
        assert_eq!(
            evidence.open_codex_questions,
            std::collections::BTreeSet::from([question(0)])
        );
    }

    /// A Codex folder with one thread's transcript, its quota at `percent`, and an index that
    /// calls the thread `name`.
    fn codex_folder(folder: &Path, percent: u32, name: &str) {
        let day = folder.join("sessions").join("2026").join("09").join("05");
        fs::create_dir_all(&day).unwrap();
        let quota = format!(
            r#"{{"type":"event_msg","timestamp":"2027-01-15T08:00:05Z","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{percent},"window_minutes":300}}}}}}}}"#
        );
        fs::write(
            day.join(format!("rollout-2026-09-05T00-00-00-{RAW}.jsonl")),
            format!("{quota}\n"),
        )
        .unwrap();
        fs::write(
            folder.join("session_index.jsonl"),
            format!("{{\"id\":\"{RAW}\",\"thread_name\":\"{name}\"}}\n"),
        )
        .unwrap();
    }

    /// The Codex thread of the last launch, read once from `roots`.
    fn catch_up_codex(roots: &TranscriptRoots) -> ReadResult<PathBuf> {
        let id = SessionSnapshot::id_for(AgentSource::Codex, &label_for_raw_identifier(RAW));
        let restored = SessionSnapshot::new(&id, AgentSource::Codex, 1, at(0));
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        let catch_up = watcher.catch_up(
            std::slice::from_ref(&restored),
            &std::collections::BTreeMap::new(),
            at(20),
        );
        perform(
            &request(catch_up.steps),
            roots,
            at(20),
            &AtomicBool::new(false),
        )
        .remove(0)
    }

    #[test]
    fn catching_up_takes_a_codex_threads_name_from_the_index_beside_it() {
        let home = Home::new("codex-name");
        codex_folder(&home.0.join(".codex"), 30, "Realtime Voice Chat");

        let read = catch_up_codex(&home.roots());
        let title = read.description.and_then(|described| described.title);
        assert_eq!(title.as_deref(), Some("Realtime Voice Chat"));
        assert!(read.codex_usage.is_some());
    }

    /// The default folder's index names a thread of the same identifier too: only the index of
    /// the folder the transcript lies in counts, and that folder's quota is not the account's.
    #[test]
    fn catching_up_takes_the_name_from_the_index_of_the_folder_the_thread_lives_in() {
        let home = Home::new("codex-work");
        let (default, work) = (home.0.join(".codex"), home.0.join(".codex-work"));
        codex_folder(&default, 30, "A thread of the default folder");
        fs::remove_dir_all(default.join("sessions")).unwrap();
        codex_folder(&work, 73, "Work thread");
        assert_eq!(catch_up_codex(&home.roots()).file, None);

        let roots = TranscriptRoots::in_folders([], [&default, &work]);
        let read = catch_up_codex(&roots);
        let title = read.description.and_then(|described| described.title);
        assert_eq!(title.as_deref(), Some("Work thread"));
        assert_eq!(read.codex_usage, None);

        // Taken off the list, its transcripts are nobody's any more.
        let file = read.file.expect("the thread's transcript");
        assert!(roots.hold(&file, AgentSource::Codex));
        assert!(!home.roots().hold(&file, AgentSource::Codex));
    }

    #[test]
    fn a_missing_file_is_reported_only_after_its_grace() {
        let home = Home::new("missing");
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        watcher.update(vec![working()], at(0));
        let (results, _) = run(&mut watcher, &home, at(1));
        assert_eq!((results[0].file.as_ref(), results[0].fault), (None, None));

        let (results, _) = run(&mut watcher, &home, at(61));
        assert_eq!(results[0].fault, Some(MonitoringFault::TranscriptNotFound));
    }

    #[test]
    fn a_file_cut_short_under_the_reader_moves_to_its_end_and_says_so() {
        let home = Home::new("cut");
        home.append(&interruption("2027-01-15T07:00:00Z"));
        home.append(&interruption("2027-01-15T07:00:01Z"));
        let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
        watcher.update(vec![working()], at(0));
        run(&mut watcher, &home, at(1));

        fs::write(home.transcript(), "").unwrap();
        let (results, _) = run(&mut watcher, &home, at(12));
        assert_eq!(results[0].offset, 0);
        assert_eq!(
            results[0].fault,
            Some(MonitoringFault::TranscriptResynchronized)
        );
    }

    #[test]
    fn a_hidden_folder_is_not_searched_and_a_cancelled_walk_finds_nothing() {
        let home = Home::new("hidden");
        let hidden = home.0.join(".claude").join("projects").join(".trash");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join(format!("{RAW}.jsonl")), "").unwrap();
        let label = label_for_raw_identifier(RAW);
        let roots = home.roots();
        let calm = AtomicBool::new(false);
        assert_eq!(
            find(&label, AgentSource::Claude, &roots.claude, &calm),
            None
        );

        home.append(&interruption("2027-01-15T07:00:00Z"));
        assert!(find(&label, AgentSource::Claude, &roots.claude, &calm).is_some());
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            find(&label, AgentSource::Claude, &roots.claude, &cancelled),
            None
        );
    }

    #[test]
    fn a_failure_names_its_step_and_code_and_never_the_path() {
        let missing = Path::new("C:/no/such/folder/secret-name.jsonl");
        let error = File::open(missing).unwrap_err();
        let detail = failure_detail("open", &error);
        assert!(detail.starts_with("open: "), "{detail}");
        assert!(!detail.contains("secret-name"), "{detail}");
    }

    /// The file of a Codex subagent that asks is read beside its session's own, wherever its day
    /// put it, and only while it asks.
    #[test]
    fn an_asking_codex_subagents_own_file_is_read() {
        const AGENT: &str = "1c6a4e3f-8d2b-4f9c-a071-3e5d9b2f7c48";
        let label = label_for_raw_identifier(AGENT);
        // A day after the session's, with an older one and a folder of another kind beside them.
        for (day, name) in [("22", "same-day"), ("23", "next-day")] {
            let home = Home::new(name);
            let sessions = home.0.join(".codex/sessions/2026/12");
            let write = |day: &str, thread: &str, kinds: &[&str]| {
                let folder = sessions.join(day);
                fs::create_dir_all(&folder).unwrap();
                let lines: String = kinds
                    .iter()
                    .map(|kind| {
                        format!(
                            r#"{{"timestamp":"2027-01-15T08:00:05Z","type":"event_msg","payload":{{"type":"{kind}"}}}}"#
                        ) + "\n"
                    })
                    .collect();
                let file = format!("rollout-2026-12-{day}T22-50-16-{thread}.jsonl");
                fs::write(folder.join(file), lines).unwrap();
            };
            write("22", RAW, &["task_started"]);
            fs::create_dir_all(sessions.join("09")).unwrap();
            fs::create_dir_all(home.0.join(".codex/sessions/archive/99/99")).unwrap();
            let id = SessionSnapshot::id_for(AgentSource::Codex, &label_for_raw_identifier(RAW));
            let mut row = SessionSnapshot::new(&id, AgentSource::Codex, 1, at(0));
            row.phase = SessionPhase::WaitingForUser;
            row.set_awaited_dialogs(vec![AwaitedDialog {
                agent_id: Some(label.clone()),
                ..AwaitedDialog::default()
            }]);
            let mut watcher = TranscriptWatcher::new(Some(Duration::from_secs(5)));
            watcher.update(vec![row.clone()], at(0));

            write(day, AGENT, &["task_started"]);
            assert_eq!(run(&mut watcher, &home, at(1)).1, []);
            write(day, AGENT, &["task_started", "turn_aborted"]);
            assert_eq!(
                run(&mut watcher, &home, at(6)).1,
                [TranscriptFact::WorkEnded {
                    activity_id: label.clone(),
                    at: at(5)
                }]
            );
            row.clear_awaited();
            row.phase = SessionPhase::Executing;
            watcher.update(vec![row], at(6));
            assert_eq!(run(&mut watcher, &home, at(11)).1, []);
        }
    }
}
