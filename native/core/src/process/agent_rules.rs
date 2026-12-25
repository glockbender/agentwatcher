//! Which of a hook's ancestors is its agent's process, and what kind of session that process
//! runs — the rules of `AgentProcessRules`, `ClaudeProcessRules` and `CodexProcessRules`.
//!
//! The caller walks the processes and reads their arguments; the rules get the chain as data and
//! a function to ask for arguments, so they can be asked on every system. Paths are read split at
//! `/`, as Swift reads them, unless the caller's `PathSpelling` says `\` separates too and programs
//! carry a suffix (`docs/agent-processes-windows.md`). The install paths they recognise are still
//! the macOS ones. Every live session is found among the numbers of the whole process table
//! (`ClaudeProcessRules::live_sessions`), which the caller lists.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{ClaudeSessionRecord, DiscoveredAgentProcess};
use crate::time::Moment;
use crate::wire::{AgentSource, SessionClientKind};

/// A process as the rules look at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub process_id: i32,
    pub executable_name: String,
    /// Read only by the rules that decide which process is an agent's. It never leaves the
    /// machine.
    pub executable_path: Option<String>,
}

impl ProcessSnapshot {
    pub fn new(process_id: i32, executable_name: &str, executable_path: Option<&str>) -> Self {
        Self {
            process_id,
            executable_name: executable_name.to_owned(),
            executable_path: executable_path.map(str::to_owned),
        }
    }

    /// A process from what the system said about it, or `None` when it said nothing. A process
    /// the system names no path for is still a process — the agent itself, once an update has
    /// deleted the version it runs — and goes by the name it runs under, which no path rule takes
    /// for an agent's.
    pub fn from_system(
        process_id: i32,
        executable_path: Option<&str>,
        command_name: Option<&str>,
    ) -> Option<Self> {
        Self::from_system_spelled(
            process_id,
            executable_path,
            command_name,
            PathSpelling::default(),
        )
    }

    /// The same, from a system that spells paths and names programs as `spelling` says: the
    /// name is the file's name without the program suffix.
    pub fn from_system_spelled(
        process_id: i32,
        executable_path: Option<&str>,
        command_name: Option<&str>,
        spelling: PathSpelling,
    ) -> Option<Self> {
        if let Some(path) = executable_path {
            let name = spelling.program_name(spelling.last_component(path));
            return Some(Self::new(process_id, name, Some(path)));
        }
        command_name.map(|name| Self::new(process_id, name, None))
    }
}

/// How far up the tree a walk goes. A bound is what makes a cycle in the parent chain harmless.
pub const MAXIMUM_ANCESTOR_DEPTH: usize = 16;

/// A process and its ancestors, nearest first, with the system handed in.
///
/// The walk stops where there is no process, not where there is no path: past a deleted version
/// the process with no path is the agent itself.
pub fn ancestor_snapshots(
    first: i32,
    snapshot_of: impl Fn(i32) -> Option<ProcessSnapshot>,
    parent_of: impl Fn(i32) -> Option<i32>,
) -> Vec<ProcessSnapshot> {
    let mut result = Vec::new();
    let mut process_id = first;
    for _ in 0..MAXIMUM_ANCESTOR_DEPTH {
        if process_id <= 1 {
            break;
        }
        let Some(snapshot) = snapshot_of(process_id) else {
            break;
        };
        result.push(snapshot);
        match parent_of(process_id) {
            Some(parent) if parent != process_id => process_id = parent,
            _ => break,
        }
    }
    result
}

/// What a process was started with, or `None` when the system will not say.
pub type ArgumentsOf<'a> = &'a dyn Fn(i32) -> Option<Vec<String>>;

/// Claude Code's own record of a live process, or `None` when there is none. The caller has
/// checked that the record names this process and that its start is the system's start of it
/// (`ClaudeSessionRecord::starts_match`); a record with no start is no record.
pub type LiveRecordOf<'a> = &'a dyn Fn(i32) -> Option<ClaudeSessionRecord>;

