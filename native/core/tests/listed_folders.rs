//! Adding a folder to an agent's list and taking one off it.

use agent_watch_core::AgentSource;
use agent_watch_core::agent_install::InstallationState;
use agent_watch_core::listed_folders::{
    Forgetting, HooksLeaving, Leaving, Place, forgetting, hooks_leaving, is_listed,
};

const fn place<'a>(folder: &'a str, hooks: &'a str, profile: &'a str) -> Place<'a> {
    Place {
        folder,
        hooks,
        profile,
    }
}

const HOME: Place = place("/h", "/h/plugin", "/h/settings");

#[test]
fn a_folder_of_its_own_gives_up_both_files_and_leaves_the_list() {
    let work = place("/w", "/w/plugin", "/w/settings");
    assert_eq!(
        forgetting(&work, &[HOME, work], &["/o", "/w", "/w"]),
        Some(Forgetting {
            hooks: Leaving::TakeOut,
            profile: Leaving::TakeOut,
            kept: vec![0],
        })
    );
}

#[test]
fn a_file_another_folder_uses_stays() {
    let linked = place("/w", "/h/plugin", "/w/settings");
    let answer = forgetting(&linked, &[HOME, linked], &["/w"]).unwrap();
    assert_eq!(
        (answer.hooks, answer.profile),
        (Leaving::SharedWith(0), Leaving::TakeOut)
    );
    let linked = place("/w", "/w/plugin", "/o/settings");
    let other = place("/o", "/o/plugin", "/o/settings");
    let answer = forgetting(&linked, &[HOME, linked, other], &["/w", "/o"]).unwrap();
    assert_eq!(
        (answer.hooks, answer.profile, answer.kept),
        (Leaving::TakeOut, Leaving::SharedWith(2), vec![1])
    );
}

/// Codex keeps both hooks in one file: the log names it once.
#[test]
fn one_shared_file_is_told_of_once() {
    let home = place("/h", "/h/hooks", "/h/hooks");
    let linked = place("/w", "/h/hooks", "/h/hooks");
    let answer = forgetting(&linked, &[home, linked], &["/w"]).unwrap();
    assert_eq!(
        (answer.hooks, answer.profile),
        (Leaving::SharedWith(0), Leaving::SaidAlready)
    );
}

#[test]
fn the_default_folder_is_never_forgotten() {
    assert_eq!(forgetting(&HOME, &[HOME], &["/w"]), None);
    assert_eq!(forgetting(&HOME, &[], &["/h"]), None);
}

/// A listed folder that became a link to the default one has the default one's canonical path.
#[test]
fn a_link_to_the_default_folder_leaves_the_list_and_its_hooks_stay() {
    assert_eq!(
        forgetting(&HOME, &[HOME], &["/w", "/h"]),
        Some(Forgetting {
            hooks: Leaving::SharedWith(0),
            profile: Leaving::SharedWith(0),
            kept: vec![0],
        })
    );
}

#[test]
fn a_folder_is_listed_once() {
    assert!(is_listed("/w", &["/h", "/w"]));
    assert!(!is_listed("/w/x", &["/h", "/w"]));
}

#[test]
fn what_leaves_with_the_folder_depends_on_what_is_in_it() {
    use HooksLeaving::{ClearRemains, LeaveUnread, Nothing, Remove};
    let stale = InstallationState::Stale {
        sender_paths: vec!["/gone".to_owned()],
    };
    for (state, claude, codex) in [
        (InstallationState::Absent, ClearRemains, Nothing),
        (InstallationState::Unreadable, LeaveUnread, LeaveUnread),
        (InstallationState::Installed, Remove, Remove),
        (InstallationState::Unheard, Remove, Remove),
        (stale, Remove, Remove),
    ] {
        assert_eq!(hooks_leaving(&state, AgentSource::Claude), claude);
        assert_eq!(hooks_leaving(&state, AgentSource::Codex), codex);
    }
}
