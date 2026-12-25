//! Which processes the core's sampler reads and what it reads about each. The machine is invented: which session a process belongs to is the
//! core's `resource_attribution` question, not this one's. The case of the start buffer is in
//! `src/system/start_buffer.rs`, and the live kernel's case is Windows's own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use agent_watch_core::process::PathSpelling;
use agent_watch_core::resources::{
    DesktopApplication, MachineMemory, MemoryPressure, SessionMarker, SharedAgentHost,
};
use agent_watch_core::{AgentSource, Moment, label_for_raw_identifier};
use agent_watch_lookup::resource_sampler::{
    ProcessBasics, ProcessKernel, ProcessResourceSampler, ProcessUsage,
};

const DESKTOP_CODEX: &str =
    "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex";
const ME: &str = "501";

fn moment(seconds: i64) -> Moment {
    Moment::from_unix_nanoseconds((2_000_000 + seconds) * 1_000_000_000)
}

#[derive(Clone)]
struct FakeProcess {
    parent: i32,
    name: &'static str,
    user: &'static str,
    started_at: u64,
    path: Option<String>,
    arguments: Option<Vec<String>>,
    environment: BTreeMap<String, String>,
    working_directory: Option<String>,
    footprint: u64,
}

fn process(parent: i32, name: &'static str) -> FakeProcess {
    FakeProcess {
        parent,
        name,
        user: ME,
        started_at: 1,
        path: None,
        arguments: None,
        environment: BTreeMap::new(),
        working_directory: None,
        footprint: 1,
    }
}

impl FakeProcess {
    fn path(mut self, path: &str) -> Self {
        self.path = Some(path.to_owned());
        self
    }
    fn arguments(mut self, arguments: &[&str]) -> Self {
        self.arguments = Some(arguments.iter().map(|&word| word.to_owned()).collect());
        self
    }
    fn environment(mut self, name: &str, value: &str) -> Self {
        self.environment.insert(name.to_owned(), value.to_owned());
        self
    }
    fn folder(mut self, folder: &str) -> Self {
        self.working_directory = Some(folder.to_owned());
        self
    }
    fn footprint(mut self, footprint: u64) -> Self {
        self.footprint = footprint;
        self
    }
    fn user(mut self, user: &'static str) -> Self {
        self.user = user;
        self
    }
    fn started(mut self, started_at: u64) -> Self {
        self.started_at = started_at;
        self
    }
}

/// An invented machine, and a count of the environments read from it.
#[derive(Clone, Default)]
struct FakeMachine {
    processes: Arc<Mutex<BTreeMap<i32, FakeProcess>>>,
    reads: Arc<Mutex<BTreeMap<i32, usize>>>,
}

impl FakeMachine {
    fn new(processes: Vec<(i32, FakeProcess)>) -> Self {
        Self {
            processes: Arc::new(Mutex::new(processes.into_iter().collect())),
            reads: Arc::default(),
        }
    }

    fn replace(&self, process_id: i32, with: FakeProcess) {
        self.processes.lock().unwrap().insert(process_id, with);
    }

    fn environment_reads(&self, process_ids: &[i32]) -> usize {
        let reads = self.reads.lock().unwrap();
        process_ids
            .iter()
            .map(|id| reads.get(id).copied().unwrap_or(0))
            .sum()
    }

    fn get(&self, process_id: i32) -> Option<FakeProcess> {
        self.processes.lock().unwrap().get(&process_id).cloned()
    }

