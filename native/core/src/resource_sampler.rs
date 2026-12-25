//! Which processes of the machine can belong to an agent's session, read one pass at a time, with
//! what each of them costs.
//!
//! Three kinds of tree are read: below the processes of the rows the app names, below every
//! shared host (Codex's `app-server`), and below every orphan whose environment names a session.
//! Which session each process belongs to is decided by `resource_attribution`: this only says
//! what to ask the machine and keeps the answers.
//!
//! The machine is a `SampledMachine`. Two hold it: `ProcessKernel` of `native/lookup`, which asks
//! the system itself, and `resource_sampler_bridge`, which has the Mac app ask. Where Windows
//! differs from macOS, `SystemTraits` says so: which process adopts an orphan, whether a parent's
//! number may now be another process's, and how paths are spelled and compared.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::capture::label_for_raw_identifier;
use crate::process::{
    AgentProcessRules, ClaudeSessionRecord, PathSpelling, SharedHostKind, process_rules,
};
use crate::resources::{
    DesktopApplication, MachineMemory, ProcessTable, ProcessorTicks, ResourceUsage, SampledProcess,
    SessionMarker, SharedAgentHost,
};
use crate::time::Moment;
use crate::wire::AgentSource;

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

/// The machine as a pass asks about it. A process that is gone, or that the system will not speak
/// of, is `None`.
pub trait SampledMachine {
    fn process_ids(&self) -> Vec<i32>;
    fn basics(&self, process_id: i32) -> Option<ProcessBasics>;
    fn executable_path(&self, process_id: i32) -> Option<String>;
    fn arguments(&self, process_id: i32) -> Option<Vec<String>>;
    /// The values of the named variables in the process's environment.
    fn environment_values(
        &self,
        process_id: i32,
        names: &BTreeSet<&'static str>,
    ) -> BTreeMap<String, String>;
    fn working_directory(&self, process_id: i32) -> Option<String>;
    fn usage(&self, process_id: i32) -> Option<ProcessUsage>;
    fn memory(&self) -> Option<MachineMemory>;
    fn processor_ticks(&self) -> Option<ProcessorTicks>;
}

/// What holds of the system for as long as the app runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemTraits {
    /// The app itself.
    pub own_process_id: i32,
    /// The account the app runs as, spelled as `ProcessBasics::account` is.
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

/// A process number and when the process under it started: a number that comes back with another
/// start is another process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct ProcessIdentity {
    process_id: i32,
    started_at: u64,
}

/// What does not change while a process lives, read the first time it is needed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProcessFacts {
    path_checked: bool,
    executable_path: Option<String>,
    host_checked: bool,
    host: Option<(AgentSource, SharedHostKind)>,
    markers: Option<Vec<SessionMarker>>,
    working_directory_checked: bool,
    working_directory: Option<String>,
}

/// What a pass keeps for the next one: what does not change while a process lives — its path, its
/// markers, whether it is a host — keyed by process number and start, so a new process under a
/// reused number is read afresh. Only the processes the last pass looked at are in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownProcesses(BTreeMap<ProcessIdentity, ProcessFacts>);

impl KnownProcesses {
    /// As a list, for a caller that keeps it as text.
    pub(crate) fn entries(&self) -> Vec<(&ProcessIdentity, &ProcessFacts)> {
        self.0.iter().collect()
    }

    pub(crate) fn from_entries(entries: Vec<(ProcessIdentity, ProcessFacts)>) -> Self {
        Self(entries.into_iter().collect())
    }
}

