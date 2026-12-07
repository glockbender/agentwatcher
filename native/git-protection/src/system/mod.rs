//! Everything that asks the operating system lives here, one implementation per system behind
//! the same names. The rest of the package names no system: it decides, and this module only
//! carries the decision out.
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

/// What one wait for input brought.
#[cfg_attr(
    windows,
    expect(
        dead_code,
        reason = "step 1.2 of docs/windows-plan.md writes the Windows half"
    )
)]
pub enum Input {
    /// Nothing yet: wait again after checking for cancellation.
    Waiting,
    /// This many bytes were read into the buffer.
    Bytes(usize),
    /// The writer closed its end.
    End,
}

/// Why waiting for input failed.
#[cfg_attr(
    windows,
    expect(
        dead_code,
        reason = "step 1.2 of docs/windows-plan.md writes the Windows half"
    )
)]
pub enum InputFailure {
    /// The time left cannot be waited for.
    Timeout,
    /// The input cannot be read.
    Unreadable,
}

/// What one attempt to write to the caller's output did.
#[cfg(feature = "mcp-fixture")]
#[cfg_attr(
    windows,
    expect(
        dead_code,
        reason = "step 1.2 of docs/windows-plan.md writes the Windows half"
    )
)]
pub enum Written {
    /// This many bytes went out.
    Bytes(usize),
    /// The write was interrupted; try again at once.
    Again,
    /// The reader is not ready; try again shortly.
    Later,
    /// The reader is gone.
    Closed,
}
