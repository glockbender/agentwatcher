//! What this machine says about a session, asked of the system the sender runs on.
//!
//! The folder the agent was started with — which of its folders ran the hook, so the app can
//! tell a folder whose hooks run from one whose hooks were never approved — and, from the
//! processes above the hook, the agent's process, the kind of client it runs in and the session
//! it was copied from. `agent_watch_lookup` asks the system about the processes; which of them is
//! the agent's is the core's rule. The session's name and branch are not ported yet
//! (`docs/rust-core-sender.md`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use agent_watch_core::Moment;
use agent_watch_core::agent_folders::{
    default_folder_name, folder_label, reporting_folder, variable_name,
};
use agent_watch_core::process::{
    ClaudeSessionRecord, PathSpelling, ProcessSnapshot, process_rules,
};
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
}

impl System {
    /// The process's own home folder, environment and processes.
    pub fn current() -> Self {
        Self::new(home_folder(), |name| std::env::var_os(name)).with_processes(Processes::current())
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
            .map(|path| components(&path.to_string_lossy()));
        // Without a home folder there is no default one: an empty path stands in and names none.
        let default = self
            .home
            .as_ref()
            .map(|home| components(&home.join(default_folder_name(source)).to_string_lossy()))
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
            .join("sessions")
            .join(format!("{process_id}.json"));
        let record = ClaudeSessionRecord::from_bytes(&std::fs::read(file).ok()?)?;
        let system = (self.processes.start_time)(process_id)?;
        (record.process_id == process_id
            && ClaudeSessionRecord::starts_match(record.started_at?, system))
        .then_some(record)
    }

    /// The facts the processes above this hook give, as `AgentWatchSend` asks them.
    ///
    /// Codex says whether it is `codex exec` in its transcript, which the core does not read
    /// yet: its kind of client stays unsent rather than said wrongly.
    fn process_facts(&self, source: AgentSource, payload: &JsonValue, facts: &mut SessionFacts) {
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
        facts.agent_process_id = rules.agent_process_id(&ancestors);
        if source == AgentSource::Claude {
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
        let mut facts = SessionFacts {
            agent_folder_label: self.agent_folder_label(source, payload),
            ..SessionFacts::default()
        };
        self.process_facts(source, payload, &mut facts);
        Some(facts)
    }
}

/// A string field of the payload.
fn string<'p>(key: &str, payload: &'p JsonValue) -> Option<&'p str> {
    payload
        .as_object()
        .and_then(|fields| fields.get(key))
        .and_then(JsonValue::as_str)
}

/// The parts of a path, the root first, as `agent_folders` counts them.
fn components(path: &str) -> Vec<String> {
    Path::new(path)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The one spelling of a folder both sides hash: links resolved, and on Windows without the
/// `\\?\` the system puts in front of a resolved path. A folder that does not exist keeps the
/// spelling it was given.
///
/// On macOS the app hashes what Foundation's `resolvingSymlinksInPath` gives, which may differ
/// from the system's resolved path for a folder under `/private`; a probe on a Mac settles it
/// before this sender replaces the Swift one there.
pub fn canonical_path(folder: &Path) -> String {
    let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let spelled = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        if let Some(rest) = spelled.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = spelled.strip_prefix(r"\\?\") {
            return rest.to_owned();
        }
    }
    spelled
}

/// The account's home folder. A debug build takes `AGENT_WATCH_HOME_DIR` first, as the app's
/// debug copy does (AGENTS.md, "Local development").
fn home_folder() -> Option<PathBuf> {
    if cfg!(debug_assertions)
        && let Some(home) = std::env::var_os("AGENT_WATCH_HOME_DIR").filter(|home| !home.is_empty())
    {
        return Some(PathBuf::from(home));
    }
    std::env::home_dir().filter(|home| home.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_watch_core::wire::SessionClientKind;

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

    /// `codex exec` names its process; its kind waits for the transcript to be read.
    #[test]
    fn a_codex_hook_names_its_codex_and_no_kind() {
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
        let machine = windows_machine("codex", &[], chain, BTreeMap::new(), Some(RECORDED_START));
        let facts = machine.facts(AgentSource::Codex, &json!({})).unwrap();
        assert_eq!(facts.agent_process_id, Some(200));
        assert_eq!(facts.client_kind, None);
        assert_eq!(facts.forked_from_session_id, None);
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
}
