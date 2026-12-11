//! Agent Watch on Windows: the shell on Slint (ADR-0034) over `agent_watch_core` and
//! `agent_watch_windows`. The rules stay in the core; this package draws and wires.
//!
//! So far it holds nothing but its dependency: the widget comes next (step 5.3 of
//! `docs/windows-plan.md`).

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("agent-watch-windows-shell builds on Windows only");

fn main() {}