/// What the search for live sessions asks the machine about one process.
pub struct LiveProcesses<'a> {
    pub snapshot_of: &'a dyn Fn(i32) -> Option<ProcessSnapshot>,
    pub parent_of: &'a dyn Fn(i32) -> Option<i32>,
    pub arguments_of: ArgumentsOf<'a>,
    /// When the process started, or `None` once it has ended.
    pub started_at: &'a dyn Fn(i32) -> Option<Moment>,
    /// The name of the folder it works in, and never the path (ADR-0001).
    pub project_name: &'a dyn Fn(i32) -> Option<String>,
    /// The app's own process: a Claude Code it starts to ask for the plan's usage is no session.
    pub own_process_id: i32,
}

/// What one agent's sessions look like from the system's side. One implementation per agent,
/// and the only place that tells one agent from another.
pub trait AgentProcessRules {
    /// The process a hook names as its session's, found among the hook's ancestors — nearest
    /// first — or `None` where the process would not tell this session from others.
    fn agent_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32>;

    /// The process that holds this session among others, for a session that has none of its own
    /// and does not run in the agent's desktop application: it lives while the session does, and
    /// nothing else may be asked of it as of the session's own.
    fn shared_host_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32>;

    /// The process of a headless run, which holds that one session and nothing else: a person
    /// may end the run by ending it.
    fn headless_run_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32>;

    /// Where the session runs, or `None` when the ancestry does not make it trustworthy.
    fn client_kind(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<SessionClientKind>;

    /// The session this one was copied from, read from the arguments of the agent's process,
    /// or `None` when it is no copy — raw, for the redactor.
    fn forked_from_session_id(&self, arguments: &[String], session_id: &str) -> Option<String>;

    /// The environment variable in which the agent names its session for every process it
    /// starts.
    fn session_marker_variable(&self) -> &'static str;

    /// The desktop application of this agent's that a program is part of, by the program's path
    /// and named as the system names it, or `None` for a program of no such application.
    fn desktop_application(&self, executable_path: &str) -> Option<&'static str>;

    /// Which kind of host a process is, when it holds many sessions at once and names none of
    /// them. The paths and the arguments are asked for only when the name makes it worth it;
    /// `ancestor_paths` are the programs above the process, for a host that lies outside its
    /// application's folder.
    fn shared_host(
        &self,
        executable_name: &str,
        executable_path: &dyn Fn() -> Option<String>,
        ancestor_paths: &dyn Fn() -> Vec<String>,
        arguments: &dyn Fn() -> Option<Vec<String>>,
    ) -> Option<SharedHostKind>;
}

/// Whose a process that holds many sessions is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SharedHostKind {
    /// The agent's desktop application's: its sessions are the application's chats.
    Application,
    /// A background server of its own, which runs the sessions of every terminal.
    Server,
}

/// The rules for this agent's processes. Claude's read the records through `live_record` and
/// the paths in its arguments as `spelling` says.
pub fn process_rules<'a>(
    source: AgentSource,
    live_record: LiveRecordOf<'a>,
    spelling: PathSpelling,
) -> Box<dyn AgentProcessRules + 'a> {
    match source {
        AgentSource::Claude => Box::new(ClaudeProcessRules::new(live_record).spelling(spelling)),
        AgentSource::Codex => Box::new(CodexProcessRules),
    }
}

/// How the system that answered spells a path and names a program. The rules read paths as macOS
/// spells them unless the caller says otherwise; the system itself is never named here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PathSpelling {
    /// Whether `\` separates the parts of a path as `/` does.
    pub backslash_separates: bool,
    /// The ending a program's file carries and its name does not, such as `.exe`, compared
    /// without regard to letter case; empty where there is none.
    pub program_suffix: &'static str,
}

impl PathSpelling {
    /// Whether the character separates the parts of a path.
    pub fn separates(self, character: char) -> bool {
        character == '/' || (self.backslash_separates && character == '\\')
    }

