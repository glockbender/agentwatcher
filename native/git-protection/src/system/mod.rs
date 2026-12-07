//! Everything that asks the operating system lives here, one implementation per system behind
//! the same names. The rest of the package names no system: it decides, and this module only
//! carries the decision out. Waiting for a pipe is not here: the package reads each pipe on a
//! thread of its own, the same way everywhere.
//!
//! The Windows implementation refuses every call until it is written: a refusal stops the
//! operation, so an unwritten part can never let a push through.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
