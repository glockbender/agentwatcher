//! A Unix other than macOS is not asked: no agent this app watches runs there yet. Every answer is
//! nothing, which the sender sends as a hook without process facts.

use agent_watch_core::Moment;
use agent_watch_core::process::PathSpelling;

use crate::Process;

pub(crate) const PATH_SPELLING: PathSpelling = PathSpelling {
    backslash_separates: false,
    program_suffix: "",
};

pub(crate) const PARENT_NUMBER_MAY_BE_STALE: bool = false;

pub(crate) fn process(_process_id: u32) -> Option<Process> {
    None
}

pub(crate) fn arguments(_process_id: u32) -> Option<Vec<String>> {
    None
}

pub(crate) fn moment(_created: u64) -> Option<Moment> {
    None
}