    /// A machine as macOS answers: launchd adopts orphans, and a parent's number is live.
    fn kernel(&self, own_process_id: i32) -> ProcessKernel {
        let (one, two, three, four, five, six, seven) = (
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
        );
        ProcessKernel {
            list_process_ids: Box::new(move || {
                one.processes.lock().unwrap().keys().copied().collect()
            }),
            basics: Box::new(move |id| {
                two.get(id).map(|found| ProcessBasics {
                    parent_process_id: found.parent,
                    account: Some(found.user.to_owned()),
                    started_at: found.started_at,
                    command_name: found.name.to_owned(),
                })
            }),
            executable_path: Box::new(move |id| three.get(id)?.path),
            arguments: Box::new(move |id| four.get(id)?.arguments),
            environment_values: Box::new(move |id, names: &BTreeSet<&'static str>| {
                *five.reads.lock().unwrap().entry(id).or_default() += 1;
                five.get(id)
                    .map(|found| {
                        found
                            .environment
                            .into_iter()
                            .filter(|(name, _)| names.contains(name.as_str()))
                            .collect()
                    })
                    .unwrap_or_default()
            }),
            working_directory: Box::new(move |id| six.get(id)?.working_directory),
            usage: Box::new(move |id| {
                seven.get(id).map(|found| ProcessUsage {
                    footprint: found.footprint,
                    resident: 1,
                    cpu_time: 1.0,
                    finished_children_cpu_time: 0.0,
                })
            }),
            machine_memory: Box::new(|| {
                Some(MachineMemory {
                    physical: 1,
                    used: None,
                    swap_used: 0,
                    swap_total: 0,
                    pressure: Some(MemoryPressure::Normal),
                })
            }),
            processor_ticks: Box::new(|| None),
            own_process_id,
            account: Some(ME.to_owned()),
            application_folders: vec!["/Applications/".to_owned()],
            adopter: Some(1),
            parent_number_may_be_stale: false,
            spelling: PathSpelling::default(),
            paths_ignore_case: false,
        }
    }

    /// The same machine as Windows answers it.
    fn windows_kernel(&self, own_process_id: i32) -> ProcessKernel {
        ProcessKernel {
            application_folders: vec![r"C:\Program Files\".to_owned()],
            adopter: None,
            parent_number_may_be_stale: true,
            spelling: PathSpelling {
                backslash_separates: true,
                program_suffix: ".exe",
            },
            paths_ignore_case: true,
            ..self.kernel(own_process_id)
        }
    }
}

fn ids(table: &agent_watch_core::resources::ProcessTable) -> Vec<i32> {
    table
        .processes
        .iter()
        .map(|process| process.process_id)
        .collect()
}

fn sampled(
    table: &agent_watch_core::resources::ProcessTable,
    process_id: i32,
) -> &agent_watch_core::resources::SampledProcess {
    table
        .processes
        .iter()
        .find(|process| process.process_id == process_id)
        .unwrap()
}

