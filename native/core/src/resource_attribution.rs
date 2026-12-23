//! Splits the sampled processes between the live rows and the shared hosts.
//!
//! The rules, in the order they decide:
//!
//! 1. A process belongs to the nearest row root, shared host or desktop application above
//!    it, itself included. The tree wins over the environment: a `claude -p` started from a
//!    session inherits that session's marker, and its commands are still its own.
//! 2. Under a row's root, a direct child that is a shell starts `Commands`; any other child
//!    starts a `Helper` named after it. Everything under a child shares its part. `cmd` of
//!    Windows is a shell only with another shell right under it (`starts_commands`).
//! 3. Under a shared host, a direct child's subtree belongs to the thread the first marker in
//!    it names. The marker is looked for below the child too: the child is usually a system
//!    shell, whose environment the system may not show. With a marker no live row answers
//!    to, or with none and a shell at its top, the subtree is `UnclaimedCommands`; anything
//!    else is a `Helper` grouped by name and folder.
//! 4. A subtree with no root, host or application above it is an orphan of the row its first
//!    marker names, and unattributed when no live row answers to it.
//!
//! Every process lands in exactly one bucket, so the totals add up to the processes handed in.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::resources::{
    ApplicationResources, Boundary, DesktopApplication, HostPart, HostResources, Member,
    ProcessTable, ProcessorTicks, RateBasis, ResourcePart, ResourceReport, ResourceTotals,
    ResourceUsage, SampledProcess, SessionMarker, SessionResources, SharedAgentHost,
};
use crate::session::{SessionPhase, SessionSnapshot};
use crate::wire::AgentSource;

/// Names of the shells an agent runs its commands in: a shell child of an agent is a tool
/// command, any other child a helper.
const SHELL_NAMES: [&str; 10] = [
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "tcsh",
    "csh",
    "powershell",
    "pwsh",
];

/// The command prompt of Windows, without the `.exe` the sampler cuts off.
const COMMAND_PROMPT: &str = "cmd";

/// Where a process no bucket claims counts while it moves: an orphan that a row later claims
/// brings no time from here either.
const UNATTRIBUTED_BUCKET: &str = "unattributed";

/// The processes an open row's tree starts from: the agent's own and the viewer — the
/// terminal a background session was sent from, which stays alive, shows the session and
/// keeps MCP servers of its own. The sampler walks down from these and attribution hands each
/// process to the nearest one, so both read them here.
pub fn root_process_ids(session: &SessionSnapshot) -> Vec<i32> {
    if session.phase == SessionPhase::SessionClosed {
        return Vec::new();
    }
    [session.agent_process_id, session.viewer_process_id]
        .into_iter()
        .flatten()
        .collect()
}

/// The roots of every one of `sessions`, each once.
pub fn root_process_ids_of_all<'a>(
    sessions: impl IntoIterator<Item = &'a SessionSnapshot>,
) -> BTreeSet<i32> {
    sessions.into_iter().flat_map(root_process_ids).collect()
}

/// What the processes in `table` cost each of `sessions`, with a load for every bucket
/// `previous` already held.
pub fn report(
    table: &ProcessTable,
    sessions: &[SessionSnapshot],
    previous: Option<&ResourceReport>,
) -> ResourceReport {
    let tree = ProcessTree::new(table, RowDirectory::new(sessions));
    let mut count = Count::default();
    for process in &table.processes {
        count.take(process, tree.owner(process.process_id));
    }
    for session in sessions {
        if let Some(resources) = count.sessions.get_mut(session.id()) {
            resources.in_shared_server = session.runs_in_a_shared_server();
        }
    }
    count.basis.boundaries = tree.boundaries();

    let mut agent_watch_load = None;
    let mut machine_load = None;
    if let Some(previous) = previous {
        machine_load = machine_load_between(previous.processor, table.processor);
        // A table sampled no later than the report before it has no interval to spread the
        // time over, and nothing gets a load.
        let interval = table
            .sampled_at
            .elapsed_since(previous.sampled_at)
            .map(|interval| interval.as_secs_f64())
            .filter(|seconds| *seconds > 0.0);
        if let Some(interval) = interval {
            agent_watch_load = previous
                .agent_watch
                .zip(table.agent_watch)
                .map(|(before, now)| not_below_zero(now.cpu_time - before.cpu_time) / interval);
            count.set_loads(&cpu_loads(
                &count.basis,
                interval,
                &tree.processes,
                previous,
            ));
        }
    }

    ResourceReport {
        sampled_at: table.sampled_at,
        sessions: count.sessions,
        hosts: count.hosts.into_values().collect(),
        applications: count.applications.into_values().collect(),
        totals: count.totals,
        agent_watch: table.agent_watch,
        agent_watch_load,
        machine: table.machine,
        processor: table.processor,
        machine_load,
        rate_basis: count.basis,
    }
}

