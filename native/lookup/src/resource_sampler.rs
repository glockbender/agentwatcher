//! Reads from the system the processes that can belong to an agent's session and what each of
//! them costs: the twin of `ProcessResourceSampler`.
//!
//! Three kinds of tree are read: below the processes of the rows the app names, below every
//! shared host (Codex's `app-server`), and below every orphan whose environment names a session.
//! Which session each process belongs to is decided elsewhere, by the core's
//! `resource_attribution`: this only asks the machine.
//!
//! The machine is a `ProcessKernel` of functions a test can replace. Where Windows differs from
//! macOS, the kernel says so: which process adopts an orphan, whether a parent's number may now
//! be another process's, and how paths are spelled and compared.

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::process::{
    AgentProcessRules, ClaudeSessionRecord, PathSpelling, process_rules,
};
use agent_watch_core::resources::{
    DesktopApplication, MachineMemory, ProcessTable, ProcessorTicks, ResourceUsage, SampledProcess,
    SessionMarker, SharedAgentHost,
};
use agent_watch_core::{AgentSource, Moment, label_for_raw_identifier};

/// What the system says about a process in one cheap call, asked of every process on the
/// machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessBasics {
    pub parent_process_id: i32,
    /// The account the process runs as, in the system's own spelling, or `None` when it will
    /// not say.
    pub account: Option<String>,
    /// When the process started, in the system's own count.
    pub started_at: u64,
    /// The name the system keeps for the process, for one whose path it will not give.
    pub command_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessUsage {
    pub footprint: u64,
    pub resident: u64,
    pub cpu_time: f64,
    pub finished_children_cpu_time: f64,
}