/// One pass over the machine. `root_process_ids` are the agent processes of the rows that are
/// still open.
pub fn sample(
    machine: &dyn SampledMachine,
    system: &SystemTraits,
    known: &mut KnownProcesses,
    root_process_ids: &BTreeSet<i32>,
    at: Moment,
) -> ProcessTable {
    let agents: Vec<_> = AgentSource::ALL
        .into_iter()
        .map(|source| (source, process_rules(source, &no_record, system.spelling)))
        .collect();
    let mut pass = Pass {
        machine,
        system,
        marker_variables: agents
            .iter()
            .map(|(_, rules)| rules.session_marker_variable())
            .collect(),
        agents,
        known: &known.0,
        seen: BTreeMap::new(),
        basics: BTreeMap::new(),
        children: BTreeMap::new(),
        included: BTreeMap::new(),
    };
    let table = pass.run(root_process_ids, at);
    known.0 = pass.seen;
    table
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
    machine: &'a dyn SampledMachine,
    system: &'a SystemTraits,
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
        let machine = self.machine;
        for process_id in machine.process_ids() {
            if let Some(found) = machine.basics(process_id) {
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
                    && found.account == self.system.account
                    && *process_id != self.system.own_process_id
            })
            .map(|(process_id, _)| *process_id)
            .collect();
        let (hosts, applications) = self.include_trees(&own, root_process_ids);
        let processes = self.sampled_processes(&hosts);
        let agent_watch = machine
            .usage(self.system.own_process_id)
            .map(|usage| ResourceUsage {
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
            machine: machine.memory(),
            processor: machine.processor_ticks(),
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
            if let Some((source, kind)) = self.host(process_id) {
                hosts.push(SharedAgentHost {
                    process_id,
                    source,
                    in_application: kind == SharedHostKind::Application,
                });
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
            if Some(process_id) != self.system.adopter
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
        let machine = self.machine;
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
            let Some(usage) = machine.usage(process_id) else {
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
        if !self.system.parent_number_may_be_stale {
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
        Some(found.parent_process_id) == self.system.adopter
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

    fn host(&mut self, process_id: i32) -> Option<(AgentSource, SharedHostKind)> {
        let mut current = self.facts(process_id);
        if current.host_checked {
            return current.host;
        }
        let machine = self.machine;
        let command_name = self
            .basics
            .get(&process_id)
            .map(|found| found.command_name.clone())
            .unwrap_or_default();
        let executable_path = || machine.executable_path(process_id);
        let ancestor_paths = || self.ancestor_paths(process_id);
        let arguments = || machine.arguments(process_id);
        let host = self.agents.iter().find_map(|(source, rules)| {
            let kind =
                rules.shared_host(&command_name, &executable_path, &ancestor_paths, &arguments)?;
            Some((*source, kind))
        });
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
            paths.extend(self.machine.executable_path(parent));
            current = parent;
        }
        paths
    }

    fn markers(&mut self, process_id: i32) -> Vec<SessionMarker> {
        let mut current = self.facts(process_id);
        if let Some(markers) = &current.markers {
            return markers.clone();
        }
        let values = self
            .machine
            .environment_values(process_id, &self.marker_variables);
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
        let spelling = self.system.spelling;
        self.executable_path(process_id)
            .and_then(|path| {
                program_file(&path, spelling).map(|file| spelling.program_name(file).to_owned())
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
        let ignore_case = self.system.paths_ignore_case;
        self.system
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
        let parent = self.basics.get(&process_id)?.parent_process_id;
        // Before the path, which the system has to be asked for: this is asked of every process of
        // the person that belongs to nobody yet.
        if self.system.adopter.is_some_and(|adopter| parent != adopter) {
            return None;
        }
        let application = self.desktop_application(process_id)?;
        let starts_here = self.system.adopter.is_some()
            || self.parent_is_gone(process_id)
            || self.desktop_application(parent) != Some(application);
        starts_here.then(|| application.to_owned())
    }

    fn executable_path(&mut self, process_id: i32) -> Option<String> {
        let mut current = self.facts(process_id);
        if current.path_checked {
            return current.executable_path;
        }
        let path = self.machine.executable_path(process_id);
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
        let folder = self.machine.working_directory(process_id);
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
pub fn program_file(path: &str, spelling: PathSpelling) -> Option<&str> {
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
    use super::{PathSpelling, program_file};

    #[test]
    fn a_path_with_no_part_names_no_program() {
        let windows = PathSpelling {
            backslash_separates: true,
            program_suffix: ".exe",
        };
        for spelling in [PathSpelling::default(), windows] {
            assert_eq!(program_file("", spelling), None);
            assert_eq!(program_file("/", spelling), None);
            assert_eq!(program_file("//", spelling), None);
            assert_eq!(program_file("/usr/bin/zsh/", spelling), Some("zsh"));
        }
        assert_eq!(program_file("\\\\", windows), None);
        assert_eq!(
            program_file("C:\\Tools\\bash.exe", windows),
            Some("bash.exe")
        );
        assert_eq!(
            program_file("C:\\Tools\\bash.exe", PathSpelling::default()),
            Some("C:\\Tools\\bash.exe")
        );
    }
}