/// The processes counted so far, each in the one bucket its owner names.
#[derive(Default)]
struct Count {
    sessions: BTreeMap<String, SessionResources>,
    hosts: BTreeMap<i32, HostResources>,
    applications: BTreeMap<String, ApplicationResources>,
    totals: ResourceTotals,
    basis: RateBasis,
}

impl Count {
    fn take(&mut self, process: &SampledProcess, owner: &Owner) {
        let whole = usage(process, true);
        let bucket = bucket_of(owner);
        self.basis.members.insert(
            process.process_id,
            Member {
                bucket: bucket
                    .clone()
                    .unwrap_or_else(|| UNATTRIBUTED_BUCKET.to_owned()),
                name: process.name.clone(),
                started_at: process.started_at,
                cpu_time: whole.cpu_time,
                finished_children_cpu_time: process.finished_children_cpu_time,
            },
        );
        if let Some(bucket) = bucket {
            *self.basis.cpu_time.entry(bucket).or_default() += whole.cpu_time;
        }
        match owner {
            Owner::Session(id, part) => {
                let resources = self
                    .sessions
                    .entry(id.clone())
                    .or_insert_with(|| SessionResources::new(id));
                resources.total.add(whole);
                // The agent's reaped children are its finished commands, not the agent.
                let finished = ResourceUsage {
                    cpu_time: process.finished_children_cpu_time,
                    ..ResourceUsage::ZERO
                };
                let counted = if *part == ResourcePart::Agent {
                    [
                        Some((part.clone(), usage(process, false))),
                        (finished.cpu_time > 0.0)
                            .then_some((ResourcePart::FinishedCommands, finished)),
                    ]
                } else {
                    [Some((part.clone(), whole)), None]
                };
                for (part, usage) in counted.into_iter().flatten() {
                    self.totals.add_session_part(usage, &part);
                    resources.parts.entry(part).or_default().add(usage);
                }
            }
            Owner::Host(host, part) => {
                let resources = self
                    .hosts
                    .entry(host.process_id)
                    .or_insert_with(|| HostResources::new(*host));
                resources.parts.entry(part.clone()).or_default().add(whole);
                resources.total.add(whole);
                self.totals.add_host_part(whole, part);
            }
            Owner::Application(name) => {
                self.applications
                    .entry(name.clone())
                    .or_insert_with(|| ApplicationResources::new(name))
                    .total
                    .add(whole);
                self.totals.applications.add(whole);
            }
            Owner::Unattributed => self.totals.unattributed.add(whole),
        }
    }

    /// Gives every bucket the load counted for it, and none where none was.
    fn set_loads(&mut self, loads: &BTreeMap<String, f64>) {
        for (id, resources) in &mut self.sessions {
            resources.cpu_load = loads.get(id).copied();
        }
        for (process_id, resources) in &mut self.hosts {
            resources.cpu_load = loads.get(&host_bucket(*process_id)).copied();
        }
        for (name, resources) in &mut self.applications {
            resources.cpu_load = loads.get(&application_bucket(name)).copied();
        }
    }
}