#[test]
fn host_is_found_by_its_arguments_and_its_commands_carry_thread_markers() {
    let machine = FakeMachine::new(vec![
        (
            500,
            process(1, "codex")
                .path(DESKTOP_CODEX)
                .arguments(&[DESKTOP_CODEX, "app-server"]),
        ),
        (
            600,
            process(1, "codex")
                .path(DESKTOP_CODEX)
                .arguments(&[DESKTOP_CODEX, "exec-server"]),
        ),
        (501, process(500, "zsh").path("/bin/zsh")),
        (
            502,
            process(501, "go").environment("CODEX_THREAD_ID", "thread-1"),
        ),
        (503, process(500, "plata-mcp").folder("/p/agent-watch")),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(
        table.hosts,
        vec![SharedAgentHost {
            process_id: 500,
            source: AgentSource::Codex,
            in_application: true,
        }]
    );
    // The exec-server is the application's own process, not a host.
    assert_eq!(
        table.applications,
        vec![DesktopApplication {
            process_id: 600,
            name: "ChatGPT.app".to_owned()
        }]
    );
    assert_eq!(ids(&table), [500, 501, 502, 503, 600]);
    assert_eq!(
        sampled(&table, 502).markers,
        [SessionMarker::new(
            AgentSource::Codex,
            &label_for_raw_identifier("thread-1")
        )]
    );
    assert_eq!(
        sampled(&table, 503).working_directory.as_deref(),
        Some("/p/agent-watch")
    );
    // Only a host's own children are grouped by folder.
    assert_eq!(sampled(&table, 502).working_directory, None);
}

/// The server terminals share, as measured on Codex 0.179.0, is a host and no part of
/// ChatGPT.app; its clients and a server some program started for itself are none.
#[test]
fn the_server_terminals_share_is_a_host_apart_from_the_application() {
    const DAEMON: &str = "/Users/someone/.codex/packages/app-server-daemon/releases/\
         0.179.0-aarch64-apple-darwin/bin/codex";
    let codex = |arguments: &[&str]| process(1, "codex").path(DAEMON).arguments(arguments);
    let machine = FakeMachine::new(vec![
        (
            500,
            codex(&[
                DAEMON,
                "app-server",
                "--listen",
                "unix://",
                "--managed-daemon",
            ]),
        ),
        (
            501,
            process(500, "go").environment("CODEX_THREAD_ID", "thread-1"),
        ),
        (600, codex(&[DAEMON, "app-server"])),
        (700, codex(&["codex", "go"])),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(
        table.hosts,
        [SharedAgentHost {
            process_id: 500,
            source: AgentSource::Codex,
            in_application: false,
        }]
    );
    assert_eq!(table.applications, []);
    assert_eq!(
        sampled(&table, 501).markers,
        [SessionMarker::new(
            AgentSource::Codex,
            &label_for_raw_identifier("thread-1")
        )]
    );
}

/// Codex Desktop on Windows: the host lies outside the package, under the application's program,
/// and the application is what is left of its tree. Measured on Codex Desktop 26.1218.5643.0,
/// Windows 10.0.22621.
#[test]
fn the_windows_host_is_found_under_its_application() {
    const APP: &str = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.5643.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    const CODEX: &str =
        r"C:\Users\someone\AppData\Local\OpenAI\Codex\bin\24dcc9f70415adc7\codex.exe";
    let machine = FakeMachine::new(vec![
        (10, process(4, "explorer").path(r"C:\Windows\explorer.exe")),
        (600, process(10, "ChatGPT").path(APP)),
        (601, process(600, "ChatGPT").path(APP)),
        (
            500,
            process(601, "codex")
                .path(CODEX)
                .arguments(&[CODEX, "app-server"]),
        ),
        (501, process(500, "powershell")),
        (
            602,
            process(600, "codex")
                .path(CODEX)
                .arguments(&[CODEX, "exec-server"]),
        ),
        // The same program in a terminal is nobody's host.
        (
            700,
            process(10, "codex")
                .path(CODEX)
                .arguments(&[CODEX, "app-server"]),
        ),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.windows_kernel(999_999));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(
        table.hosts,
        vec![SharedAgentHost {
            process_id: 500,
            source: AgentSource::Codex,
            in_application: true,
        }]
    );
    assert_eq!(
        table.applications,
        vec![DesktopApplication {
            process_id: 600,
            name: "ChatGPT".to_owned()
        }]
    );
    assert_eq!(ids(&table), [500, 501, 600, 601, 602]);
}

/// A row's tree is decided by the tree, so nothing in it has its environment read.
#[test]
fn row_tree_is_read_without_touching_any_environment() {
    let machine = FakeMachine::new(vec![
        (100, process(50, "claude").footprint(200)),
        (101, process(100, "plata-mcp").footprint(160)),
        (102, process(100, "zsh")),
        (50, process(1, "Claude")),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    let table = sampler.sample(&BTreeSet::from([100]), moment(0));

    assert_eq!(ids(&table), [100, 101, 102]);
    assert_eq!(table.processes.first().unwrap().footprint, 200);
    assert_eq!(machine.environment_reads(&[100, 101, 102]), 0);
}

#[test]
fn orphan_is_read_only_when_it_is_ours_and_names_a_session() {
    let machine = FakeMachine::new(vec![
        (
            200,
            process(1, "node").environment("CLAUDE_CODE_SESSION_ID", "s"),
        ),
        (201, process(200, "node")),
        (300, process(1, "Safari")),
        (
            400,
            process(1, "node")
                .user("0")
                .environment("CLAUDE_CODE_SESSION_ID", "s"),
        ),
        (
            900,
            process(1, "AgentWatch").environment("CLAUDE_CODE_SESSION_ID", "s"),
        ),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(900));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(ids(&table), [200, 201]);
    assert_eq!(
        table
            .processes
            .first()
            .unwrap()
            .markers
            .first()
            .unwrap()
            .source,
        AgentSource::Claude
    );
    // Agent Watch is counted on its own line, never as an orphan.
    assert!(table.agent_watch.is_some());
}

/// An agent's command can start an installed application, which then carries the marker. The
/// application is not leftover work; a browser a test left in a cache folder is.
#[test]
fn installed_application_is_no_orphan_though_it_carries_a_marker() {
    let machine = FakeMachine::new(vec![
        (
            700,
            process(1, "OrbStack")
                .path("/Applications/OrbStack.app/Contents/MacOS/OrbStack")
                .environment("CODEX_THREAD_ID", "t"),
        ),
        (
            701,
            process(1, "Chromium")
                .path("/Users/someone/Library/Caches/ms-playwright/chromium/Chromium.app/Contents/MacOS/Chromium")
                .environment("CODEX_THREAD_ID", "t"),
        ),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(ids(&table), [701]);
}

/// An agent's desktop application is found by where it is installed, and its tree is taken as
/// it stands: no environment is read in it, and a row's process inside it stays the row's.
#[test]
fn desktop_application_is_found_by_its_bundle_and_read_without_environments() {
    let machine = FakeMachine::new(vec![
        (
            50,
            process(1, "Claude").path("/Applications/Claude.app/Contents/MacOS/Claude"),
        ),
        (
            51,
            process(50, "disclaimer").path("/Applications/Claude.app/Contents/Helpers/disclaimer"),
        ),
        (
            52,
            process(51, "plata-mcp").environment("CLAUDE_CODE_SESSION_ID", "chat"),
        ),
        (100, process(51, "claude")),
        (
            70,
            process(1, "Safari").path("/Applications/Safari.app/Contents/MacOS/Safari"),
        ),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    let table = sampler.sample(&BTreeSet::from([100]), moment(0));

    assert_eq!(
        table.applications,
        vec![DesktopApplication {
            process_id: 50,
            name: "Claude.app".to_owned()
        }]
    );
    assert_eq!(ids(&table), [50, 51, 52, 100]);
    assert_eq!(machine.environment_reads(&[50, 51, 52, 100]), 0);
}

/// The markers of a process do not change while it lives, so they are read once. A new process
/// under the same number is another process: its own markers are read.
#[test]
fn markers_are_read_once_per_process_and_again_for_a_new_process_under_the_same_number() {
    let machine = FakeMachine::new(vec![(
        200,
        process(1, "node")
            .started(1)
            .environment("CLAUDE_CODE_SESSION_ID", "first"),
    )]);
    let mut sampler = ProcessResourceSampler::new(machine.kernel(999_999));

    sampler.sample(&BTreeSet::new(), moment(0));
    sampler.sample(&BTreeSet::new(), moment(5));
    assert_eq!(machine.environment_reads(&[200]), 1);

    machine.replace(
        200,
        process(1, "node")
            .started(2)
            .environment("CLAUDE_CODE_SESSION_ID", "second"),
    );
    let table = sampler.sample(&BTreeSet::new(), moment(10));

    assert_eq!(machine.environment_reads(&[200]), 2);
    assert_eq!(
        table
            .processes
            .first()
            .unwrap()
            .markers
            .first()
            .unwrap()
            .label,
        label_for_raw_identifier("second")
    );
}

// MARK: - Windows only

/// Windows hands an orphan to nobody: it keeps its parent's number, which a later process may
/// hold. A parent that started after its child is not its parent, so the child is an orphan, and
/// its tree is not the later process's.
#[test]
fn a_parent_started_after_its_child_is_no_parent_on_windows() {
    let machine = FakeMachine::new(vec![
        (
            200,
            process(40, "node.exe")
                .started(10)
                .environment("CLAUDE_CODE_SESSION_ID", "s"),
        ),
        (201, process(200, "node.exe").started(11)),
        // Number 40 now holds a process started after 200: a row's agent.
        (40, process(8, "claude.exe").started(20)),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.windows_kernel(999_999));

    let table = sampler.sample(&BTreeSet::from([40]), moment(0));

    assert_eq!(ids(&table), [40, 200, 201]);
    assert_eq!(sampled(&table, 200).parent_process_id, 0);
    assert_eq!(sampled(&table, 201).parent_process_id, 200);
    assert_eq!(
        sampled(&table, 200).markers,
        [SessionMarker::new(
            AgentSource::Claude,
            &label_for_raw_identifier("s")
        )]
    );
    assert!(sampled(&table, 40).markers.is_empty());
}

/// A name comes from the last part of a path that `\` separates, without the program's `.exe`,
/// and an installed application is
/// recognized whatever the case of its folder.
#[test]
fn a_windows_path_names_the_process_and_an_installed_application_in_any_case() {
    let machine = FakeMachine::new(vec![
        (
            300,
            process(4, "x")
                .path(r"C:\Users\someone\AppData\Local\Temp\tool\worker.exe")
                .environment("CODEX_THREAD_ID", "t"),
        ),
        (
            301,
            process(4, "y")
                .path(r"c:\program files\Docker\Docker.exe")
                .environment("CODEX_THREAD_ID", "t"),
        ),
    ]);
    let mut sampler = ProcessResourceSampler::new(machine.windows_kernel(999_999));

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(ids(&table), [300]);
    // Without `.exe`, as the core names a program: `bash.exe` is the shell `bash`.
    assert_eq!(sampled(&table, 300).name, "worker");
}

/// Without an adopter, an application starts at the process whose parent is outside it, and its
/// own helpers below are its tree, not applications of their own.
#[test]
fn without_an_adopter_an_application_starts_where_its_parent_is_outside_it() {
    let machine = FakeMachine::new(vec![
        (8, process(4, "explorer").path("/Windows/explorer.exe")),
        (
            50,
            process(8, "Claude").path("/Applications/Claude.app/Contents/MacOS/Claude"),
        ),
        (
            51,
            process(50, "helper").path("/Applications/Claude.app/Contents/Helpers/helper"),
        ),
    ]);
    let kernel = ProcessKernel {
        adopter: None,
        ..machine.kernel(999_999)
    };
    let mut sampler = ProcessResourceSampler::new(kernel);

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(
        table.applications,
        vec![DesktopApplication {
            process_id: 50,
            name: "Claude.app".to_owned()
        }]
    );
    assert_eq!(ids(&table), [50, 51]);
}

/// A process whose parent's old number now holds a shared host is no child of that host: it is not
/// grouped by folder, and the host's tree does not take it.
#[test]
fn a_stale_parent_that_is_now_a_host_does_not_make_a_host_child() {
    let machine = FakeMachine::new(vec![
        (
            500,
            process(1, "codex")
                .started(20)
                .path(DESKTOP_CODEX)
                .arguments(&[DESKTOP_CODEX, "app-server"]),
        ),
        (
            503,
            process(500, "plata-mcp")
                .started(10)
                .folder("/p/agent-watch")
                .environment("CODEX_THREAD_ID", "t"),
        ),
    ]);
    let kernel = ProcessKernel {
        parent_number_may_be_stale: true,
        ..machine.kernel(999_999)
    };
    let mut sampler = ProcessResourceSampler::new(kernel);

    let table = sampler.sample(&BTreeSet::new(), moment(0));

    assert_eq!(table.hosts.len(), 1);
    assert_eq!(sampled(&table, 503).parent_process_id, 0);
    assert_eq!(sampled(&table, 503).working_directory, None);
    assert_eq!(
        sampled(&table, 503).markers,
        [SessionMarker::new(
            AgentSource::Codex,
            &label_for_raw_identifier("t")
        )]
    );
}
