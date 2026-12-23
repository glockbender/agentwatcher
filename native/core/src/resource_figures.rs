//! A report as the figures a person is shown, and how each figure is written.
//!
//! One place for the wording, so the menu, the settings and the debug log agree.

use crate::process::CODEX_APPLICATIONS;
use crate::resource_attribution::not_below_zero;
use crate::resources::{
    MemoryPressure, ResourcePart, ResourceReport, ResourceUsage, SessionResources,
};
use crate::session::SessionSnapshot;
use crate::wire::AgentSource;

/// Memory and processor load of a group of processes, as a figure is shown: the agents beside
/// the menu's summary, one line of the machine's total.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceFigure {
    /// Bytes of footprint — the processes' own memory (ADR-0024).
    pub footprint: u64,
    /// Cores busy, 1 being one core fully used, or `None` until a report has a previous one
    /// to count from.
    pub cpu_load: Option<f64>,
}

/// The whole machine, as the Resources page shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MachineFigure {
    pub physical: u64,
    pub used: u64,
    pub swap_used: u64,
    pub pressure: Option<MemoryPressure>,
    pub cores: Option<u32>,
    pub load: Option<f64>,
    pub agents: ResourceFigure,
    /// The desktop applications' own processes.
    pub applications: ResourceFigure,
    pub agent_watch: Option<ResourceFigure>,
    /// Processes whose environment names a session that is closed or unknown. Memory only.
    pub left_behind: ResourceFigure,
    pub everything_else: ResourceFigure,
}

/// The loads there are, together, or `None` when there is none to add.
fn together(loads: impl Iterator<Item = f64>) -> Option<f64> {
    loads.reduce(|sum, load| sum + load)
}

impl ResourceReport {
    /// Every row and every shared host with what they run — agents, MCP servers, commands and
    /// orphans. The desktop applications' own processes and what closed sessions left are
    /// counted apart, in `machine_figure`.
    pub fn agents(&self) -> ResourceFigure {
        let mut usage = self.totals.agents;
        usage.add(self.totals.helpers);
        usage.add(self.totals.commands);
        usage.add(self.totals.orphans);
        let sessions = self
            .sessions
            .values()
            .filter_map(|session| session.cpu_load);
        let hosts = self.hosts.iter().filter_map(|host| host.cpu_load);
        ResourceFigure {
            footprint: usage.footprint,
            cpu_load: together(sessions.chain(hosts)),
        }
    }

    /// Codex's desktop application whole: its own processes, the server every chat runs in with
    /// the server's helpers, and the commands of the chats. `None` when none of it runs.
    ///
    /// A chat has no process of its own, so this is the one honest figure of what it costs.
    /// Commands a system ties to a chat stand in that chat's row, and the rest in the server's
    /// part. The server that terminals share, and its threads, are not the application's.
    pub fn codex_application(&self) -> Option<ResourceFigure> {
        let applications = self
            .applications
            .iter()
            .filter(|one| CODEX_APPLICATIONS.contains(&one.name.as_str()))
            .map(|one| (one.total.footprint, one.cpu_load));
        let servers = self
            .hosts
            .iter()
            .filter(|one| one.host.source == AgentSource::Codex && one.host.in_application)
            .map(|one| (one.total.footprint, one.cpu_load));
        let application: Vec<(u64, Option<f64>)> = applications.chain(servers).collect();
        if application.is_empty() {
            return None;
        }
        let ours = SessionSnapshot::id_for(AgentSource::Codex, "");
        let chats = self
            .sessions
            .iter()
            .filter(|(id, chat)| {
                id.starts_with(&ours) && !chat.has_agent_process() && !chat.in_shared_server
            })
            .map(|(_, chat)| (chat.total.footprint, chat.cpu_load));
        let all: Vec<(u64, Option<f64>)> = application.into_iter().chain(chats).collect();
        Some(ResourceFigure {
            footprint: all
                .iter()
                .fold(0, |sum, (footprint, _)| sum.saturating_add(*footprint)),
            cpu_load: together(all.iter().filter_map(|(_, load)| *load)),
        })
    }

    /// The machine's memory in use and its load, split into the agents, their desktop
    /// applications, Agent Watch, what closed sessions left, and everything else. `None`
    /// until the machine's memory in use could be read.
    pub fn machine_figure(&self) -> Option<MachineFigure> {
        let machine = self.machine?;
        let used = machine.used?;
        let agents = self.agents();
        let applications = ResourceFigure {
            footprint: self.applications.iter().fold(0, |sum, application| {
                sum.saturating_add(application.total.footprint)
            }),
            cpu_load: together(self.applications.iter().filter_map(|one| one.cpu_load)),
        };
        let own = self.agent_watch.map(|usage| ResourceFigure {
            footprint: usage.footprint,
            cpu_load: self.agent_watch_load,
        });
        let left_behind = ResourceFigure {
            footprint: self.totals.unattributed.footprint,
            cpu_load: None,
        };
        let counted = agents
            .footprint
            .saturating_add(applications.footprint)
            .saturating_add(own.map_or(0, |own| own.footprint))
            .saturating_add(left_behind.footprint);
        let counted_load = agents.cpu_load.unwrap_or(0.0)
            + applications.cpu_load.unwrap_or(0.0)
            + self.agent_watch_load.unwrap_or(0.0);
        Some(MachineFigure {
            physical: machine.physical,
            used,
            swap_used: machine.swap_used,
            pressure: machine.pressure,
            cores: self.processor.map(|processor| processor.cores),
            load: self.machine_load,
            agents,
            applications,
            agent_watch: own,
            left_behind,
            // Footprint counts compressed and swapped memory whole, so the parts can add up
            // to more than is in use; the rest is then nothing rather than less than nothing.
            everything_else: ResourceFigure {
                footprint: used.saturating_sub(counted),
                cpu_load: self
                    .machine_load
                    .map(|load| not_below_zero(load - counted_load)),
            },
        })
    }
}

