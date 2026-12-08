//! The questions put to the operating system, one implementation per system under the same names.
//! `windows.rs` is the one place of the package allowed `unsafe` (ADR-0039).

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{PATH_SPELLING, command_line, moment, process};

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub(crate) use unix::{PATH_SPELLING, command_line, moment, process};
