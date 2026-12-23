//! What this machine says about a session, asked of the system the sender runs on.
//!
//! The folder the agent was started with — which of its folders ran the hook, so the app can
//! tell a folder whose hooks run from one whose hooks were never approved — and, from the
//! processes above the hook, the agent's process, the kind of client it runs in and the session
//! it was copied from. `agent_watch_lookup` asks the system about the processes; which of them is
//! the agent's is the core's rule. What the session is called, its project and branch, and whether
//! a Codex hook is about a thread a person started are read out of the agent's own files by the
//! core's `session_description`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use agent_watch_core::Moment;
use agent_watch_core::agent_folders::{
    default_folder_name, folder_label, reporting_folder, variable_name,
};
use agent_watch_core::process::{
    ClaudeSessionRecord, PathSpelling, ProcessSnapshot, process_rules,
};
use agent_watch_core::session_description::{TitleFiles, resolve, resolve_codex_session};
use agent_watch_core::transcript_locator::CODEX_THREAD_INDEX_NAME;
use agent_watch_core::wire::{SessionClientKind, SessionDescription};
use agent_watch_core::{AgentSource, JsonValue, SessionFacts};

use crate::Machine;

/// An environment: the value of a variable by its name.
type Environment = Box<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// What the system says about processes: the twin of `agent_watch_lookup`, so a test can state
/// it instead of needing processes that really run.
pub struct Processes {
    /// The processes above this one, nearest first.
    pub ancestors: Box<dyn Fn() -> Vec<ProcessSnapshot> + Send + Sync>,
    /// What a process was started with, the program first.
    pub arguments: Box<dyn Fn(i32) -> Option<Vec<String>> + Send + Sync>,
    /// When the system created a process.
    pub start_time: Box<dyn Fn(i32) -> Option<Moment> + Send + Sync>,
    /// How the system spells paths in what it answers.
    pub spelling: PathSpelling,
}

impl Processes {
    /// The processes of the system this sender runs on.
    pub fn current() -> Self {
        Self {
            ancestors: Box::new(agent_watch_lookup::ancestors),
            arguments: Box::new(agent_watch_lookup::command_arguments),
            start_time: Box::new(agent_watch_lookup::start_time),
            spelling: agent_watch_lookup::PATH_SPELLING,
        }
    }

    /// A system that says nothing about any process.
    pub fn none() -> Self {
        Self {
            ancestors: Box::new(Vec::new),
            arguments: Box::new(|_| None),
            start_time: Box::new(|_| None),
            spelling: PathSpelling::default(),
        }
    }
}

/// The machine the sender runs on, with the environment it was started in.
pub struct System {
    home: Option<PathBuf>,
    variable: Environment,
    processes: Processes,
    follows_codex_home: bool,
}