/// Cores busy: the share of all cores' ticks that were busy, times the cores.
fn machine_load_between(
    before: Option<ProcessorTicks>,
    now: Option<ProcessorTicks>,
) -> Option<f64> {
    let (before, now) = before.zip(now)?;
    if now.total <= before.total || now.busy < before.busy {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "ticks counted between two readings are far below what a double holds whole"
    )]
    let share = (now.busy - before.busy) as f64 / (now.total - before.total) as f64;
    Some(share * f64::from(now.cores))
}

/// Cores used per bucket over `interval` seconds since the previous report.
///
/// Only whole buckets get a load. A part's time moves between parts when a command ends —
/// from `Commands` into the agent's counter of finished children — so a load per part would
/// show a finished command's whole life as one spike.
///
/// Time crosses between buckets the same way. A subtree of one bucket that hangs under
/// another — a thread's command under the shared host, a nested row's root under a session's
/// shell — lands in the other bucket's counter of finished children when it ends, after its
/// own bucket has already shown it. So its last known time is taken off the reaping bucket
/// once, in the report that no longer sees it. Taking off too much reads as idle, taking off
/// too little as a spike, so it is the whole subtree's time rather than its top's: what is
/// reaped is the top with every descendant it reaped first. A bucket whose time still went
/// down — a process left without being reaped inside it — reads as idle rather than negative.
///
/// No more is taken off than the bucket's counters of finished children grew by: Windows keeps
/// no such counter, and an ended child whose parent went before it is reaped by the system.
///
/// A process still running can change bucket too: a thread's row closes and its command goes
/// to the host, a row's agent goes to its application. The time it had brought the old bucket
/// is taken off the new one and given back to the old, so each shows only what was done in
/// the interval. So is the time of the children it reaped in that interval: they ran in the
/// old bucket, which has just lost them, and the new one would show their whole life as a
/// spike.
fn cpu_loads(
    now: &RateBasis,
    interval: f64,
    live_processes: &BTreeMap<i32, &SampledProcess>,
    previous: &ResourceReport,
) -> BTreeMap<String, f64> {
    let mut reaped: BTreeMap<&str, f64> = BTreeMap::new();
    for (process_id, boundary) in &previous.rate_basis.boundaries {
        let still_there = live_processes
            .get(process_id)
            .is_some_and(|live| live.started_at == boundary.started_at);
        if !still_there {
            *reaped.entry(&boundary.enclosing_bucket).or_default() += boundary.cpu_time;
        }
    }
    let grown = finished_children_growth(now, previous);
    let mut moved: BTreeMap<&str, f64> = BTreeMap::new();
    for (process_id, member) in &now.members {
        let Some(before) = previous.rate_basis.members.get(process_id) else {
            continue;
        };
        if before.name != member.name
            || before.started_at != member.started_at
            || before.bucket == member.bucket
        {
            continue;
        }
        let reaped_meanwhile =
            not_below_zero(member.finished_children_cpu_time - before.finished_children_cpu_time);
        let carried = before.cpu_time + reaped_meanwhile;
        *moved.entry(&member.bucket).or_default() += carried;
        *moved.entry(&before.bucket).or_default() -= carried;
    }
    let mut loads = BTreeMap::new();
    for (bucket, time) in &now.cpu_time {
        let Some(before) = previous.rate_basis.cpu_time.get(bucket) else {
            continue;
        };
        let of_bucket = |times: &BTreeMap<&str, f64>| {
            let time = times.get(bucket.as_str()).copied();
            time.unwrap_or(0.0)
        };
        let reaped = of_bucket(&reaped).min(of_bucket(&grown));
        let moved = of_bucket(&moved);
        let added = time - before - reaped - moved;
        loads.insert(bucket.clone(), not_below_zero(added) / interval);
    }
    loads
}

/// How much the counters of finished children grew in each bucket since the previous report,
/// counted by process: a process that left the bucket takes nothing off what the others reaped.
/// What one that changed bucket reaped counts in the bucket it left, which is given it back as
/// moved time.
fn finished_children_growth<'a>(
    now: &'a RateBasis,
    previous: &'a ResourceReport,
) -> BTreeMap<&'a str, f64> {
    let mut grown: BTreeMap<&str, f64> = BTreeMap::new();
    for (process_id, member) in &now.members {
        let before = previous
            .rate_basis
            .members
            .get(process_id)
            .filter(|before| before.started_at == member.started_at);
        let counted = before.map_or(0.0, |before| before.finished_children_cpu_time);
        let bucket = before.map_or(&member.bucket, |before| &before.bucket);
        *grown.entry(bucket).or_default() +=
            not_below_zero(member.finished_children_cpu_time - counted);
    }
    grown
}