impl SessionResources {
    /// The session's total, as its row and its card show it.
    pub fn figure(&self) -> ResourceFigure {
        ResourceFigure {
            footprint: self.total.footprint,
            cpu_load: self.cpu_load,
        }
    }

    /// Whether the agent's own process is in this session. A thread of a shared host has
    /// none: the agent is the host's process, so the row holds only the thread's commands.
    pub fn has_agent_process(&self) -> bool {
        self.parts.contains_key(&ResourcePart::Agent)
    }

    /// The `count` parts that hold the most memory, heaviest first. Finished commands hold
    /// none, and a part at zero says nothing a reader can use. Ties go by name, so the order
    /// does not change between two reports with the same numbers.
    pub fn heaviest_parts(&self, count: usize) -> Vec<(&ResourcePart, &ResourceUsage)> {
        let mut parts: Vec<_> = self
            .parts
            .iter()
            .filter(|(_, usage)| usage.footprint > 0)
            .collect();
        parts.sort_by(|(part, usage), (other_part, other_usage)| {
            other_usage
                .footprint
                .cmp(&usage.footprint)
                .then_with(|| format::name(part).cmp(format::name(other_part)))
        });
        parts.truncate(count);
        parts
    }
}

/// How a figure is written wherever it is shown.
pub mod format {
    use super::{MachineFigure, MemoryPressure, ResourceFigure, ResourcePart, not_below_zero};

    /// Binary units, as a system's own process list counts them: «830 MB», «3.4 GB».
    pub fn memory(bytes: u64) -> String {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a figure written to one decimal place of a gigabyte"
        )]
        let megabytes = bytes as f64 / 1_048_576.0;
        if megabytes >= 1024.0 {
            format!("{:.1} GB", megabytes / 1024.0)
        } else {
            format!("{megabytes:.0} MB")
        }
    }

    /// Percent of one core: two busy cores are 200%.
    pub fn load(cores: f64) -> String {
        format!("{} CPU", percent(cores))
    }

    /// «140%»: the load without its unit, where a symbol beside it says what it is.
    pub fn percent(cores: f64) -> String {
        format!("{:.0}%", not_below_zero(cores) * 100.0)
    }

    /// What a part of a session is called in a card: «agent», an MCP server by its own name.
    pub fn name(part: &ResourcePart) -> &str {
        match part {
            ResourcePart::Agent => "agent",
            ResourcePart::Helper(name) => name,
            ResourcePart::Commands => "commands",
            ResourcePart::FinishedCommands => "finished commands",
            ResourcePart::Orphans => "left running",
        }
    }

    /// «3.4 GB · 140% CPU», or the memory alone before the load is known.
    pub fn short(figure: ResourceFigure) -> String {
        match figure.cpu_load {
            Some(cores) => format!("{} · {}", memory(figure.footprint), load(cores)),
            None => memory(figure.footprint),
        }
    }

    /// «310% of 1400%»: the machine's load beside what all its cores could give.
    pub fn share(cores: f64, of_cores: Option<u32>) -> String {
        let busy = percent(cores);
        match of_cores {
            Some(total) => format!("{busy} of {}%", u64::from(total) * 100),
            None => busy,
        }
    }

    /// «37.4 GB of 48.0 GB», with the swap and a pressure above normal when there are.
    pub fn memory_in_use(machine: &MachineFigure) -> String {
        let mut parts = vec![format!(
            "{} of {}",
            memory(machine.used),
            memory(machine.physical)
        )];
        if machine.swap_used > 0 {
            parts.push(format!("{} swap", memory(machine.swap_used)));
        }
        match machine.pressure {
            Some(MemoryPressure::Warning) => parts.push("pressure high".to_owned()),
            Some(MemoryPressure::Critical) => parts.push("pressure critical".to_owned()),
            Some(MemoryPressure::Normal) | None => {}
        }
        parts.join(" · ")
    }

    /// What a screen reader says for the same figure.
    pub fn spoken(figure: ResourceFigure) -> String {
        let memory = memory(figure.footprint);
        match figure.cpu_load {
            Some(cores) => format!("Agents use {memory} of memory and {}", load(cores)),
            None => format!("Agents use {memory} of memory"),
        }
    }
}