    /// The last part of a path, as Foundation's `lastPathComponent` gives it: separators at the
    /// end are dropped, a path of separators only is `/`, and an empty path stays empty.
    pub fn last_component(self, path: &str) -> &str {
        let trimmed = path.trim_end_matches(|character| self.separates(character));
        if trimmed.is_empty() {
            return if path.is_empty() { "" } else { "/" };
        }
        trimmed
            .rsplit(|character| self.separates(character))
            .next()
            .unwrap_or(trimmed)
    }

    /// The program's name in its file's name: the file's name without the suffix. The resource
    /// sampler names a process by it too, so that `bash.exe` is the shell `bash`.
    pub fn program_name(self, file_name: &str) -> &str {
        let suffix_start = file_name.len().saturating_sub(self.program_suffix.len());
        match (file_name.get(..suffix_start), file_name.get(suffix_start..)) {
            (Some(name), Some(ending))
                if !self.program_suffix.is_empty()
                    && !name.is_empty()
                    && ending.eq_ignore_ascii_case(self.program_suffix) =>
            {
                name
            }
            _ => file_name,
        }
    }
}

fn no_record(_: i32) -> Option<ClaudeSessionRecord> {
    None
}

/// Claude Code, as the system sees it: a program installed under `…/claude/versions/`, a few
/// long-lived helpers run from the same program, and one session per process a person started.
/// A process is the agent's by its path or by its own record.
#[derive(Clone, Copy)]
pub struct ClaudeProcessRules<'a> {
    live_record: LiveRecordOf<'a>,
    spelling: PathSpelling,
}

impl<'a> ClaudeProcessRules<'a> {
    pub fn new(live_record: LiveRecordOf<'a>) -> Self {
        Self {
            live_record,
            spelling: PathSpelling::default(),
        }
    }

    /// The rules with no record anywhere: a process is the agent's by its path alone.
    pub fn by_path_alone() -> ClaudeProcessRules<'static> {
        ClaudeProcessRules::new(&no_record)
    }

    /// The same rules reading paths as `spelling` says.
    #[must_use]
    pub fn spelling(self, spelling: PathSpelling) -> Self {
        Self { spelling, ..self }
    }

    /// Whether this process is the Claude CLI itself, by its path or by its record.
    fn is_agent_process(&self, snapshot: &ProcessSnapshot) -> bool {
        claude_path(snapshot, self.spelling) || (self.live_record)(snapshot.process_id).is_some()
    }

    /// Whether these are the arguments of `claude -p`: `-p` or `--print` among the words, up to
    /// a `--`, after which every word is the prompt's.
    pub fn is_headless_run(arguments: &[String]) -> bool {
        headless_run(arguments, PathSpelling::default())
    }

    /// Whether a process running the Claude executable is one of the agent's own helpers — or a
    /// viewer of a background session — rather than a session. The list is what was observed.
    pub fn is_helper_command(arguments: &[String]) -> bool {
        helper_command(arguments, PathSpelling::default())
    }

    /// The words a process was started with, after the program itself. A helper renames itself
    /// into the first argument; a program named by its path carries no words there, whatever
    /// spaces the path has.
    pub fn command_words(arguments: &[String]) -> Vec<String> {
        command_words(arguments, PathSpelling::default())
    }
}

fn claude_path(snapshot: &ProcessSnapshot, spelling: PathSpelling) -> bool {
    let Some(path) = snapshot.executable_path.as_deref() else {
        return false;
    };
    let path = path.to_lowercase();
    let mut from_the_end = path_components(&path, spelling).into_iter().rev().skip(1);
    from_the_end.next() == Some("versions") && from_the_end.next() == Some("claude")
}

fn headless_run(arguments: &[String], spelling: PathSpelling) -> bool {
    command_words(arguments, spelling)
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "-p" || word == "--print")
}