impl System {
    /// The process's own home folder, environment and processes.
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        let development = crate::app_folder::Build::current().development;
        #[cfg(not(target_os = "macos"))]
        let development = false;
        Self::new(home_folder(), |name| std::env::var_os(name))
            .with_processes(Processes::current())
            .following_codex_home(!development)
    }

    /// A machine whose home folder is `home`, whose environment answers `variable`, and which
    /// says nothing about processes.
    pub fn new(
        home: Option<PathBuf>,
        variable: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static,
    ) -> Self {
        Self {
            home,
            variable: Box::new(variable),
            processes: Processes::none(),
            follows_codex_home: true,
        }
    }

    /// The same machine, finding Codex's index of named threads by `CODEX_HOME` or not. A
    /// development build on macOS does not: its Codex lives in its own home, under which the
    /// index is found whatever `CODEX_HOME` says.
    #[must_use]
    pub fn following_codex_home(self, follows: bool) -> Self {
        Self {
            follows_codex_home: follows,
            ..self
        }
    }

    /// The same machine, answering about processes as `processes` does.
    #[must_use]
    pub fn with_processes(self, processes: Processes) -> Self {
        Self { processes, ..self }
    }

    /// The folder the agent that ran this hook was started with, or `None` when nothing names
    /// one: no transcript of the agent's shape, no absolute variable, no home.
    fn agent_folder(&self, source: AgentSource, transcript: Option<&str>) -> Option<PathBuf> {
        let transcript = transcript.map(components);
        let variable = (self.variable)(variable_name(source))
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(components);
        // Without a home folder there is no default one: an empty path stands in and names none.
        let default = self
            .home
            .as_ref()
            .map(|home| components(home.join(default_folder_name(source))))
            .unwrap_or_default();
        let folder = reporting_folder(source, transcript.as_deref(), variable.as_deref(), &default);
        (!folder.is_empty()).then(|| folder.iter().collect())
    }

    fn agent_folder_label(&self, source: AgentSource, payload: &JsonValue) -> Option<String> {
        let folder = self.agent_folder(source, string("transcript_path", payload))?;
        Some(folder_label(&canonical_path(&folder)))
    }

    /// Claude Code's record of this live process, as `ClaudeSessionRegistry` reads it: the file
    /// named after the process in the folder this hook's Claude was started with — never a
    /// listing of the folder — naming that process, with a start the system agrees with.
    fn live_claude_record(&self, process_id: i32) -> Option<ClaudeSessionRecord> {
        let file = self
            .agent_folder(AgentSource::Claude, None)?
            .join(ClaudeSessionRecord::FOLDER)
            .join(ClaudeSessionRecord::file_name(process_id));
        ClaudeSessionRecord::live(
            &read_head(file, MAXIMUM_RECORD_BYTE_COUNT)?,
            process_id,
            (self.processes.start_time)(process_id),
        )
    }

    /// Codex's index of named threads. It follows `CODEX_HOME` whatever it says, as Codex and the
    /// Swift sender do — a relative value is relative to where the hook runs — unless told not to
    /// (`following_codex_home`), and is otherwise in the default folder; with neither there is
    /// none.
    fn codex_index_path(&self) -> Option<PathBuf> {
        let folder = self
            .follows_codex_home
            .then(|| (self.variable)(variable_name(AgentSource::Codex)))
            .flatten()
            .map(PathBuf::from)
            .or_else(|| {
                let home = self.home.as_ref()?;
                Some(home.join(default_folder_name(AgentSource::Codex)))
            })?;
        Some(folder.join(CODEX_THREAD_INDEX_NAME))
    }

    /// What the session says about itself in its files, and whether it is a `codex exec` run;
    /// `None` for a Codex hook about a thread no person started, which is not sent at all.
    fn described(
        &self,
        source: AgentSource,
        payload: &JsonValue,
    ) -> Option<(Option<SessionDescription>, bool)> {
        let files = TitleFiles {
            read_tail: &|path: &str, byte_count| read_tail(path, byte_count),
            read_head: &|path: &str, byte_count| read_head(path, byte_count),
        };
        let index = self
            .codex_index_path()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let spelling = self.processes.spelling;
        match source {
            AgentSource::Claude => {
                Some((resolve(source, payload, &index, &files, spelling), false))
            }
            AgentSource::Codex => {
                let resolution = resolve_codex_session(payload, &index, &files, spelling);
                resolution
                    .is_admitted
                    .then_some((resolution.description, resolution.is_headless_run))
            }
        }
    }

    /// The facts the processes above this hook give, as `AgentWatchSend` asks them. A `codex
    /// exec` run, as its transcript says, is its process's only thread: its process is named
    /// wherever the program is installed, and its kind is headless.
    fn process_facts(
        &self,
        source: AgentSource,
        payload: &JsonValue,
        headless_run: bool,
        facts: &mut SessionFacts,
    ) {
        // The transcript says it, whatever the processes say: a system that answers nothing
        // about them still sends the kind.
        if headless_run {
            facts.client_kind = Some(SessionClientKind::Headless);
        }
        let ancestors = (self.processes.ancestors)();
        if ancestors.is_empty() {
            return;
        }
        let records: RefCell<BTreeMap<i32, Option<ClaudeSessionRecord>>> = RefCell::default();
        let live_record = |process_id: i32| -> Option<ClaudeSessionRecord> {
            if source != AgentSource::Claude {
                return None;
            }
            records
                .borrow_mut()
                .entry(process_id)
                .or_insert_with(|| self.live_claude_record(process_id))
                .clone()
        };
        let arguments = |process_id: i32| (self.processes.arguments)(process_id);
        let rules = process_rules(source, &live_record, self.processes.spelling);
        facts.shared_host_process_id = rules.shared_host_process_id(&ancestors, &arguments);
        // A thread that `codex exec` began keeps saying so in its transcript after a person
        // resumes it in a terminal. The server never runs `codex exec` (measured on Codex
        // 0.179.0), so a thread in it is on somebody's screen.
        if headless_run && facts.shared_host_process_id.is_none() {
            facts.agent_process_id = rules.headless_run_process_id(&ancestors, &arguments);
        } else {
            facts.agent_process_id = rules.agent_process_id(&ancestors, &arguments);
            facts.client_kind = rules.client_kind(&ancestors, &arguments);
        }
        facts.forked_from_session_id = string("session_id", payload).and_then(|session_id| {
            let arguments = (self.processes.arguments)(facts.agent_process_id?)?;
            rules.forked_from_session_id(&arguments, session_id)
        });
    }
}

