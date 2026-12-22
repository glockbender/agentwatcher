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
    AgentProcessRules, ClaudeProcessRules, ClaudeSessionRecord, CodexProcessRules, LiveProcesses,
    ProcessSnapshot,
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

/// The process Codex Desktop was started as, while it runs: the one whose end is the
/// application's, where its helpers come and go. Every process's path is asked, so this is for a
/// thread nobody watches the application for, not for a timer.
pub fn codex_desktop_process() -> Option<i32> {
    let kernel = ProcessKernel::live();
    application_start(
        (kernel.list_process_ids)(),
        &|process_id| {
            let path = (kernel.executable_path)(process_id)?;
            CodexProcessRules.desktop_application(&path)
        },
        &parent,
    )
}

/// The first process of an application whose parent is no process of it.
fn application_start(
    process_ids: impl IntoIterator<Item = i32>,
    application_of: &impl Fn(i32) -> Option<&'static str>,
    parent_of: &impl Fn(i32) -> Option<i32>,
) -> Option<i32> {
    process_ids.into_iter().find(|&process_id| {
        application_of(process_id).is_some_and(|application| {
            parent_of(process_id).and_then(application_of) != Some(application)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_starts_where_its_parent_is_no_part_of_it() {
        // The host `codex` between two of the application's processes is no part of its package.
        let parents = BTreeMap::from([(601, 600), (602, 601), (500, 601), (600, 10)]);
        let application = |process_id| (process_id >= 600).then_some("ChatGPT");
        let parent = |process_id| parents.get(&process_id).copied();
        assert_eq!(
            application_start([10, 500, 602, 601, 600], &application, &parent),
            Some(600)
        );
        assert_eq!(application_start([10, 500], &application, &parent), None);
        // A parent that is gone.
        assert_eq!(application_start([700], &application, &parent), Some(700));
    }

    /// Prints what this machine answers, how long it took and that its end can be waited for: run
    /// it by hand.
    #[test]
    #[ignore = "asks this machine for a running Codex Desktop"]
    fn codex_desktop_on_this_machine() {
        let started = std::time::Instant::now();
        let found = codex_desktop_process();
        println!("{found:?} in {:?}", started.elapsed());
        let exits = agent_watch_lookup::exit_watcher::ExitWatcher::new(|_| {});
        assert_eq!(
            found.map(|process_id| exits.watch("app", process_id)),
            Some(agent_watch_lookup::exit_watcher::Watch::Watching)
        );
    }
}