fn helper_command(arguments: &[String], spelling: PathSpelling) -> bool {
    let words = command_words(arguments, spelling);
    let Some(subcommand) = words.first() else {
        return false;
    };
    // `claude bg-pty-host …` in one build, `claude --bg-pty-host …` in the next. One `--` and
    // no more.
    let name = subcommand.strip_prefix("--").unwrap_or(subcommand);
    ["daemon", "bg-pty-host", "bg-spare", "attach"].contains(&name)
}

fn command_words(arguments: &[String], spelling: PathSpelling) -> Vec<String> {
    let Some(program) = arguments.first() else {
        return Vec::new();
    };
    let renamed = if program.contains(|character| spelling.separates(character)) {
        Vec::new()
    } else {
        program
            .split(' ')
            .filter(|word| !word.is_empty())
            .skip(1)
            .map(str::to_owned)
            .collect()
    };
    renamed
        .into_iter()
        .chain(arguments.iter().skip(1).cloned())
        .collect()
}

/// Whether these are the arguments of a process running the agent's own program, by the name it
/// was started under: `claude`, a path to a file of that name, or a name `claude …` a process gave
/// itself.
fn the_agents_executable(arguments: &[String], spelling: PathSpelling) -> bool {
    arguments.first().is_some_and(|program| {
        let file_name = program
            .rsplit(|character| spelling.separates(character))
            .next()
            .unwrap_or(program);
        spelling.program_name(file_name) == "claude" || program.starts_with("claude ")
    })
}

impl ClaudeProcessRules<'_> {
    /// Whether the process with `own_process_id` started this one itself, as the app starts a
    /// Claude Code to ask for the plan's usage. The whole chain above is asked, because a shim
    /// can start Claude Code as a grandchild of the app.
    pub fn is_started_by_this_process(
        process_id: i32,
        parent_of: impl Fn(i32) -> Option<i32>,
        own_process_id: i32,
    ) -> bool {
        let mut current = process_id;
        for _ in 0..MAXIMUM_ANCESTOR_DEPTH {
            let Some(parent) = parent_of(current).filter(|parent| *parent > 1) else {
                return false;
            };
            if parent == own_process_id {
                return true;
            }
            current = parent;
        }
        false
    }

    /// Every live Claude session among `process_ids`, the numbers of every process on the
    /// machine, in the order of their numbers.
    ///
    /// One `claude` process a person started is one session. The agent's helpers are dropped
    /// before the ancestry is asked: a helper left among the candidates would hide the session
    /// running under it, since a Claude under another session is that session's own.
    pub fn live_sessions(
        &self,
        process_ids: &[i32],
        machine: &LiveProcesses<'_>,
    ) -> Vec<DiscoveredAgentProcess> {
        let candidates: BTreeSet<i32> = process_ids
            .iter()
            .copied()
            .filter(|&process_id| self.may_be_a_session(process_id, machine))
            .collect();
        candidates
            .iter()
            .filter(|&&process_id| !has_ancestor_in(&candidates, process_id, machine.parent_of))
            .filter_map(|&process_id| {
                let started_at = (machine.started_at)(process_id)?;
                Some(self.session(
                    process_id,
                    started_at,
                    (machine.project_name)(process_id).as_deref(),
                    &ancestor_snapshots(process_id, machine.snapshot_of, machine.parent_of),
                    machine.arguments_of,
                ))
            })
            .collect()
    }

    /// Whether some Claude among `process_ids` was started with exactly these words after the
    /// program — `["attach", "3345bfdf"]` for a viewer of that job. Helpers count: a viewer is one
    /// of the processes `live_sessions` drops.
    pub fn is_running(
        &self,
        process_ids: &[i32],
        words: &[String],
        snapshot_of: &dyn Fn(i32) -> Option<ProcessSnapshot>,
        arguments_of: ArgumentsOf<'_>,
    ) -> bool {
        process_ids
            .iter()
            .filter(|&&process_id| {
                snapshot_of(process_id).is_some_and(|snapshot| self.is_agent_process(&snapshot))
            })
            // Every one is asked, not only up to the first found: over the bridge an answer that
            // is missing is asked for with all the others.
            .filter(|&&process_id| {
                command_words(&arguments_of(process_id).unwrap_or_default(), self.spelling) == words
            })
            .count()
            > 0
    }

    fn may_be_a_session(&self, process_id: i32, machine: &LiveProcesses<'_>) -> bool {
        (machine.snapshot_of)(process_id).is_some_and(|snapshot| self.is_agent_process(&snapshot))
            && !helper_command(
                &(machine.arguments_of)(process_id).unwrap_or_default(),
                self.spelling,
            )
            && !Self::is_started_by_this_process(
                process_id,
                machine.parent_of,
                machine.own_process_id,
            )
    }

    /// One live process as a row describes it: the session its own record names, when it has
    /// one, and the kind of client it runs in.
    pub fn session(
        &self,
        process_id: i32,
        started_at: Moment,
        project_name: Option<&str>,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> DiscoveredAgentProcess {
        DiscoveredAgentProcess {
            source: AgentSource::Claude,
            process_id,
            started_at,
            project_name: project_name.map(str::to_owned),
            known_session_label: (self.live_record)(process_id)
                .and_then(|record| record.session_label()),
            client_kind: self.client_kind(ancestors, arguments_of),
        }
    }
}