impl Machine for System {
    fn facts(&self, source: AgentSource, payload: &JsonValue) -> Option<SessionFacts> {
        // ChatGPT.app runs the hooks for the internal session that names a new thread too;
        // withholding it here keeps that turn out of session state altogether.
        let (description, headless_run) = self.described(source, payload)?;
        let mut facts = SessionFacts {
            description,
            agent_folder_label: self.agent_folder_label(source, payload),
            ..SessionFacts::default()
        };
        self.process_facts(source, payload, headless_run, &mut facts);
        Some(facts)
    }
}

/// The most of a Claude Code session record read. A record is a few hundred bytes; the cap keeps
/// a stray large file from holding up the hook, which reads it before its delivery deadline
/// starts.
const MAXIMUM_RECORD_BYTE_COUNT: usize = 64 * 1024;

/// At most `byte_count` bytes from the end of a file: all of it when it is shorter.
fn read_tail(path: impl AsRef<Path>, byte_count: usize) -> Option<Vec<u8>> {
    if byte_count == 0 {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(u64::try_from(byte_count).unwrap_or(u64::MAX));
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    Some(tail)
}

/// At most `byte_count` bytes from the start of a file.
fn read_head(path: impl AsRef<Path>, byte_count: usize) -> Option<Vec<u8>> {
    if byte_count == 0 {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(u64::try_from(byte_count).unwrap_or(u64::MAX))
        .read_to_end(&mut head)
        .ok()?;
    Some(head)
}

/// A string field of the payload.
fn string<'p>(key: &str, payload: &'p JsonValue) -> Option<&'p str> {
    payload
        .as_object()
        .and_then(|fields| fields.get(key))
        .and_then(JsonValue::as_str)
}

/// The parts of a path, the root first, as `agent_folders` counts them.
fn components(path: impl AsRef<Path>) -> Vec<String> {
    path.as_ref()
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The one spelling of a folder both sides hash: links resolved, and on Windows in the core's
/// plain spelling (`file_names::plain_spelling`), which drops the `\\?\` the system puts in
/// front of a resolved path where the plain form names the same folder. A folder that does not
/// exist keeps the spelling it was given.
///
/// On macOS the app hashes what Foundation's `resolvingSymlinksInPath` and
/// `standardizedFileURL` give, measured on macOS 27.2 against the Swift sender. A folder that does
/// not exist is only tidied: `.` and `..` are worked out from the spelling, and no link is
/// resolved, even when the tidied path exists. Either way `/private` goes from the front when the
/// rest names an existing file: `/private/tmp/x` is `/tmp/x` to the app.
pub fn canonical_path(folder: &Path) -> String {
    let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| {
        if cfg!(target_os = "macos") {
            tidied(folder)
        } else {
            folder.to_owned()
        }
    });
    let spelled = resolved.to_string_lossy().into_owned();
    if cfg!(target_os = "macos")
        && let Some(rest) = spelled.strip_prefix("/private/")
        && Path::new("/").join(rest).exists()
    {
        return format!("/{rest}");
    }
    if cfg!(windows) {
        return agent_watch_core::file_names::plain_spelling(&spelled).into_owned();
    }
    spelled
}

