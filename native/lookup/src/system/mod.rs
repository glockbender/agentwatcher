//! The questions put to the operating system, one implementation per system under the same names.
//! `windows.rs` with its submodules and `macos.rs` are the only places of the package allowed
//! `unsafe` (ADR-0039).

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{PARENT_NUMBER_MAY_BE_STALE, PATH_SPELLING, arguments, moment, process};
#[cfg(windows)]
pub(crate) use windows::{machine, process_wait};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    PARENT_NUMBER_MAY_BE_STALE, PATH_SPELLING, account_home, arguments, moment, process,
};

#[cfg(not(any(windows, target_os = "macos")))]
mod unix;
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) use unix::{PARENT_NUMBER_MAY_BE_STALE, PATH_SPELLING, arguments, moment, process};

// What macOS answers with is parsed by plain code, compiled for the tests on every system so that
// it is tested where it is written.
#[cfg(any(target_os = "macos", test))]
mod start_buffer;
