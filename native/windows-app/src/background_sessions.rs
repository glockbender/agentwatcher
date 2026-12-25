//! Where a Claude Code background session can be seen on Windows: the job its process runs, the
//! terminal that shows the job, and a console opened on it with `claude attach`. The rules are the
//! core's (`background_session`); this reads Claude Code's records, asks about processes and starts
//! the program.
//!
//! Swift lists the folder of records. Here the live processes are listed and each one's record is
//! opened by its number: the folder holds keys of the sessions too, and nothing here looks at them.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use agent_watch_core::background_session;
use agent_watch_core::process::{ClaudeProcessRules, ClaudeSessionRecord};
use agent_watch_core::time::Moment;
use agent_watch_lookup::resource_sampler::ProcessKernel;
use agent_watch_lookup::{command_arguments, start_time};

use crate::project_sessions::record_among;

/// The variable that names a Claude Code folder other than the default one.
const FOLDER_VARIABLE: &str = "CLAUDE_CONFIG_DIR";

/// A background session's job, and the agent folder whose Claude Code runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub folder: PathBuf,
}

/// The job process `process_id` runs, by its own record in one of `claude_folders`.
pub fn job_of_process(claude_folders: &[PathBuf], process_id: i32) -> Option<Job> {
    let (folder, record) = record_among(claude_folders, process_id, &start_time)?;
    Some(Job {
        id: background_session::job_id(&record)?,
        folder: folder.clone(),
    })
}

/// The job a click attaches to: the one process `process_id` runs, by its own record.
///
/// # Errors
///
/// The event log's reason why there is none.
pub fn job_to_attach(claude_folders: &[PathBuf], process_id: Option<i32>) -> Result<Job, String> {
    let found = process_id.and_then(|id| record_among(claude_folders, id, &start_time));
    let record = found.as_ref().map(|(_, record)| record.as_slice());
    Ok(Job {
        id: background_session::job_to_attach(process_id, record)?,
        folder: found.map_or_else(PathBuf::new, |(folder, _)| folder.clone()),
    })
}

/// The terminal process that shows `job`, or nothing when none does. `running_other_rows` are the
/// processes of the other rows' sessions: a terminal gone back to its first conversation shows
/// that one, whatever its record still says of the job.
pub fn viewer_of(job: &Job, running_other_rows: &BTreeSet<i32>) -> Option<i32> {
    viewer_among(
        job,
        &(ProcessKernel::live().list_process_ids)(),
        running_other_rows,
        &start_time,
    )
}

fn viewer_among(
    job: &Job,
    process_ids: &[i32],
    running_other_rows: &BTreeSet<i32>,
    start_time: &impl Fn(i32) -> Option<Moment>,
) -> Option<i32> {
    let records: Vec<Vec<u8>> = process_ids
        .iter()
        .filter_map(|&process_id| record_in(&job.folder, process_id))
        .collect();
    background_session::viewer_process_id(
        &job.id,
        records.iter().map(Vec::as_slice),
        |process_id, recorded| {
            !running_other_rows.contains(&process_id)
                && start_time(process_id).is_some_and(|system| {
                    recorded
                        .is_none_or(|recorded| ClaudeSessionRecord::starts_match(recorded, system))
                })
        },
    )
}

/// A live `claude attach` of this very job, whose console is to be raised rather than doubled.
pub fn attached_process(job: &Job) -> Option<i32> {
    let kernel = ProcessKernel::live();
    let words = background_session::attach_words(&job.id)?;
    (kernel.list_process_ids)().into_iter().find(|&process_id| {
        (kernel.executable_path)(process_id).is_some_and(|path| is_claude(Path::new(&path)))
            && command_arguments(process_id)
                .is_some_and(|arguments| ClaudeProcessRules::command_words(&arguments) == words)
    })
}

/// The program a session's process runs, when it is Claude Code's own: the one that knows its job.
pub fn program_of(process_id: i32) -> Option<PathBuf> {
    (ProcessKernel::live().executable_path)(process_id)
        .map(PathBuf::from)
        .filter(|path| is_claude(path) && path.is_file())
}

/// `claude.exe`, or a version of it where its installer keeps them, `…\claude\versions\`.
fn is_claude(path: &Path) -> bool {
    let named = |name: Option<&std::ffi::OsStr>, wanted: &str| {
        name.is_some_and(|name| name.eq_ignore_ascii_case(wanted))
    };
    let mut above = path.ancestors().skip(1).map(Path::file_name);
    named(path.file_stem(), "claude")
        || (named(above.next().flatten(), "versions") && named(above.next().flatten(), "claude"))
}

/// Opens a console with `claude attach` on `job`. `default_folder` is the folder Claude Code takes
/// when nothing names one; a job of another folder is known only to a Claude Code told of it.
///
/// # Errors
///
/// When the program does not start.
pub fn open_viewer(program: &Path, job: &Job, default_folder: &Path) -> std::io::Result<()> {
    let words = background_session::attach_words(&job.id)
        .ok_or_else(|| std::io::Error::other("the job's identifier may not be typed"))?;
    crate::system::open_console(
        program,
        &words,
        environment(std::env::vars_os(), job, default_folder),
        crate::home_folder(false).as_deref(),
    )
}