/// `path` with `.` dropped and each `..` taking away the part before it, from the spelling alone,
/// as Foundation's `standardizedFileURL` does; `..` at the root stays at the root.
pub(crate) fn tidied(path: &Path) -> PathBuf {
    let mut tidied = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                tidied.pop();
            }
            other => tidied.push(other),
        }
    }
    tidied
}

/// The home a debug build takes from `AGENT_WATCH_HOME_DIR`, as the app's debug copy does
/// (AGENTS.md, "Local development"). Only an absolute one: a hook runs in the agent's folder, so
/// a relative value would name another folder than it names to the app.
pub(crate) fn debug_home(
    variable: impl Fn(&str) -> Option<String>,
    debug: bool,
) -> Option<PathBuf> {
    debug
        .then(|| variable("AGENT_WATCH_HOME_DIR"))
        .flatten()
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
}

/// The home whose agents a hook reports on: `debug_home` first. On macOS the rest is the app's
/// rule too (`app_folder::home`): the home Foundation gives, whatever `HOME` says, or the
/// development build's own.
fn home_folder() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name)?.into_string().ok();
    #[cfg(target_os = "macos")]
    {
        let home = crate::app_folder::machine_home(variable);
        crate::app_folder::home(
            variable,
            crate::app_folder::Build::current(),
            home.as_deref(),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        debug_home(variable, cfg!(debug_assertions))
            .or_else(|| std::env::home_dir().filter(|home| home.is_absolute()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload as the sender reads one.
    macro_rules! json {
        ($($payload:tt)+) => {
            serde_json::from_value::<JsonValue>(serde_json::json!($($payload)+)).unwrap()
        };
    }

    fn temporary(label: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("agent-watch-sender-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn label_of(folder: &Path) -> String {
        folder_label(&canonical_path(folder))
    }

    #[test]
    fn the_transcript_names_the_folder_first() {
        let root = temporary("transcript");
        let home = root.join("home");
        let named = root.join("named");
        let elsewhere = root.join("elsewhere");
        let transcript = named.join("projects").join("p").join("s.jsonl");
        let system = System::new(Some(home), move |name| {
            (name == "CLAUDE_CONFIG_DIR").then(|| elsewhere.clone().into_os_string())
        });
        let payload = json!({"transcript_path": transcript.to_str().unwrap()});
        assert_eq!(
            system.agent_folder_label(AgentSource::Claude, &payload),
            Some(label_of(&named))
        );

        let codex = named
            .join("sessions")
            .join("2026")
            .join("12")
            .join("08")
            .join("rollout-x.jsonl");
        let payload = json!({"transcript_path": codex.to_str().unwrap()});
        assert_eq!(
            System::new(None, |_| None).agent_folder_label(AgentSource::Codex, &payload),
            Some(label_of(&named))
        );
    }

    #[test]
    fn the_variable_and_then_the_default_folder_stand_in_for_a_transcript() {
        let root = temporary("fallback");
        let home = root.join("home");
        let moved = root.join("moved");
        let other_shape = json!({"transcript_path": root.join("x.jsonl").to_str().unwrap()});
        let with_variable = System::new(Some(home.clone()), {
            let moved = moved.clone();
            move |name| (name == "CODEX_HOME").then(|| moved.clone().into_os_string())
        });
        assert_eq!(
            with_variable.agent_folder_label(AgentSource::Codex, &other_shape),
            Some(label_of(&moved))
        );
        assert_eq!(
            with_variable.agent_folder_label(AgentSource::Claude, &json!({})),
            Some(label_of(&home.join(".claude")))
        );
        // A relative variable says nothing about where it is relative to.
        let relative = System::new(Some(home.clone()), |_| Some("relative".into()));
        assert_eq!(
            relative.agent_folder_label(AgentSource::Codex, &json!({})),
            Some(label_of(&home.join(".codex")))
        );
        assert_eq!(
            System::new(None, |_| None).agent_folder_label(AgentSource::Codex, &json!({})),
            None
        );
    }

    const WINDOWS: PathSpelling = PathSpelling {
        backslash_separates: true,
        program_suffix: ".exe",
    };

    /// The start `procStart` `134410381991809794` names: hundreds of nanoseconds since 1601.
    const RECORDED_START: Moment = Moment::from_unix_nanoseconds(1_796_564_599_180_979_400);

    /// A Windows machine whose home holds Claude's records and whose processes are as given.
    fn windows_machine(
        label: &str,
        records: &[(i32, &str)],
        ancestors: Vec<ProcessSnapshot>,
        arguments: BTreeMap<i32, Vec<String>>,
        start: Option<Moment>,
    ) -> System {
        let home = temporary(label);
        let sessions = home.join(".claude").join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        for (process_id, record) in records {
            std::fs::write(sessions.join(format!("{process_id}.json")), record).unwrap();
        }
        System::new(Some(home), |_| None).with_processes(Processes {
            ancestors: Box::new(move || ancestors.clone()),
            arguments: Box::new(move |process_id| arguments.get(&process_id).cloned()),
            start_time: Box::new(move |_| start),
            spelling: WINDOWS,
        })
    }

    fn claude_desktop_chain() -> Vec<ProcessSnapshot> {
        vec![
            ProcessSnapshot::new(500, "cmd", Some(r"C:\Windows\System32\cmd.exe")),
            ProcessSnapshot::new(
                400,
                "claude",
                Some(
                    r"C:\Users\someone\AppData\Local\Claude-Data\claude_x\claude-code\2.1.335\b4\claude.exe",
                ),
            ),
        ]
    }

    /// Claude Desktop's Claude Code runs from no path the rule knows; its own record, with the
    /// start Windows writes, names it and says it is a desktop session.
    #[test]
    fn a_windows_claude_is_known_by_its_record_and_its_start() {
        let record =
            r#"{"pid":400,"procStart":"134410381991809794","entrypoint":"claude-desktop"}"#;
        let machine = windows_machine(
            "record",
            &[(400, record)],
            claude_desktop_chain(),
            BTreeMap::new(),
            Some(RECORDED_START),
        );
        let facts = machine.facts(AgentSource::Claude, &json!({})).unwrap();
        assert_eq!(facts.agent_process_id, Some(400));
        assert_eq!(facts.client_kind, Some(SessionClientKind::Desktop));

        // A number handed out again: the record's start is not the process's.
        let stranger = windows_machine(
            "stranger",
            &[(400, record)],
            claude_desktop_chain(),
            BTreeMap::new(),
            Some(Moment::from_unix_seconds(1_796_564_599 + 3_600)),
        );
        let facts = stranger.facts(AgentSource::Claude, &json!({})).unwrap();
        assert_eq!(facts.agent_process_id, None);
        assert_eq!(facts.client_kind, None);

        // A start the system does not give, as for a process already gone: the record is not
        // taken on its word.
        let unknown = windows_machine(
            "unknown-start",
            &[(400, record)],
            claude_desktop_chain(),
            BTreeMap::new(),
            None,
        );
        let facts = unknown.facts(AgentSource::Claude, &json!({})).unwrap();
        assert_eq!(facts.agent_process_id, None);
        assert_eq!(facts.client_kind, None);
    }

    /// A copy names the session it continues by its transcript's Windows path.
    #[test]
    fn a_windows_fork_names_its_original() {
        let record = r#"{"pid":400,"procStart":"134410381991809794"}"#;
        let arguments = BTreeMap::from([(
            400,
            agent_watch_core::process::command_line_arguments(
                r"C:\Users\someone\.local\bin\claude.exe --session-id b95a16c1 --fork-session --resume C:\Users\someone\.claude\projects\x\ab007d7a.jsonl",
            ),
        )]);
        let machine = windows_machine(
            "fork",
            &[(400, record)],
            claude_desktop_chain(),
            arguments,
            Some(RECORDED_START),
        );
        let facts = machine
            .facts(AgentSource::Claude, &json!({"session_id": "b95a16c1"}))
            .unwrap();
        assert_eq!(facts.agent_process_id, Some(400));
        assert_eq!(facts.client_kind, Some(SessionClientKind::Cli));
        assert_eq!(facts.forked_from_session_id.as_deref(), Some("ab007d7a"));
    }

    /// The `codex` of Codex Desktop holds every thread and is no thread's own. Measured on Codex
    /// Desktop 26.1218.5643.0, Windows 10.0.22621.
    #[test]
    fn a_codex_desktop_thread_on_windows_is_the_apps_and_names_no_process() {
        let app = Some(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        );
        let codex = Some(r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\0a\codex.exe");
        let machine = windows_machine(
            "codex-desktop",
            &[],
            vec![
                ProcessSnapshot::new(200, "codex", codex),
                ProcessSnapshot::new(150, "ChatGPT", app),
                ProcessSnapshot::new(100, "ChatGPT", app),
            ],
            BTreeMap::new(),
            Some(RECORDED_START),
        );
        let transcript = temporary("codex-desktop").join("rollout-chat.jsonl");
        let meta = r#"{"type":"session_meta","payload":{"id":"chat","source":"vscode","thread_source":"user"}}"#;
        std::fs::write(&transcript, format!("{meta}\n")).unwrap();
        let payload = json!({"session_id": "chat", "transcript_path": transcript.to_str()});

        let facts = machine.facts(AgentSource::Codex, &payload).unwrap();
        assert_eq!(facts.agent_process_id, None);
        assert_eq!(facts.client_kind, Some(SessionClientKind::Desktop));
    }

    /// A Codex hook is described by the thread's own files: `codex exec`, as its transcript says,
    /// is a headless run of its `codex`; a thread typed into a window is a terminal one and takes
    /// its name from the index; a hook about a thread no person started is not sent.
    #[test]
    fn a_codex_hook_is_described_by_its_transcript_and_index() {
        let chain = vec![
            ProcessSnapshot::new(
                300,
                "powershell",
                Some(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            ),
            ProcessSnapshot::new(
                200,
                "codex",
                Some(r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\0a\codex.exe"),
            ),
        ];
        let arguments = BTreeMap::from([(200, vec!["codex".to_owned(), "exec".to_owned()])]);
        let machine = windows_machine("codex", &[], chain, arguments, Some(RECORDED_START));
        let home = temporary("codex");
        let transcript = |session_id: &str, source: &str| {
            let path = home.join(format!("rollout-{session_id}.jsonl"));
            let meta = format!(
                r#"{{"type":"session_meta","payload":{{"id":"{session_id}","source":"{source}","thread_source":"user"}}}}"#
            );
            std::fs::write(&path, format!("{meta}\n")).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let payload = |session_id: &str, transcript: Option<String>| {
            json!({
                "session_id": session_id,
                "cwd": r"C:\Users\someone\Projects\agent-watch",
                "transcript_path": transcript,
            })
        };

        let exec = machine
            .facts(
                AgentSource::Codex,
                &payload("exec-run", Some(transcript("exec-run", "exec"))),
            )
            .unwrap();
        assert_eq!(exec.agent_process_id, Some(200));
        assert_eq!(exec.client_kind, Some(SessionClientKind::Headless));
        assert_eq!(
            exec.description,
            Some(SessionDescription {
                project_name: Some("agent-watch".to_owned()),
                ..SessionDescription::default()
            })
        );
        assert_eq!(exec.forked_from_session_id, None);

        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(
            home.join(".codex").join("session_index.jsonl"),
            "{\"id\":\"typed\",\"thread_name\":\"Имя потока\"}\n",
        )
        .unwrap();
        let typed = machine
            .facts(
                AgentSource::Codex,
                &payload("typed", Some(transcript("typed", "cli"))),
            )
            .unwrap();
        assert_eq!(typed.agent_process_id, Some(200));
        assert_eq!(typed.client_kind, Some(SessionClientKind::Cli));
        assert_eq!(
            typed
                .description
                .and_then(|description| description.title)
                .as_deref(),
            Some("Имя потока")
        );

        // The session ChatGPT.app runs to name a thread: no transcript, not in the index.
        assert_eq!(
            machine.facts(AgentSource::Codex, &payload("namer", None)),
            None
        );

        // A system that says nothing about processes, as a Unix other than macOS does:
        // the transcript alone still makes the run headless.
        let unasked = System::new(Some(home.clone()), |_| None);
        let exec = unasked
            .facts(
                AgentSource::Codex,
                &payload("exec-run", Some(transcript("exec-run", "exec"))),
            )
            .unwrap();
        assert_eq!(exec.client_kind, Some(SessionClientKind::Headless));
        assert_eq!(exec.agent_process_id, None);
    }

    /// A thread in the background server names the server beside its own process, which it has
    /// none of. Measured on Codex 0.179.0, macOS 26.6.2: the server is the hook's parent.
    #[test]
    fn a_codex_thread_in_the_shared_server_names_the_server_apart() {
        let words = [
            "codex",
            "app-server",
            "--listen",
            "unix://",
            "--managed-daemon",
        ];
        let machine = windows_machine(
            "codex-server",
            &[],
            vec![ProcessSnapshot::new(
                897,
                "codex",
                Some(r"C:\Users\someone\.codex\packages\app-server-daemon\bin\codex.exe"),
            )],
            BTreeMap::from([(897, words.map(str::to_owned).to_vec())]),
            Some(RECORDED_START),
        );
        // The second began as `codex exec` and was resumed in a terminal.
        for source in ["cli", "exec"] {
            let transcript = temporary("codex-server").join(format!("rollout-{source}.jsonl"));
            let meta = format!(
                r#"{{"type":"session_meta","payload":{{"id":"{source}","source":"{source}","thread_source":"user"}}}}"#
            );
            std::fs::write(&transcript, format!("{meta}\n")).unwrap();
            let payload = json!({"session_id": source, "transcript_path": transcript.to_str()});

            let facts = machine.facts(AgentSource::Codex, &payload).unwrap();
            assert_eq!(facts.agent_process_id, None, "{source}");
            assert_eq!(facts.shared_host_process_id, Some(897), "{source}");
            assert_eq!(facts.client_kind, Some(SessionClientKind::Cli), "{source}");
        }
    }

    /// Codex's index follows `CODEX_HOME` whenever it is set, and is in the default folder
    /// otherwise.
    #[test]
    fn the_codex_index_path_follows_codex_home_when_it_is_set() {
        let home = temporary("index-path");
        let moved = home.join("elsewhere");
        let with_variable = System::new(Some(home.clone()), {
            let moved = moved.clone();
            move |name| (name == "CODEX_HOME").then(|| moved.clone().into_os_string())
        });
        assert_eq!(
            with_variable.codex_index_path(),
            Some(moved.join("session_index.jsonl"))
        );
        assert_eq!(
            System::new(Some(home.clone()), |_| None).codex_index_path(),
            Some(home.join(".codex").join("session_index.jsonl"))
        );
        assert_eq!(System::new(None, |_| None).codex_index_path(), None);
        assert_eq!(
            with_variable.following_codex_home(false).codex_index_path(),
            Some(home.join(".codex").join("session_index.jsonl")),
            "a development build reads its own home's index"
        );
    }

    /// Only a debug build reads the home it is given, and only an absolute one: the hook runs in
    /// the agent's folder, where a relative value names another folder than it does to the app.
    #[test]
    fn a_debug_home_is_taken_only_when_absolute() {
        let given = |value: &'static str| {
            move |name: &str| (name == "AGENT_WATCH_HOME_DIR").then(|| value.to_owned())
        };
        let absolute = if cfg!(windows) {
            r"C:\home"
        } else {
            "/tmp/home"
        };
        assert_eq!(
            debug_home(given(absolute), true),
            Some(PathBuf::from(absolute))
        );
        assert_eq!(debug_home(given(absolute), false), None);
        assert_eq!(debug_home(given("../home"), true), None);
        assert_eq!(debug_home(given(""), true), None);
    }

    /// The real reads: the end of a long file, a short file whole, nothing from an empty window
    /// or a missing file.
    #[test]
    fn the_live_read_returns_only_the_tail_of_a_long_file() {
        let folder = temporary("reads");
        let long = folder.join("long.jsonl");
        std::fs::write(&long, format!("{}TAIL", "a".repeat(500))).unwrap();
        let long = long.to_str().unwrap();
        assert_eq!(
            read_tail(long, 16).as_deref(),
            Some(&b"aaaaaaaaaaaaTAIL"[..])
        );
        assert_eq!(read_head(long, 4).as_deref(), Some(&b"aaaa"[..]));

        let short = folder.join("short.jsonl");
        std::fs::write(&short, "короткий").unwrap();
        let short = short.to_str().unwrap();
        assert_eq!(
            read_tail(short, 64 * 1024),
            Some("короткий".as_bytes().to_vec())
        );
        assert_eq!(
            read_tail(short, usize::MAX),
            Some("короткий".as_bytes().to_vec())
        );

        assert_eq!(read_tail(short, 0), None);
        let missing = folder.join("missing.jsonl");
        assert_eq!(read_tail(missing.to_str().unwrap(), 1024), None);
    }

    #[test]
    fn a_folder_is_hashed_in_one_spelling() {
        let root = temporary("spelling");
        let folder = root.join("agent");
        std::fs::create_dir_all(&folder).unwrap();
        let roundabout = root.join("agent").join("..").join("agent");
        assert_eq!(canonical_path(&roundabout), canonical_path(&folder));
        assert!(!canonical_path(&folder).starts_with(r"\\?\"));
        let missing = root.join("missing");
        assert_eq!(canonical_path(&missing), missing.to_string_lossy());
    }

    /// Foundation's spelling on macOS: `/private` goes when the rest names an existing file.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_under_private_is_spelled_without_it_as_foundation_does() {
        let root = temporary("private");
        std::fs::create_dir_all(&root).unwrap();
        let resolved = std::fs::canonicalize(&root).unwrap();
        let spelled = canonical_path(&root);
        if let Some(rest) = resolved.to_string_lossy().strip_prefix("/private") {
            assert_eq!(spelled, rest, "{}", resolved.display());
        }
        assert_eq!(canonical_path(Path::new("/private/tmp")), "/tmp");
        assert_eq!(canonical_path(Path::new("/tmp")), "/tmp");
        assert_eq!(canonical_path(Path::new("/private")), "/private");
    }

    /// A folder that does not exist is tidied from its spelling alone, as Foundation does.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_folder_is_tidied_from_its_spelling() {
        assert_eq!(
            canonical_path(Path::new("/nowhere/a/..//b/./c/")),
            "/nowhere/b/c"
        );
        assert_eq!(canonical_path(Path::new("/../../nowhere")), "/nowhere");
        assert_eq!(canonical_path(Path::new("/nowhere/../tmp")), "/tmp");
        assert_eq!(
            canonical_path(Path::new("/private/nowhere/../tmp/missing")),
            "/private/tmp/missing"
        );
    }

    /// Even when the tidied path exists, a link in it stays: Foundation does not resolve a path
    /// that did not exist as it was spelled.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_link_in_a_missing_folder_is_not_resolved() {
        let root = temporary("missing-link");
        std::fs::create_dir_all(&root).unwrap();
        let link = root.join("link");
        if !link.exists() {
            std::os::unix::fs::symlink("/usr", &link).unwrap();
        }
        assert_eq!(
            canonical_path(&root.join("missing/../link/lib")),
            format!("{}/link/lib", canonical_path(&root))
        );
        assert_eq!(canonical_path(&link.join("lib")), "/usr/lib");
    }
}
