//! Changing an agent's hooks, as far as it is one rule in both shells: what a press comes to, why
//! a change was not made and what the event log says of it. The disk and its order of steps are
//! the shell's (`docs/agent-install.md`).

use crate::agent_install::InstallationState;
use crate::wire::AgentSource;

/// Why a change to an agent was not made. Nothing was written over what is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Something the app was asked to change or take back but cannot prove it put there.
    NotOurs,
    /// A configuration file that is there and does not read. What it holds cannot be known, so
    /// what a write would destroy cannot be either.
    Unreadable,
    /// The way to the file goes through a link whose target is not there, such as a disk that is
    /// away. What stands behind it comes back with the disk.
    LinkIsLost,
    /// A listed folder that is not on the disk. Installing would make a folder no agent reads.
    MissingFolder,
    /// Somebody else saved the file while it was being edited here. Theirs stays.
    ChangedMeanwhile,
    /// Another of the app's writers holds the folder.
    Busy,
}

impl Failure {
    /// The reason in words, naming the file or folder.
    pub fn text(self, path: &str) -> String {
        match self {
            Self::NotOurs => format!("{path} was not written by Agent Watch"),
            Self::Unreadable => format!("{path} cannot be read"),
            Self::LinkIsLost => {
                format!("{path} cannot be read: it is behind a link that leads nowhere")
            }
            Self::MissingFolder => format!("{path} does not exist"),
            Self::ChangedMeanwhile => {
                format!("{path} changed while it was being edited; try again")
            }
            Self::Busy => format!("{path} is being changed by another Agent Watch; try again"),
        }
    }
}

/// What the page shows about a change that failed for `reason`.
pub fn failed_on_the_page(reason: &str) -> String {
    format!("Could not change the integration: {reason}")
}

/// What the event log says about it.
pub fn failed_in_the_log(reason: &str) -> String {
    format!("Tooling change failed: {reason}")
}

/// What a press on a folder's hooks does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Install,
    Remove,
    /// The setup guide only connects: hooks that stand by now are left alone.
    Nothing,
    Refuse(Failure),
}

/// What a press on the hooks of a folder in `state` does. `is_listed` is a folder a person added,
/// `exists` whether it is on the disk, `allows_removal` false for the setup guide's press.
///
/// A listed folder that is not there is a mistyped or removed path. The default folder may simply
/// not exist yet, and installing makes it.
pub fn step(
    state: &InstallationState,
    is_listed: bool,
    exists: bool,
    allows_removal: bool,
) -> Step {
    if *state == InstallationState::Unreadable {
        Step::Refuse(Failure::Unreadable)
    } else if state.wants_installing() {
        if is_listed && !exists {
            Step::Refuse(Failure::MissingFolder)
        } else {
            Step::Install
        }
    } else if allows_removal {
        Step::Remove
    } else {
        Step::Nothing
    }
}

/// A line of the event log about an agent's folders. Files and folders are named by their paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line<'a> {
    /// `folder`: a listed one, `None` for the agent's default.
    HooksRemoved {
        folder: Option<&'a str>,
    },
    AlreadyListed {
        folder: &'a str,
    },
    Listed {
        folder: &'a str,
    },
    NoLongerListed {
        folder: &'a str,
    },
    /// A listed folder that is gone from the disk leaves the list all the same.
    FolderIsGone {
        folder: &'a str,
    },
    /// A link makes one file serve two folders, and the other one keeps its hooks.
    SharedWith {
        file: &'a str,
        other: &'a str,
    },
    /// Never written over: the folder leaves the list and the file stays.
    LeftUnread {
        file: &'a str,
    },
    /// A plugin of the same name that is somebody's, or ours with somebody's work beside it.
    LeftNotOurs {
        file: &'a str,
    },
    /// What a removal that stopped halfway had left.
    RemainsRemoved {
        folder: &'a str,
    },
    GitHookRemoved {
        folder: &'a str,
    },
}

impl Line<'_> {
    pub fn text(self, source: AgentSource) -> String {
        let name = source.shown_name();
        match self {
            Self::HooksRemoved { folder: None } => format!("{name} hooks removed"),
            Self::HooksRemoved {
                folder: Some(folder),
            } => format!("{name} hooks removed from {folder}"),
            Self::AlreadyListed { folder } => {
                format!("{folder} is already one of {name}'s folders")
            }
            Self::Listed { folder } => format!("Listed {folder} as a {name} folder"),
            Self::NoLongerListed { folder } => format!("{folder} is no longer a {name} folder"),
            Self::FolderIsGone { folder } => {
                format!("{folder} is not there — hooks in it, if any, stay")
            }
            Self::SharedWith { file, other } => {
                format!("{file} is also used by {other} — left as it is")
            }
            Self::LeftUnread { file } => format!("{file} cannot be read — left as it is"),
            Self::LeftNotOurs { file } => {
                format!("{file} holds files Agent Watch did not write — left as it is")
            }
            Self::RemainsRemoved { folder } => {
                format!("The rest of an interrupted removal is gone from {folder}")
            }
            Self::GitHookRemoved { folder } => {
                format!("Git protection's hook removed from {folder}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_installs_what_is_not_whole_and_removes_what_is() {
        let stale = InstallationState::Stale {
            sender_paths: vec!["/gone".to_owned()],
        };
        let incomplete = InstallationState::Incomplete {
            missing: vec!["Stop".to_owned()],
        };
        for state in [InstallationState::Absent, incomplete, stale] {
            assert_eq!(step(&state, false, false, true), Step::Install);
            assert_eq!(step(&state, true, true, false), Step::Install);
            assert_eq!(
                step(&state, true, false, true),
                Step::Refuse(Failure::MissingFolder)
            );
        }
        for state in [InstallationState::Installed, InstallationState::Unheard] {
            assert_eq!(step(&state, true, true, true), Step::Remove);
            assert_eq!(step(&state, false, true, false), Step::Nothing);
        }
    }

    #[test]
    fn a_file_nobody_can_read_is_never_written() {
        for allows_removal in [true, false] {
            assert_eq!(
                step(&InstallationState::Unreadable, false, true, allows_removal),
                Step::Refuse(Failure::Unreadable)
            );
        }
    }

    #[test]
    fn the_log_names_the_agent_and_the_folder() {
        let (claude, codex) = (AgentSource::Claude, AgentSource::Codex);
        assert_eq!(
            Line::HooksRemoved { folder: None }.text(codex),
            "Codex hooks removed"
        );
        assert_eq!(
            Line::HooksRemoved { folder: Some("/w") }.text(codex),
            "Codex hooks removed from /w"
        );
        assert_eq!(
            Line::Listed { folder: "/w" }.text(claude),
            format!("Listed /w as a {} folder", claude.shown_name())
        );
        assert_eq!(
            failed_on_the_page(&Failure::MissingFolder.text("/w")),
            "Could not change the integration: /w does not exist"
        );
    }
}
