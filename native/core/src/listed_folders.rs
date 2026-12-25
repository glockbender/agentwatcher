//! Adding a folder to an agent's list and taking one off it, as far as it is one rule in both
//! shells: whether a folder is listed already, which of its files another folder uses too, what is
//! done with the hooks in it and which entries of the list stay. The disk, and the order in which
//! the two hooks go, are the shell's (`docs/agent-install.md`).

use crate::agent_install::InstallationState;
use crate::wire::AgentSource;

/// One folder of an agent, as the caller's system resolves links in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place<'a> {
    pub folder: &'a str,
    /// What installing puts in the folder: Claude's plugin, or Codex's file.
    pub hooks: &'a str,
    /// The profile Git protection's hook is in.
    pub profile: &'a str,
}

/// What becomes of one of the app's files in a folder that leaves the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// The app's part of it is taken out.
    TakeOut,
    /// A link makes the file serve another folder too, the one at this place among the known: it
    /// stays, and the log says so.
    SharedWith(usize),
    /// It stays for the same reason, and the log has said so of the same file.
    SaidAlready,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forgetting {
    pub hooks: Leaving,
    pub profile: Leaving,
    /// The places of the listed folders that stay listed.
    pub kept: Vec<usize>,
}

/// Whether `folder` is one of the agent's `known` folders. All of them are canonical paths.
pub fn is_listed(folder: &str, known: &[&str]) -> bool {
    known.contains(&folder)
}

/// What taking `place` off the list comes to. `known` holds every folder of the agent, the default
/// one first; `listed` the canonical path of every entry of the list. `None` for the default
/// folder, which is never forgotten. A listed folder that became a link to it leaves the list, and
/// the hooks stay: they are the default folder's.
pub fn forgetting(place: &Place, known: &[Place], listed: &[&str]) -> Option<Forgetting> {
    let is_default = known.first()?.folder == place.folder;
    if is_default && !listed.contains(&place.folder) {
        return None;
    }
    let with = |is_shared: &dyn Fn(&Place) -> bool| {
        known
            .iter()
            .position(|other| (is_default || other.folder != place.folder) && is_shared(other))
    };
    let hooks =
        with(&|other| other.hooks == place.hooks).map_or(Leaving::TakeOut, Leaving::SharedWith);
    let profile = match with(&|other| other.profile == place.profile) {
        Some(_) if place.profile == place.hooks => Leaving::SaidAlready,
        Some(other) => Leaving::SharedWith(other),
        None => Leaving::TakeOut,
    };
    Some(Forgetting {
        hooks,
        profile,
        kept: (0..)
            .zip(listed)
            .filter(|(_, listed)| **listed != place.folder)
            .map(|(place, _)| place)
            .collect(),
    })
}

/// What is done with the app's hooks in a folder that leaves the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksLeaving {
    Remove,
    /// None are there. A removal that stopped halfway may have left the plugin's empty folder.
    ClearRemains,
    Nothing,
    /// The file does not read and is never written over: it stays, and the log says so.
    LeaveUnread,
}

pub fn hooks_leaving(state: &InstallationState, source: AgentSource) -> HooksLeaving {
    match (state, source) {
        (InstallationState::Absent, AgentSource::Claude) => HooksLeaving::ClearRemains,
        (InstallationState::Absent, AgentSource::Codex) => HooksLeaving::Nothing,
        (InstallationState::Unreadable, _) => HooksLeaving::LeaveUnread,
        _ => HooksLeaving::Remove,
    }
}