/// `value`, or nothing where it is less than nothing — or is not a number at all.
pub(crate) fn not_below_zero(value: f64) -> f64 {
    if value > 0.0 { value } else { 0.0 }
}

fn usage(process: &SampledProcess, including_finished_children: bool) -> ResourceUsage {
    let finished = if including_finished_children {
        process.finished_children_cpu_time
    } else {
        0.0
    };
    ResourceUsage {
        footprint: process.footprint,
        resident: process.resident,
        cpu_time: process.cpu_time + finished,
        process_count: 1,
    }
}

/// The bucket a process counts in, or `None` for one nobody owns.
fn bucket_of(owner: &Owner) -> Option<String> {
    match owner {
        Owner::Session(id, _) => Some(id.clone()),
        Owner::Host(host, _) => Some(host_bucket(host.process_id)),
        Owner::Application(name) => Some(application_bucket(name)),
        Owner::Unattributed => None,
    }
}

fn host_bucket(process_id: i32) -> String {
    format!("host:{process_id}")
}

/// By name: an application can leave more than one process at the top of the tree, and they
/// are one application's.
fn application_bucket(name: &str) -> String {
    format!("application:{name}")
}

/// Which live row a process root or a marker answers to.
///
/// A marker resolves the way an event does in the engine: to the row with its own label
/// first, then to the row it continues (`SessionSnapshot::continued_by`). Closed rows answer
/// to nothing: what they leave running belongs to no live session.
struct RowDirectory {
    roots: BTreeMap<i32, String>,
    labels: BTreeMap<SessionMarker, String>,
}

impl RowDirectory {
    fn new(sessions: &[SessionSnapshot]) -> Self {
        let mut live: Vec<&SessionSnapshot> = sessions
            .iter()
            .filter(|session| session.phase != SessionPhase::SessionClosed)
            .collect();
        live.sort_by_key(|session| session.arrival_index);
        let mut roots = BTreeMap::new();
        let mut labels = BTreeMap::new();
        for session in &live {
            for process_id in root_process_ids(session) {
                roots
                    .entry(process_id)
                    .or_insert_with(|| session.id().to_owned());
            }
            labels
                .entry(SessionMarker::new(
                    session.source(),
                    session.session_label(),
                ))
                .or_insert_with(|| session.id().to_owned());
        }
        for session in &live {
            for copy in session.continued_by.iter().flatten() {
                labels
                    .entry(SessionMarker::new(session.source(), copy))
                    .or_insert_with(|| session.id().to_owned());
            }
        }
        Self { roots, labels }
    }

    fn row(&self, marker: &SessionMarker) -> Option<&str> {
        self.labels.get(marker).map(String::as_str)
    }
}

/// Whose a process is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Owner {
    Session(String, ResourcePart),
    Host(SharedAgentHost, HostPart),
    /// By the application's name: every process of one application counts together.
    Application(String),
    Unattributed,
}

/// What looking at one process and its parent says about its owner.
enum Answer {
    Owned(Owner),
    /// Whatever the process above it is.
    AsItsParent(i32),
}

/// The sampled processes as a tree, with the owner of each worked out once.
///
/// A process listed twice hangs where the first of its entries says, and is that entry
/// wherever the tree is asked about it: so every process has one parent, and no walk down
/// the tree meets a process a second time.
struct ProcessTree<'a> {
    processes: BTreeMap<i32, &'a SampledProcess>,
    hosts: BTreeMap<i32, SharedAgentHost>,
    applications: BTreeMap<i32, &'a DesktopApplication>,
    rows: RowDirectory,
    children: BTreeMap<i32, Vec<i32>>,
    owners: BTreeMap<i32, Owner>,
}