type Answer<T> = Box<dyn Fn(i32) -> Option<T> + Send + Sync>;
type MachineAnswer<T> = Box<dyn Fn() -> Option<T> + Send + Sync>;
type EnvironmentAnswer =
    Box<dyn Fn(i32, &BTreeSet<&'static str>) -> BTreeMap<String, String> + Send + Sync>;

/// The system, as functions a test can replace.
pub struct ProcessKernel {
    pub list_process_ids: Box<dyn Fn() -> Vec<i32> + Send + Sync>,
    pub basics: Answer<ProcessBasics>,
    pub executable_path: Answer<String>,
    pub arguments: Answer<Vec<String>>,
    /// The values of the named variables in the process's environment.
    pub environment_values: EnvironmentAnswer,
    pub working_directory: Answer<String>,
    pub usage: Answer<ProcessUsage>,
    pub machine_memory: MachineAnswer<MachineMemory>,
    pub processor_ticks: MachineAnswer<ProcessorTicks>,
    pub own_process_id: i32,
    /// The account this program runs as, spelled as `ProcessBasics::account` is.
    pub account: Option<String>,
    /// Where installed applications live, each ending in a separator.
    pub application_folders: Vec<String>,
    /// The process an orphan is handed to: launchd, number 1, on macOS. Windows hands an orphan
    /// to nobody, and it keeps its parent's old number.
    pub adopter: Option<i32>,
    /// Whether a parent's number may since have gone to another process, as on Windows: a parent
    /// that started after its child is not its parent.
    pub parent_number_may_be_stale: bool,
    pub spelling: PathSpelling,
    /// Whether two paths that differ only in case are one path, as on Windows.
    pub paths_ignore_case: bool,
}

#[cfg(windows)]
impl ProcessKernel {
    /// Windows, as the sampler asks it, through documented calls only. Another process's
    /// environment and working folder are not read: Windows gives them only from the process's
    /// memory, which is the owner's decision (ADR-0040, proposed). So no process names a session
    /// and no host's helper is grouped by folder.
    pub fn live() -> Self {
        use crate::system::{arguments, machine, process};
        let spelling = crate::PATH_SPELLING;
        let number = |process_id: i32| u32::try_from(process_id).ok();
        Self {
            list_process_ids: Box::new(|| {
                machine::process_ids()
                    .into_iter()
                    .filter_map(|id| i32::try_from(id).ok())
                    .collect()
            }),
            basics: Box::new(move |process_id| {
                let found = machine::basics(number(process_id)?)?;
                Some(ProcessBasics {
                    parent_process_id: i32::try_from(found.parent).ok()?,
                    account: found.account,
                    started_at: found.created,
                    command_name: found
                        .executable_path
                        .as_deref()
                        .and_then(|path| last_component(path, spelling))
                        .map(|file| spelling.program_name(file))
                        .unwrap_or_default()
                        .to_owned(),
                })
            }),
            executable_path: Box::new(move |process_id| {
                process(number(process_id)?)?.executable_path
            }),
            arguments: Box::new(move |process_id| arguments(number(process_id)?)),
            environment_values: Box::new(|_, _| BTreeMap::new()),
            working_directory: Box::new(|_| None),
            usage: Box::new(move |process_id| {
                let found = if process_id == own_process_id() {
                    machine::own_usage()
                } else {
                    machine::usage(number(process_id)?)
                }?;
                Some(ProcessUsage {
                    footprint: found.private,
                    resident: found.working_set,
                    cpu_time: found.cpu_seconds,
                    // Windows keeps no time of children that have ended.
                    finished_children_cpu_time: 0.0,
                })
            }),
            machine_memory: Box::new(machine::machine_memory),
            processor_ticks: Box::new(machine::processor_ticks),
            own_process_id: own_process_id(),
            account: machine::own_account(),
            application_folders: ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
                .into_iter()
                .filter_map(|name| std::env::var(name).ok())
                .chain(
                    std::env::var("LOCALAPPDATA")
                        .ok()
                        .map(|local| format!(r"{local}\Programs")),
                )
                .map(|folder| format!(r"{}\", folder.trim_end_matches('\\')))
                .collect(),
            adopter: None,
            parent_number_may_be_stale: true,
            spelling,
            paths_ignore_case: true,
        }
    }
}

#[cfg(windows)]
fn own_process_id() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(-1)
}

/// A process number and when the process under it started: a number that comes back with another
/// start is another process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ProcessIdentity {
    process_id: i32,
    started_at: u64,
}

/// What does not change while a process lives, read the first time it is needed.
#[derive(Debug, Clone, Default)]
struct ProcessFacts {
    path_checked: bool,
    executable_path: Option<String>,
    host_checked: bool,
    host: Option<AgentSource>,
    markers: Option<Vec<SessionMarker>>,
    working_directory_checked: bool,
    working_directory: Option<String>,
}

/// Reads the machine one pass at a time, remembering between passes what does not change while a
/// process lives — its path, its markers, whether it is a host — keyed by process number and
/// start, so a new process under a reused number is read afresh.
pub struct ProcessResourceSampler {
    kernel: ProcessKernel,
    sources: Vec<AgentSource>,
    known: BTreeMap<ProcessIdentity, ProcessFacts>,
}

impl ProcessResourceSampler {
    pub fn new(kernel: ProcessKernel) -> Self {
        Self::for_agents(kernel, vec![AgentSource::Claude, AgentSource::Codex])
    }

    pub fn for_agents(kernel: ProcessKernel, sources: Vec<AgentSource>) -> Self {
        Self {
            kernel,
            sources,
            known: BTreeMap::new(),
        }
    }

    /// One pass over the machine. `root_process_ids` are the agent processes of the rows that are
    /// still open.
    pub fn sample(&mut self, root_process_ids: &BTreeSet<i32>, at: Moment) -> ProcessTable {
        let spelling = self.kernel.spelling;
        let agents: Vec<_> = self
            .sources
            .iter()
            .map(|&source| (source, process_rules(source, &no_record, spelling)))
            .collect();
        let mut pass = Pass {
            kernel: &self.kernel,
            marker_variables: agents
                .iter()
                .map(|(_, rules)| rules.session_marker_variable())
                .collect(),
            agents,
            known: &self.known,
            seen: BTreeMap::new(),
            basics: BTreeMap::new(),
            children: BTreeMap::new(),
            included: BTreeMap::new(),
        };
        let table = pass.run(root_process_ids, at);
        self.known = pass.seen;
        table
    }
}

/// The sampler asks Claude's rules nothing that needs Claude Code's own record of a process.
fn no_record(_: i32) -> Option<ClaudeSessionRecord> {
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// Under a row's process: the tree decides, no environment is read.
    Tree,
    /// Under a shared host or an orphan: the markers decide.
    Markers,
}

/// One pass: everything it reads about a process is kept in `seen`, which becomes what the
/// sampler remembers.
struct Pass<'a> {
    kernel: &'a ProcessKernel,
    agents: Vec<(AgentSource, Box<dyn AgentProcessRules + 'static>)>,
    marker_variables: BTreeSet<&'static str>,
    known: &'a BTreeMap<ProcessIdentity, ProcessFacts>,
    seen: BTreeMap<ProcessIdentity, ProcessFacts>,
    basics: BTreeMap<i32, ProcessBasics>,
    children: BTreeMap<i32, Vec<i32>>,
    included: BTreeMap<i32, Reason>,
}

impl Pass<'_> {
    fn run(&mut self, root_process_ids: &BTreeSet<i32>, at: Moment) -> ProcessTable {
        let kernel = self.kernel;
        for process_id in (kernel.list_process_ids)() {
            if let Some(found) = (kernel.basics)(process_id) {
                self.basics.insert(process_id, found);
            }
        }
        let edges: Vec<(i32, i32)> = self
            .basics
            .keys()
            .filter_map(|&process_id| Some((self.parent(process_id)?, process_id)))
            .collect();
        for (parent, child) in edges {
            self.children.entry(parent).or_default().push(child);
        }

        let own: Vec<i32> = self
            .basics
            .iter()
            .filter(|&(process_id, found)| {
                found.account.is_some()
                    && found.account == kernel.account
                    && *process_id != kernel.own_process_id
            })
            .map(|(process_id, _)| *process_id)
            .collect();
        let (hosts, applications) = self.include_trees(&own, root_process_ids);
        let processes = self.sampled_processes(&hosts);
        let agent_watch = (kernel.usage)(kernel.own_process_id).map(|usage| ResourceUsage {
            footprint: usage.footprint,
            resident: usage.resident,
            cpu_time: usage.cpu_time + usage.finished_children_cpu_time,
            process_count: 1,
        });
        ProcessTable {
            sampled_at: at,
            processes,
            hosts,
            applications,
            agent_watch,
            machine: (kernel.machine_memory)(),
            processor: (kernel.processor_ticks)(),
        }
    }

    /// Marks every tree the pass reads: below each shared host, each row's process, each orphan
    /// that names a session and each desktop application, in that order.
    fn include_trees(
        &mut self,
        own: &[i32],
        root_process_ids: &BTreeSet<i32>,
    ) -> (Vec<SharedAgentHost>, Vec<DesktopApplication>) {
        let mut hosts = Vec::new();
        for &process_id in own {
            if let Some(source) = self.host(process_id) {
                hosts.push(SharedAgentHost { process_id, source });
            }
        }
        for host in &hosts {
            self.include_below(host.process_id, Reason::Markers);
        }
        for &process_id in root_process_ids {
            if self.basics.contains_key(&process_id) {
                self.include_below(process_id, Reason::Tree);
            }
        }
        for &process_id in own {
            if self.included.contains_key(&process_id) {
                continue;
            }
            if Some(process_id) != self.kernel.adopter
                && self.parent_is_gone(process_id)
                && !self.is_application(process_id)
                && !self.markers(process_id).is_empty()
            {
                self.include_below(process_id, Reason::Markers);
            }
        }
        // Last, so that the rows and hosts inside an application keep their own reading.
        let mut applications = Vec::new();
        for &process_id in own {
            if self.included.contains_key(&process_id) {
                continue;
            }
            if let Some(name) = self.desktop_application_start(process_id) {
                applications.push(DesktopApplication { process_id, name });
                self.include_below(process_id, Reason::Tree);
            }
        }
        (hosts, applications)
    }

    /// The included processes as the table holds them, each with what its reason lets be read.
    fn sampled_processes(&mut self, hosts: &[SharedAgentHost]) -> Vec<SampledProcess> {
        let kernel = self.kernel;
        let host_ids: BTreeSet<i32> = hosts.iter().map(|host| host.process_id).collect();
        let mut processes = Vec::new();
        let included: Vec<(i32, Reason)> = self
            .included
            .iter()
            .map(|(&process_id, &reason)| (process_id, reason))
            .collect();
        for (process_id, reason) in included {
            let Some(found) = self.basics.get(&process_id).cloned() else {
                continue;
            };
            let Some(usage) = (kernel.usage)(process_id) else {
                continue;
            };
            // By the parent as the tree reads it: a stale number may now be a host's.
            let is_host_child = self
                .parent(process_id)
                .is_some_and(|parent| host_ids.contains(&parent));
            let markers = if reason == Reason::Markers {
                self.markers(process_id)
            } else {
                Vec::new()
            };
            let working_directory = if is_host_child {
                self.working_directory(process_id)
            } else {
                None
            };
            processes.push(SampledProcess {
                process_id,
                // A parent whose number another process now holds is no parent.
                parent_process_id: if self.parent_is_stale(process_id) {
                    0
                } else {
                    found.parent_process_id
                },
                started_at: Some(found.started_at),
                name: self.name(process_id),
                footprint: usage.footprint,
                resident: usage.resident,
                cpu_time: usage.cpu_time,
                finished_children_cpu_time: usage.finished_children_cpu_time,
                markers,
                working_directory,
            });
        }
        processes
    }

    /// The process's parent, when it is a process of the table, not the process itself, and not
    /// a later process under the parent's old number.
    fn parent(&self, process_id: i32) -> Option<i32> {
        let parent = self.basics.get(&process_id)?.parent_process_id;
        (parent != process_id
            && self.basics.contains_key(&parent)
            && !self.parent_is_stale(process_id))
        .then_some(parent)
    }

    fn parent_is_stale(&self, process_id: i32) -> bool {
        if !self.kernel.parent_number_may_be_stale {
            return false;
        }
        let Some(child) = self.basics.get(&process_id) else {
            return false;
        };
        self.basics
            .get(&child.parent_process_id)
            .is_some_and(|parent| parent.started_at > child.started_at)
    }

    /// Whether the process's parent is gone: handed to the adopter, or no process of the table.
    fn parent_is_gone(&self, process_id: i32) -> bool {
        let Some(found) = self.basics.get(&process_id) else {
            return false;
        };
        Some(found.parent_process_id) == self.kernel.adopter
            || !self.basics.contains_key(&found.parent_process_id)
            || self.parent_is_stale(process_id)
    }

    /// A process and everything under it. A process already included keeps its first reason, so
    /// a host or a root inside another tree is read the way its own tree reads it.
    fn include_below(&mut self, process_id: i32, reason: Reason) {
        let mut queue = vec![process_id];
        let mut index = 0;
        while let Some(&current) = queue.get(index) {
            index += 1;
            if self.included.contains_key(&current) {
                continue;
            }
            self.included.insert(current, reason);
            queue.extend(self.children.get(&current).into_iter().flatten());
        }
    }

    fn host(&mut self, process_id: i32) -> Option<AgentSource> {
        let mut current = self.facts(process_id);
        if current.host_checked {
            return current.host;
        }
        let kernel = self.kernel;
        let command_name = self
            .basics
            .get(&process_id)
            .map(|found| found.command_name.clone())
            .unwrap_or_default();
        let executable_path = || (kernel.executable_path)(process_id);
        let ancestor_paths = || self.ancestor_paths(process_id);
        let arguments = || (kernel.arguments)(process_id);
        let host = self
            .agents
            .iter()
            .find(|(_, rules)| {
                rules.is_shared_host(&command_name, &executable_path, &ancestor_paths, &arguments)
            })
            .map(|(source, _)| *source);
        current.host = host;
        current.host_checked = true;
        self.store(current, process_id);
        host
    }

    /// The programs above a process, nearest first.
    fn ancestor_paths(&self, process_id: i32) -> Vec<String> {
        let mut seen = BTreeSet::from([process_id]);
        let mut paths = Vec::new();
        let mut current = process_id;
        while let Some(parent) = self.parent(current)
            && seen.insert(parent)
        {
            paths.extend((self.kernel.executable_path)(parent));
            current = parent;
        }
        paths
    }

    fn markers(&mut self, process_id: i32) -> Vec<SessionMarker> {
        let mut current = self.facts(process_id);
        if let Some(markers) = &current.markers {
            return markers.clone();
        }
        let values = (self.kernel.environment_values)(process_id, &self.marker_variables);
        let markers: Vec<SessionMarker> = self
            .agents
            .iter()
            .filter_map(|(source, rules)| {
                let raw = values.get(rules.session_marker_variable())?;
                (!raw.is_empty()).then(|| SessionMarker {
                    source: *source,
                    label: label_for_raw_identifier(raw),
                })
            })
            .collect();
        current.markers = Some(markers.clone());
        self.store(current, process_id);
        markers
    }

    fn name(&mut self, process_id: i32) -> String {
        let spelling = self.kernel.spelling;
        self.executable_path(process_id)
            .and_then(|path| {
                last_component(&path, spelling).map(|file| spelling.program_name(file).to_owned())
            })
            .or_else(|| {
                self.basics
                    .get(&process_id)
                    .map(|found| found.command_name.clone())
            })
            .unwrap_or_else(|| "?".to_owned())
    }

    /// An installed application, which an orphan's marker does not make a session's.
    ///
    /// An application a thread's command started carries the thread's marker, as a daemon the
    /// thread left running does (`docs/agent-processes.md`, «Маркер сессии в окружении»). The
    /// daemon is leftover work; the application is not. Only installed ones are left out: a
    /// browser a test left behind lives under a cache folder, and it is exactly the leftover this
    /// is for.
    fn is_application(&mut self, process_id: i32) -> bool {
        let Some(path) = self.executable_path(process_id) else {
            return false;
        };
        let ignore_case = self.kernel.paths_ignore_case;
        self.kernel
            .application_folders
            .iter()
            .any(|folder| starts_with(&path, folder, ignore_case))
    }

    /// The agent's desktop application the process belongs to.
    fn desktop_application(&mut self, process_id: i32) -> Option<&'static str> {
        let path = self.executable_path(process_id)?;
        self.agents
            .iter()
            .find_map(|(_, rules)| rules.desktop_application(&path))
    }

    /// The application's name when the process is where an agent's desktop application starts:
    /// one the adopter took, on a system that has one; elsewhere one whose parent is gone or
    /// outside the application.
    fn desktop_application_start(&mut self, process_id: i32) -> Option<String> {
        let application = self.desktop_application(process_id)?;
        let parent = self.basics.get(&process_id)?.parent_process_id;
        let starts_here = match self.kernel.adopter {
            Some(adopter) => parent == adopter,
            None => {
                self.parent_is_gone(process_id)
                    || self.desktop_application(parent) != Some(application)
            }
        };
        starts_here.then(|| application.to_owned())
    }

    fn executable_path(&mut self, process_id: i32) -> Option<String> {
        let mut current = self.facts(process_id);
        if current.path_checked {
            return current.executable_path;
        }
        let path = (self.kernel.executable_path)(process_id);
        current.executable_path.clone_from(&path);
        current.path_checked = true;
        self.store(current, process_id);
        path
    }

    fn working_directory(&mut self, process_id: i32) -> Option<String> {
        let mut current = self.facts(process_id);
        if current.working_directory_checked {
            return current.working_directory;
        }
        let folder = (self.kernel.working_directory)(process_id);
        current.working_directory.clone_from(&folder);
        current.working_directory_checked = true;
        self.store(current, process_id);
        folder
    }

    fn facts(&mut self, process_id: i32) -> ProcessFacts {
        let Some(identity) = self.identity(process_id) else {
            return ProcessFacts::default();
        };
        if let Some(current) = self.seen.get(&identity) {
            return current.clone();
        }
        let remembered = self.known.get(&identity).cloned().unwrap_or_default();
        self.seen.insert(identity, remembered.clone());
        remembered
    }

    fn store(&mut self, facts: ProcessFacts, process_id: i32) {
        if let Some(identity) = self.identity(process_id) {
            self.seen.insert(identity, facts);
        }
    }

    fn identity(&self, process_id: i32) -> Option<ProcessIdentity> {
        self.basics.get(&process_id).map(|found| ProcessIdentity {
            process_id,
            started_at: found.started_at,
        })
    }
}