/// Whether one of `processes` stands above this one.
fn has_ancestor_in(
    processes: &BTreeSet<i32>,
    process_id: i32,
    parent_of: &dyn Fn(i32) -> Option<i32>,
) -> bool {
    let mut current = process_id;
    for _ in 0..MAXIMUM_ANCESTOR_DEPTH {
        let Some(parent) = parent_of(current).filter(|&parent| parent > 1 && parent != current)
        else {
            return false;
        };
        if processes.contains(&parent) {
            return true;
        }
        current = parent;
    }
    false
}

impl AgentProcessRules for ClaudeProcessRules<'_> {
    fn agent_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        _arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        ancestors
            .iter()
            .find(|snapshot| self.is_agent_process(snapshot))
            .map(|snapshot| snapshot.process_id)
    }

    /// Never: one `claude` process is one session.
    fn shared_host_process_id(
        &self,
        _ancestors: &[ProcessSnapshot],
        _arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        None
    }

    fn headless_run_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        self.agent_process_id(ancestors, arguments_of)
    }

    fn client_kind(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<SessionClientKind> {
        let from_the_agent: Vec<&ProcessSnapshot> = ancestors
            .iter()
            .skip_while(|snapshot| !self.is_agent_process(snapshot))
            .collect();
        // Asked first, of the agent's own process: `claude -p` typed by a session's shell tool
        // would otherwise take that session's kind.
        let agent = from_the_agent.first()?;
        let record = (self.live_record)(agent.process_id);
        if headless_run(
            &arguments_of(agent.process_id).unwrap_or_default(),
            self.spelling,
        ) || record.as_ref().is_some_and(|record| record.is_headless_run)
        {
            return Some(SessionClientKind::Headless);
        }
        // A helper of the agent's — and only of the agent's — at or above the session.
        let runs_under_a_helper = from_the_agent.iter().any(|process| {
            let arguments = arguments_of(process.process_id).unwrap_or_default();
            (self.is_agent_process(process) || the_agents_executable(&arguments, self.spelling))
                && helper_command(&arguments, self.spelling)
        });
        if runs_under_a_helper {
            return Some(SessionClientKind::Background);
        }
        if record.is_some_and(|record| record.is_desktop_session) {
            return Some(SessionClientKind::Desktop);
        }
        Some(SessionClientKind::Cli)
    }

    /// `--fork-session` says the process is a copy, and `--resume` names what it was copied
    /// from — only for the session the process was started for, named by `--session-id`.
    /// Measured on Claude Code 2.1.269: `--resume` names the transcript file, named after the
    /// session, when Claude Code started the copy itself, and the identifier when a person typed
    /// it. No hook field names the original.
    fn forked_from_session_id(&self, arguments: &[String], session_id: &str) -> Option<String> {
        let words = command_words(arguments, self.spelling);
        if !words.iter().any(|word| word == "--fork-session")
            || option_value(&["--session-id"], &words) != Some(session_id)
        {
            return None;
        }
        let resumed = option_value(&["--resume", "-r"], &words)?;
        if !resumed.contains(|character| self.spelling.separates(character)) {
            return Some(resumed.to_owned());
        }
        let identifier = without_extension(self.spelling.last_component(resumed));
        (!identifier.is_empty()).then(|| identifier.to_owned())
    }

    fn session_marker_variable(&self) -> &'static str {
        "CLAUDE_CODE_SESSION_ID"
    }

    fn desktop_application(&self, executable_path: &str) -> Option<&'static str> {
        if starts_with_ignoring_case(executable_path, "/Applications/Claude.app/") {
            return Some("Claude.app");
        }
        CLAUDE_PACKAGE.holds(executable_path).then_some("Claude")
    }

    /// Never: one `claude` process is one session.
    fn shared_host(
        &self,
        _executable_name: &str,
        _executable_path: &dyn Fn() -> Option<String>,
        _ancestor_paths: &dyn Fn() -> Vec<String>,
        _arguments: &dyn Fn() -> Option<Vec<String>>,
    ) -> Option<SharedHostKind> {
        None
    }
}

