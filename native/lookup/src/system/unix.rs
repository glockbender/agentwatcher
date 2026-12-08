//! Unix is not asked yet: the Swift sender answers there until the Rust one replaces it
//! (ADR-0039, «Половина Unix — позже»). Every answer is nothing, which the sender sends as a
//! hook without process facts.

use agent_watch_core::Moment;
use agent_watch_core::process::PathSpelling;

use crate::Process;

pub(crate) const PATH_SPELLING: PathSpelling = PathSpelling {
    backslash_separates: false,
    program_suffix: "",
};

pub(crate) fn process(_process_id: u32) -> Option<Process> {
    None
}

pub(crate) fn command_line(_process_id: u32) -> Option<String> {
    None
}

pub(crate) fn moment(_created: u64) -> Option<Moment> {
    None
}