/// What the viewer is given of the app's own variables: all but another folder's name.
fn environment(
    inherited: impl Iterator<Item = (OsString, OsString)>,
    job: &Job,
    default_folder: &Path,
) -> Vec<(OsString, OsString)> {
    let mut variables: Vec<_> = inherited
        .filter(|(name, _)| !name.eq_ignore_ascii_case(FOLDER_VARIABLE))
        .collect();
    if job.folder != default_folder {
        variables.push((FOLDER_VARIABLE.into(), job.folder.clone().into()));
    }
    variables
}

fn record_in(folder: &Path, process_id: i32) -> Option<Vec<u8>> {
    std::fs::read(
        folder
            .join(ClaudeSessionRecord::FOLDER)
            .join(ClaudeSessionRecord::file_name(process_id)),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: i64 = 1_766_000_000;

    /// A Claude folder of the test's own with records in it, removed with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("aw-bg-{name}-{}", std::process::id()));
            std::fs::create_dir_all(folder.join(ClaudeSessionRecord::FOLDER)).unwrap();
            Self(folder)
        }

        fn record(&self, process_id: i32, fields: &str) {
            std::fs::write(
                self.0
                    .join(ClaudeSessionRecord::FOLDER)
                    .join(ClaudeSessionRecord::file_name(process_id)),
                format!(
                    r#"{{"pid":{process_id},"startedAt":{},{fields}}}"#,
                    STARTED * 1000
                ),
            )
            .unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn job(folder: &Folder) -> Job {
        Job {
            id: "1f2e".to_owned(),
            folder: folder.0.clone(),
        }
    }

    #[test]
    fn a_job_is_named_by_the_folder_that_records_its_process() {
        let (first, second) = (Folder::new("first"), Folder::new("second"));
        second.record(41, r#""kind":"bg","jobId":"1f2e""#);
        second.record(42, r#""kind":"interactive""#);
        let folders = [first.0.clone(), second.0.clone()];
        assert_eq!(job_of_process(&folders, 41), Some(job(&second)));
        assert_eq!(job_of_process(&folders, 42), None, "no job of its own");
        assert_eq!(job_of_process(&folders, 43), None, "no record");
        assert_eq!(job_to_attach(&folders, Some(41)), Ok(job(&second)));
        assert_eq!(
            job_to_attach(&folders, Some(42)),
            Err("Claude Code's record of process 42 names no job to attach to".to_owned())
        );
    }

    #[test]
    fn a_viewer_is_a_live_terminal_that_parked_the_job_and_runs_no_other_row() {
        let folder = Folder::new("viewer");
        folder.record(41, r#""kind":"bg","jobId":"1f2e""#);
        folder.record(50, r#""kind":"interactive","parkedJobId":"other""#);
        folder.record(51, r#""kind":"interactive","parkedJobId":"1f2e""#);
        let live = [41, 50, 51];
        let started = |_| Some(Moment::from_unix_seconds(STARTED));
        let none = BTreeSet::new();
        assert_eq!(
            viewer_among(&job(&folder), &live, &none, &started),
            Some(51)
        );
        assert_eq!(
            viewer_among(&job(&folder), &live, &BTreeSet::from([51]), &started),
            None,
            "it went back to a conversation of its own"
        );
        assert_eq!(
            viewer_among(&job(&folder), &[41, 50], &none, &started),
            None
        );
        let later = |_| Some(Moment::from_unix_seconds(STARTED + 3600));
        assert_eq!(
            viewer_among(&job(&folder), &live, &none, &later),
            None,
            "a number given to another process since"
        );
    }

    #[test]
    fn the_console_is_told_the_folder_only_when_it_is_not_the_default_one() {
        let folder = Folder::new("command");
        let pair = |name: &str, value: &str| (OsString::from(name), OsString::from(value));
        let inherited = || vec![pair("Path", "p"), pair("claude_config_dir", "old")].into_iter();
        assert_eq!(
            environment(inherited(), &job(&folder), &folder.0),
            [pair("Path", "p")],
            "taken out of what the app inherited"
        );
        assert_eq!(
            environment(
                inherited(),
                &job(&folder),
                Path::new(r"C:\Users\me\.claude")
            ),
            [
                pair("Path", "p"),
                (FOLDER_VARIABLE.into(), folder.0.clone().into())
            ]
        );
    }

    #[test]
    fn a_job_that_would_need_quoting_opens_nothing() {
        let folder = Folder::new("unsafe");
        let unsafe_job = Job {
            id: "1f2e & calc".to_owned(),
            folder: folder.0.clone(),
        };
        assert!(open_viewer(Path::new("claude.exe"), &unsafe_job, &folder.0).is_err());
    }

    #[test]
    fn claude_is_known_by_its_name_or_by_where_its_versions_lie() {
        assert!(is_claude(Path::new(r"C:\Users\me\.local\bin\claude.exe")));
        assert!(is_claude(Path::new(
            r"C:\Users\me\.local\share\claude\versions\2.1.354.exe"
        )));
        assert!(!is_claude(Path::new(r"C:\Tools\node\versions\22.exe")));
        assert!(!is_claude(Path::new(r"C:\Windows\System32\cmd.exe")));
    }
}