/// Codex, as the system sees it: a desktop application or a command-line program, and nothing
/// that says which of its sessions a process is.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodexProcessRules;

impl CodexProcessRules {
    /// The application's own program, found among a hook's ancestors. On Windows the `codex` that
    /// holds the threads lies outside the application's package, in the same folder as the one a
    /// person may run in a terminal, so only what stands above it tells them apart. Measured on
    /// Codex Desktop 26.1218.5643.0, Windows 10.0.22621.
    fn is_desktop_process(snapshot: &ProcessSnapshot) -> bool {
        snapshot
            .executable_path
            .as_deref()
            .is_some_and(|path| Self.desktop_application(path).is_some())
    }

    fn is_cli_process(snapshot: &ProcessSnapshot) -> bool {
        let Some(path) = snapshot.executable_path.as_deref() else {
            return false;
        };
        let path = path.to_lowercase();
        let components = path_components(&path, PathSpelling::default());
        snapshot.executable_name.to_lowercase() == "codex"
            && !components.contains(&"chatgpt.app")
            && !components.contains(&"codex.app")
    }

    /// The nearest `codex` above a hook, when nothing above the hook is the desktop application.
    fn nearest_cli_process(ancestors: &[ProcessSnapshot]) -> Option<i32> {
        if ancestors.iter().any(Self::is_desktop_process) {
            return None;
        }
        ancestors
            .iter()
            .find(|snapshot| Self::is_cli_process(snapshot))
            .map(|snapshot| snapshot.process_id)
    }

    /// Whether a `codex` started with these arguments is a server that holds many threads.
    fn is_app_server(arguments: &[String]) -> bool {
        arguments.iter().any(|word| word == "app-server")
    }

    /// Whether it is the background server that every terminal's `codex` shares. Measured on
    /// Codex 0.179.0: `codex app-server --listen unix:// … --managed-daemon`.
    ///
    /// An `app-server` without that mark belongs to the program that started it, as an IDE's
    /// extension does. Such a program was never measured, so its threads are read as those of any
    /// `codex` in a terminal: a click climbs from the server to the program's window.
    fn is_managed_daemon(arguments: &[String]) -> bool {
        Self::is_app_server(arguments) && arguments.iter().any(|word| word == "--managed-daemon")
    }