impl<'a> ProcessTree<'a> {
    fn new(table: &'a ProcessTable, rows: RowDirectory) -> Self {
        let mut processes = BTreeMap::new();
        let mut order = Vec::new();
        for process in &table.processes {
            if let Entry::Vacant(place) = processes.entry(process.process_id) {
                place.insert(process);
                order.push(process);
            }
        }
        let mut hosts = BTreeMap::new();
        for host in &table.hosts {
            hosts.entry(host.process_id).or_insert(*host);
        }
        let mut applications = BTreeMap::new();
        for application in &table.applications {
            applications
                .entry(application.process_id)
                .or_insert(application);
        }
        // In the table's order: the first marker in a subtree is looked for breadth first,
        // and which child comes first is the sampler's to say.
        let mut children: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for process in &order {
            if processes.contains_key(&process.parent_process_id) {
                children
                    .entry(process.parent_process_id)
                    .or_default()
                    .push(process.process_id);
            }
        }
        let mut tree = Self {
            processes,
            hosts,
            applications,
            rows,
            children,
            owners: BTreeMap::new(),
        };
        for process in order {
            tree.resolve(process.process_id);
        }
        tree
    }

    fn owner(&self, process_id: i32) -> &Owner {
        self.owners.get(&process_id).unwrap_or(&Owner::Unattributed)
    }

    /// Works out the owner of a process and of every process between it and the nearest one
    /// whose owner does not depend on its parent.
    ///
    /// By a loop and not by calling itself: a parent's number can come round to a process
    /// below it — on a system that hands a dead parent's number to a new process, or in a
    /// process that names itself as its parent. Such a chain has no top, so nothing is above
    /// it to own it, and it is left unattributed rather than followed for ever.
    fn resolve(&mut self, process_id: i32) {
        let mut chain = Vec::new();
        let mut current = process_id;
        let owner = loop {
            if let Some(known) = self.owners.get(&current) {
                break known.clone();
            }
            if chain.contains(&current) {
                break Owner::Unattributed;
            }
            match self.answer(current) {
                Answer::Owned(owner) => {
                    self.owners.insert(current, owner.clone());
                    break owner;
                }
                Answer::AsItsParent(parent) => {
                    chain.push(current);
                    current = parent;
                }
            }
        };
        for process_id in chain {
            self.owners.insert(process_id, owner.clone());
        }
    }

    fn answer(&self, process_id: i32) -> Answer {
        let Some(process) = self.processes.get(&process_id) else {
            return Answer::Owned(Owner::Unattributed);
        };
        if let Some(row) = self.rows.roots.get(&process_id) {
            return Answer::Owned(Owner::Session(row.clone(), ResourcePart::Agent));
        }
        if let Some(host) = self.hosts.get(&process_id) {
            return Answer::Owned(Owner::Host(*host, HostPart::Host));
        }
        if let Some(application) = self.applications.get(&process_id) {
            return Answer::Owned(Owner::Application(application.name.clone()));
        }
        let parent = process.parent_process_id;
        if !self.processes.contains_key(&parent) {
            // Nothing of ours above it: an orphan, if anything still names its session.
            let row = self
                .first_marker(process_id, None)
                .and_then(|marker| self.rows.row(marker));
            return Answer::Owned(row.map_or(Owner::Unattributed, |row| {
                Owner::Session(row.to_owned(), ResourcePart::Orphans)
            }));
        }
        if let Some(row) = self.rows.roots.get(&parent) {
            let part = if self.starts_commands(process) {
                ResourcePart::Commands
            } else {
                ResourcePart::Helper(process.name.clone())
            };
            return Answer::Owned(Owner::Session(row.clone(), part));
        }
        if let Some(host) = self.hosts.get(&parent) {
            return Answer::Owned(self.owner_of_host_child(process, *host));
        }
        Answer::AsItsParent(parent)
    }

