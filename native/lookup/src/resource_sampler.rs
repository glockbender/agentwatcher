//! What the resource sampler asks the system. Which process it asks about and what it makes of
//! the answers is the core's (`agent_watch_core::resource_sampler`), which the Mac app asks
//! through the bridge.
//!
//! The machine is a `ProcessKernel` of functions a test can replace. Where Windows differs from
//! macOS, the kernel says so: which process adopts an orphan, whether a parent's number may now
//! be another process's, and how paths are spelled and compared.

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::Moment;
use agent_watch_core::process::PathSpelling;
#[cfg(windows)]
use agent_watch_core::resource_sampler::program_file;
use agent_watch_core::resource_sampler::{KnownProcesses, SampledMachine, SystemTraits, sample};
pub use agent_watch_core::resource_sampler::{ProcessBasics, ProcessUsage};
use agent_watch_core::resources::{MachineMemory, ProcessTable, ProcessorTicks};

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
    /// memory, which is the owner's decision (ADR-0040). So no process names a session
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
                        .and_then(|path| program_file(path, spelling))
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

impl ProcessKernel {
    fn system(&self) -> SystemTraits {
        SystemTraits {
            own_process_id: self.own_process_id,
            account: self.account.clone(),
            application_folders: self.application_folders.clone(),
            adopter: self.adopter,
            parent_number_may_be_stale: self.parent_number_may_be_stale,
            spelling: self.spelling,
            paths_ignore_case: self.paths_ignore_case,
        }
    }
}

impl SampledMachine for ProcessKernel {
    fn process_ids(&self) -> Vec<i32> {
        (self.list_process_ids)()
    }

    fn basics(&self, process_id: i32) -> Option<ProcessBasics> {
        (self.basics)(process_id)
    }

    fn executable_path(&self, process_id: i32) -> Option<String> {
        (self.executable_path)(process_id)
    }

    fn arguments(&self, process_id: i32) -> Option<Vec<String>> {
        (self.arguments)(process_id)
    }

    fn environment_values(
        &self,
        process_id: i32,
        names: &BTreeSet<&'static str>,
    ) -> BTreeMap<String, String> {
        (self.environment_values)(process_id, names)
    }

    fn working_directory(&self, process_id: i32) -> Option<String> {
        (self.working_directory)(process_id)
    }

    fn usage(&self, process_id: i32) -> Option<ProcessUsage> {
        (self.usage)(process_id)
    }

    fn memory(&self) -> Option<MachineMemory> {
        (self.machine_memory)()
    }

    fn processor_ticks(&self) -> Option<ProcessorTicks> {
        (self.processor_ticks)()
    }
}

/// Reads the machine one pass at a time, remembering between passes what does not change while a
/// process lives.
pub struct ProcessResourceSampler {
    kernel: ProcessKernel,
    known: KnownProcesses,
}

impl ProcessResourceSampler {
    pub fn new(kernel: ProcessKernel) -> Self {
        Self {
            kernel,
            known: KnownProcesses::default(),
        }
    }

    /// One pass over the machine. `root_process_ids` are the agent processes of the rows that are
    /// still open.
    pub fn sample(&mut self, root_process_ids: &BTreeSet<i32>, at: Moment) -> ProcessTable {
        let system = self.kernel.system();
        sample(&self.kernel, &system, &mut self.known, root_process_ids, at)
    }
}