    /// The ancestors that say whose thread it is: up to the background server, when there is one.
    ///
    /// Above it stands only the client that happened to start it, measured on Codex 0.180.0. Were
    /// that one typed in the desktop application's own terminal, the threads of every terminal
    /// would read as the application's.
    fn up_to_the_server<'a>(
        ancestors: &'a [ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> &'a [ProcessSnapshot] {
        let server = ancestors.iter().position(|snapshot| {
            Self::is_cli_process(snapshot)
                && arguments_of(snapshot.process_id)
                    .is_some_and(|arguments| Self::is_managed_daemon(&arguments))
        });
        server
            .and_then(|server| ancestors.get(..=server))
            .unwrap_or(ancestors)
    }
}

impl AgentProcessRules for CodexProcessRules {
    /// The nearest `codex` above the hook, when it holds this one thread, as `codex --no-daemon`
    /// does. Measured on Codex 0.161.0 and 0.179.0: a hook of such a program is its child.
    ///
    /// None under the desktop application and none under the background server, each of which
    /// holds many threads in one process — and then never the next `codex` above it: a server
    /// started by a client may stand under that client, which shows only one of the server's
    /// threads. A program whose arguments the system will not give is taken for a thread's own.
    fn agent_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        let ancestors = Self::up_to_the_server(ancestors, arguments_of);
        Self::nearest_cli_process(ancestors).filter(|process_id| {
            !arguments_of(*process_id).is_some_and(|arguments| Self::is_managed_daemon(&arguments))
        })
    }

    /// The background server the thread runs in. Measured on Codex 0.179.0: plain `codex` in a
    /// terminal is a client, and its thread's hooks are children of one `codex app-server` all
    /// terminals share.
    fn shared_host_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        let ancestors = Self::up_to_the_server(ancestors, arguments_of);
        Self::nearest_cli_process(ancestors).filter(|process_id| {
            arguments_of(*process_id).is_some_and(|arguments| Self::is_managed_daemon(&arguments))
        })
    }

    /// The nearest `codex` above the hook, wherever the program is installed: the copy inside
    /// ChatGPT.app runs `codex exec` too. Measured on Codex 0.153.4: a hook of `codex exec` is
    /// that process's child, or its shell's; on 0.179.0 it uses no shared server.
    ///
    /// None for any server, and none when the system will not give the arguments: ending the run
    /// ends this process, and a server's end would take every thread with it.
    fn headless_run_process_id(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<i32> {
        ancestors
            .iter()
            .find(|snapshot| snapshot.executable_name.to_lowercase() == "codex")
            .map(|snapshot| snapshot.process_id)
            .filter(|process_id| {
                arguments_of(*process_id).is_some_and(|arguments| !Self::is_app_server(&arguments))
            })
    }

    fn client_kind(
        &self,
        ancestors: &[ProcessSnapshot],
        arguments_of: ArgumentsOf<'_>,
    ) -> Option<SessionClientKind> {
        let ancestors = Self::up_to_the_server(ancestors, arguments_of);
        if ancestors.iter().any(Self::is_desktop_process) {
            return Some(SessionClientKind::Desktop);
        }
        ancestors
            .iter()
            .any(Self::is_cli_process)
            .then_some(SessionClientKind::Cli)
    }

    /// Codex continues a session under a new process without saying so in its arguments.
    fn forked_from_session_id(&self, _arguments: &[String], _session_id: &str) -> Option<String> {
        None
    }

    fn session_marker_variable(&self) -> &'static str {
        "CODEX_THREAD_ID"
    }

    fn desktop_application(&self, executable_path: &str) -> Option<&'static str> {
        let [renamed, bundle, package] = CODEX_APPLICATIONS;
        if starts_with_ignoring_case(executable_path, "/Applications/ChatGPT.app/") {
            return Some(renamed);
        }
        if starts_with_ignoring_case(executable_path, "/Applications/Codex.app/") {
            return Some(bundle);
        }
        CODEX_PACKAGE.holds(executable_path).then_some(package)
    }

    /// The `codex app-server` of the desktop application, which lies inside its bundle on macOS
    /// and runs under its package's program on Windows, and the background server of the
    /// terminals: each holds its threads' commands.
    fn shared_host(
        &self,
        executable_name: &str,
        executable_path: &dyn Fn() -> Option<String>,
        ancestor_paths: &dyn Fn() -> Vec<String>,
        arguments: &dyn Fn() -> Option<Vec<String>>,
    ) -> Option<SharedHostKind> {
        if executable_name.to_lowercase() != "codex" {
            return None;
        }
        let path = executable_path()?;
        let arguments = arguments()?;
        if !Self::is_app_server(&arguments) {
            return None;
        }
        if self.desktop_application(&path).is_some() {
            return Some(SharedHostKind::Application);
        }
        // Before what stands above it is asked: see `up_to_the_server`.
        if Self::is_managed_daemon(&arguments) {
            return Some(SharedHostKind::Server);
        }
        ancestor_paths()
            .iter()
            .any(|path| CODEX_PACKAGE.holds(path))
            .then_some(SharedHostKind::Application)
    }
}

