//! The agents running on this machine, whether or not any of them has ever spoken to the app: the
//! twin of `AgentProcessScanner` in Swift. Which processes are sessions is the core's
//! (`ClaudeProcessRules::live_sessions`); this lists the processes and answers its questions. Only
//! Claude's processes count sessions, as on macOS (`docs/agent-processes.md`).
//!
//! Windows gives another process's working folder only from that process's memory, which ADR-0040
//! does not read. The row's folder comes from Claude Code's own record of the process instead, and
//! only its name.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_watch_core::DiscoveredAgentProcess;
use agent_watch_core::process::{
    ClaudeProcessRules, ClaudeSessionRecord, LiveProcesses, ProcessSnapshot,
};
use agent_watch_lookup::resource_sampler::ProcessKernel;
use agent_watch_lookup::{PATH_SPELLING, command_arguments, parent, start_time};

use crate::project_sessions::record_of_live_process;

/// Every live Claude session, by process number. `claude_folders` are the folders Claude Code keeps
/// its records in; a record is opened by its process's number and the folder is never listed.
/// Whatever `own_process_id` started is left out.
pub fn live_agent_processes(
    claude_folders: &[PathBuf],
    own_process_id: i32,
) -> Vec<DiscoveredAgentProcess> {
    let kernel = ProcessKernel::live();
    // One reading each: the rules ask for a record several times over.
    let records: RefCell<BTreeMap<i32, Option<ClaudeSessionRecord>>> = RefCell::default();
    let live_record = |process_id: i32| {
        records
            .borrow_mut()
            .entry(process_id)
            .or_insert_with(|| record_of_live_process(claude_folders, process_id, &start_time))
            .clone()
    };
    let snapshot_of = |process_id: i32| {
        let path = (kernel.executable_path)(process_id);
        ProcessSnapshot::from_system_spelled(process_id, path.as_deref(), None, PATH_SPELLING)
    };
    let project_name = |process_id: i32| {
        live_record(process_id).and_then(|record| record.project_name(PATH_SPELLING))
    };
    ClaudeProcessRules::new(&live_record)
        .spelling(PATH_SPELLING)
        .live_sessions(
            &(kernel.list_process_ids)(),
            &LiveProcesses {
                snapshot_of: &snapshot_of,
                parent_of: &parent,
                arguments_of: &command_arguments,
                started_at: &start_time,
                project_name: &project_name,
                own_process_id,
            },
        )
}