/// The last part of a path, as the core reads it (`PathSpelling::last_component`), or `None`
/// for an empty path or one of separators only: neither names a program.
fn last_component(path: &str, spelling: PathSpelling) -> Option<&str> {
    let last = spelling.last_component(path);
    (!last.is_empty() && !last.chars().all(|character| spelling.separates(character)))
        .then_some(last)
}

fn starts_with(path: &str, folder: &str, ignore_case: bool) -> bool {
    if ignore_case {
        path.to_lowercase().starts_with(&folder.to_lowercase())
    } else {
        path.starts_with(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::{PathSpelling, last_component};

    #[test]
    fn a_path_with_no_part_names_no_program() {
        let windows = PathSpelling {
            backslash_separates: true,
            program_suffix: ".exe",
        };
        for spelling in [PathSpelling::default(), windows] {
            assert_eq!(last_component("", spelling), None);
            assert_eq!(last_component("/", spelling), None);
            assert_eq!(last_component("//", spelling), None);
            assert_eq!(last_component("/usr/bin/zsh/", spelling), Some("zsh"));
        }
        assert_eq!(last_component("\\\\", windows), None);
        assert_eq!(
            last_component("C:\\Tools\\bash.exe", windows),
            Some("bash.exe")
        );
        assert_eq!(
            last_component("C:\\Tools\\bash.exe", PathSpelling::default()),
            Some("C:\\Tools\\bash.exe")
        );
    }
}
