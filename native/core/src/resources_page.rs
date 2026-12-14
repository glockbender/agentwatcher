//! What the Resources page of the settings window says: its switches and notes, and the lines of
//! what the machine reads now.
//!
//! The lines are the same whatever the state, so nothing moves on the page when watching is
//! switched or a reading arrives. With no row open nothing is read, by design: no timer runs
//! while there is nothing to watch. Drawing the page is the caller's.

use crate::resource_figures::ResourceFigure;
use crate::resource_figures::format::{memory, memory_in_use, share, short};
use crate::resources::ResourceReport;
use crate::settings_pages::IconHome;

pub const WATCH_SWITCH: &str = "Watch what agents use";
pub const WATCH_NOTE: &str = "Every 5 seconds while a session is open, Agent Watch reads the memory \
     and processor time of each agent and of everything it started: MCP servers, commands, and what \
     they left running.";
pub const SHOW_HEADER: &str = "Show";
pub const MENU_SWITCH: &str = "Beside the menu's summary";
pub const CARD_SWITCH: &str = "In a widget row's card";
pub const MACHINE_HEADER: &str = "This Mac now";
pub const MACHINE_NOTE: &str = "Memory is what Activity Monitor shows for each process, and the \
     parts can add up to more than is in use when memory is compressed or swapped. CPU counts one \
     busy core as 100%, as Activity Monitor does.";

/// The machine's group heading: the Mac's above, the PC's where the icon lives in a tray.
pub const fn machine_header(home: IconHome) -> &'static str {
    match home {
        IconHome::MenuBar => MACHINE_HEADER,
        IconHome::Tray => "This PC now",
    }
}

/// The note under the machine's group. On Windows memory is the private working set, the figure
/// of Task Manager's Memory column (ADR-0054), and Task Manager counts all cores as 100% where
/// this page counts one.
pub const fn machine_note(home: IconHome) -> &'static str {
    match home {
        IconHome::MenuBar => MACHINE_NOTE,
        IconHome::Tray => {
            "Memory is each process's private working set, as Task Manager's Memory column shows \
             it; memory processes share is not counted. CPU counts one busy core as 100%, where \
             Task Manager counts all cores as 100%."
        }
    }
}

/// The note under the two switches of where figures show: one line in both states, so the page
/// does not move when watching is switched.
pub const fn show_note(is_on: bool) -> &'static str {
    if is_on {
        "A row shows its own figures as a part: add Memory & CPU in Rows."
    } else {
        "Turn on watching above to show the figures."
    }
}

/// The titles of the lines, in the order they stand.
pub const TITLES: [&str; 7] = [
    "Memory in use",
    "CPU",
    "Agents",
    "Claude and ChatGPT apps",
    "Agent Watch",
    "Left by closed sessions",
    "Everything else",
];

/// One line: what it is and what it reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub title: &'static str,
    pub value: String,
}

const NOT_READ: &str = "Not read";

/// The lines of what the machine reads now. `is_reading` says whether a reading is coming: with
/// no row open, none is.
pub fn lines(report: Option<&ResourceReport>, is_on: bool, is_reading: bool) -> Vec<Line> {
    if !is_on {
        return every_line("Off");
    }
    let Some(report) = report else {
        return every_line(if is_reading {
            "Reading…"
        } else {
            "No session open"
        });
    };
    let own = report.agent_watch.as_ref().map(|usage| {
        short(ResourceFigure {
            footprint: usage.footprint,
            cpu_load: report.agent_watch_load,
        })
    });
    let own = own.unwrap_or_else(|| NOT_READ.to_owned());
    let values = match report.machine_figure() {
        None => [
            NOT_READ.to_owned(),
            NOT_READ.to_owned(),
            short(report.agents()),
            NOT_READ.to_owned(),
            own,
            memory(report.totals.unattributed.footprint),
            NOT_READ.to_owned(),
        ],
        Some(machine) => [
            memory_in_use(&machine),
            machine
                .load
                .map_or_else(|| "Reading…".to_owned(), |load| share(load, machine.cores)),
            short(machine.agents),
            if report.applications.is_empty() {
                "Not running".to_owned()
            } else {
                short(machine.applications)
            },
            own,
            memory(machine.left_behind.footprint),
            short(machine.everything_else),
        ],
    };
    TITLES
        .into_iter()
        .zip(values)
        .map(|(title, value)| Line { title, value })
        .collect()
}

fn every_line(value: &str) -> Vec<Line> {
    TITLES
        .into_iter()
        .map(|title| Line {
            title,
            value: value.to_owned(),
        })
        .collect()
}