    fn owner_of_host_child(&self, child: &SampledProcess, host: SharedAgentHost) -> Owner {
        let marker = self.first_marker(child.process_id, Some(host.source));
        if let Some(row) = marker.and_then(|marker| self.rows.row(marker)) {
            return Owner::Session(row.to_owned(), ResourcePart::Commands);
        }
        if marker.is_some() || self.starts_commands(child) {
            return Owner::Host(host, HostPart::UnclaimedCommands);
        }
        Owner::Host(
            host,
            HostPart::Helper {
                name: child.name.clone(),
                working_directory: child.working_directory.clone(),
            },
        )
    }

    /// Whether an agent's direct child is there to run a command. Claude Code runs its
    /// `PowerShell` tool as `cmd /c "chcp 65001 & powershell …"` (measured on Claude Code
    /// 2.1.354, Windows 10.0.22621), while an MCP server installed through npm is a `.cmd` file,
    /// which `cmd` runs too: only what `cmd` has started tells the two apart.
    fn starts_commands(&self, child: &SampledProcess) -> bool {
        is_shell(&child.name)
            || (child.name.eq_ignore_ascii_case(COMMAND_PROMPT)
                && self
                    .children
                    .get(&child.process_id)
                    .into_iter()
                    .flatten()
                    .filter_map(|process_id| self.processes.get(process_id))
                    .any(|below| is_shell(&below.name)))
    }

    /// The marker of the first process in a subtree that has one, breadth first, the subtree's
    /// top included. Stops at the root of a row, a host or an application: what is under it
    /// is not this subtree's to name. The top is never such a root itself — a root has its
    /// owner before anything is looked for. Of one process's markers, one a live row answers
    /// to comes first.
    fn first_marker(&self, process_id: i32, source: Option<AgentSource>) -> Option<&SessionMarker> {
        let mut queue = vec![process_id];
        let mut index = 0;
        while let Some(&current) = queue.get(index) {
            index += 1;
            if self.is_a_root(current) {
                continue;
            }
            let markers = || {
                self.processes
                    .get(&current)
                    .into_iter()
                    .flat_map(|process| &process.markers)
                    .filter(|marker| source.is_none_or(|source| marker.source == source))
            };
            let answered = markers().find(|marker| self.rows.row(marker).is_some());
            if let Some(marker) = answered.or_else(|| markers().next()) {
                return Some(marker);
            }
            queue.extend(self.children.get(&current).into_iter().flatten());
        }
        None
    }

    fn is_a_root(&self, process_id: i32) -> bool {
        self.rows.roots.contains_key(&process_id)
            || self.hosts.contains_key(&process_id)
            || self.applications.contains_key(&process_id)
    }

    /// Every process whose bucket differs from its parent's, with the parent's bucket and the
    /// time of its whole subtree within its own bucket.
    fn boundaries(&self) -> BTreeMap<i32, Boundary> {
        let mut found = BTreeMap::new();
        for (process_id, process) in &self.processes {
            // A parent the table does not hold is nobody's, and so is in no bucket.
            let Some(enclosing) = bucket_of(self.owner(process.parent_process_id)) else {
                continue;
            };
            let Some(own) = bucket_of(self.owner(*process_id)) else {
                continue;
            };
            if enclosing == own {
                continue;
            }
            found.insert(
                *process_id,
                Boundary {
                    cpu_time: self.subtree_time(*process_id, &own),
                    enclosing_bucket: enclosing,
                    started_at: process.started_at,
                },
            );
        }
        found
    }

    fn subtree_time(&self, process_id: i32, bucket: &str) -> f64 {
        let mut time = 0.0;
        let mut queue = vec![process_id];
        let mut index = 0;
        while let Some(&current) = queue.get(index) {
            index += 1;
            let Some(process) = self.processes.get(&current) else {
                continue;
            };
            if bucket_of(self.owner(current)).as_deref() != Some(bucket) {
                continue;
            }
            time += process.cpu_time + process.finished_children_cpu_time;
            queue.extend(self.children.get(&current).into_iter().flatten());
        }
        time
    }
}

/// Windows keeps a program's name in the case its file has, so the case says nothing.
fn is_shell(name: &str) -> bool {
    SHELL_NAMES
        .iter()
        .any(|shell| name.eq_ignore_ascii_case(shell))
}