/// The names Codex's desktop application has in a report: its two bundles on macOS and its
/// package on Windows.
pub(crate) const CODEX_APPLICATIONS: [&str; 3] = ["ChatGPT.app", "Codex.app", "ChatGPT"];

/// A Windows package, by the two parts of its name that outlive an update: its folder is
/// `WindowsApps\<name>_<version>_<architecture>__<publisher>`, on whichever drive Windows keeps
/// packages.
struct WindowsPackage {
    name: &'static str,
    publisher: &'static str,
}

/// Measured on Claude.app 19.39161.7.0, Windows 10.0.22621.
const CLAUDE_PACKAGE: WindowsPackage = WindowsPackage {
    name: "claude",
    publisher: "pzs8sxrjxfjjc",
};

/// Measured on Codex Desktop 26.1218.5643.0, Windows 10.0.22621.
const CODEX_PACKAGE: WindowsPackage = WindowsPackage {
    name: "openai.codex",
    publisher: "2p2nqsd0c76g0",
};

impl WindowsPackage {
    /// Whether the program at `path` lies in this package's folder.
    fn holds(&self, path: &str) -> bool {
        let path = path.to_lowercase();
        let mut parts = path
            .split(['\\', '/'])
            .skip_while(|part| *part != "windowsapps");
        let Some(folder) = parts.nth(1) else {
            return false;
        };
        folder.split('_').next() == Some(self.name)
            && folder.rsplit('_').next() == Some(self.publisher)
            && parts.next().is_some()
    }
}

fn starts_with_ignoring_case(path: &str, folder: &str) -> bool {
    path.to_lowercase().starts_with(&folder.to_lowercase())
}

/// The value of an option written either as `--name value` or as `--name=value`; `None` when the
/// option is absent, has no value, or its value is another option.
fn option_value<'w>(names: &[&str], words: &'w [String]) -> Option<&'w str> {
    for (index, word) in words.iter().enumerate() {
        if names.contains(&word.as_str()) {
            let value = words.get(index + 1)?;
            return (!value.is_empty() && !value.starts_with('-')).then_some(value.as_str());
        }
        for name in names {
            if let Some(value) = word
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return (!value.is_empty()).then_some(value);
            }
        }
    }
    None
}

/// The parts of a path as Foundation names them: a leading `/` is a part of its own, and empty
/// parts are dropped.
fn path_components(path: &str, spelling: PathSpelling) -> Vec<&str> {
    let root = path.starts_with('/').then_some("/");
    root.into_iter()
        .chain(
            path.split(|character| spelling.separates(character))
                .filter(|part| !part.is_empty()),
        )
        .collect()
}

/// A file name without its extension; a name that is only an extension, `.jsonl`, keeps it.
fn without_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => stem,
        _ => name,
    }
}
