//! Git protection's hook in an agent's profile, on disk: the Windows twin of the part of the Swift
//! app's `GitHookInstaller` that reads and writes the file.
//!
//! What the profile says and what an action leaves is the core's (`git_hook_profile`). The
//! command, and which commands found in a file are the app's, come from the caller: they name
//! where Git protection is installed. Here are the folder, the lock shared with the hooks'
//! writer, the check that nobody wrote the file in between, and the write. For Codex with the
//! Windows command, the rule in its profile's `rules/` folder goes with the hook (ADR-0038).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use agent_watch_core::AgentSource;
use agent_watch_core::git_hook_profile;
use agent_watch_core::git_hook_profile::{
    CODEX_RULES_FILE, CODEX_RULES_FOLDER, GitHookAction, GitHookCommand, GitHookEdit,
    GitHookRefusal, GitHookState, codex_rules_bytes, codex_rules_state, edit_git_hook_written_as,
    profile_bytes, profile_file_name,
};
use agent_watch_core::tooling_changes::Failure;

use crate::agent_install::{link_is_lost, read_bytes, replace_file};
use crate::disk_usage::plain;
use crate::system::{LockRefused, ProfileLock};

/// Why a profile was not changed. The agent's file stands as it did when one is returned, except
/// when the disk kept Codex's rules file after the hook was taken out: trying again removes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHookError {
    /// The core would not edit the file; `text` says why as the Swift app does.
    Refused(GitHookRefusal, PathBuf),
    /// Another of the app's writers is changing this profile now.
    Busy(PathBuf),
    /// The file changed while it was being edited. Trying again reads it anew.
    Changed(PathBuf),
    /// The path goes through a link whose target is not there: a disk that is away. The hook may
    /// stand behind it.
    LinkIsLost(PathBuf),
    /// The disk refused this path.
    Disk(PathBuf, ErrorKind),
}

impl GitHookError {
    /// What the Swift app says in the same case.
    pub fn text(&self) -> String {
        match self {
            Self::Refused(refusal, path) => refusal.text(&path.display().to_string()),
            Self::Busy(path) => Failure::Busy.text(&path.display().to_string()),
            Self::Changed(path) => Failure::ChangedMeanwhile.text(&path.display().to_string()),
            Self::LinkIsLost(path) => format!(
                "{} cannot be read: it is behind a link that leads nowhere.",
                path.display()
            ),
            Self::Disk(path, kind) => format!("Could not write {}: {kind}.", path.display()),
        }
    }
}

/// Does `action` to Git protection's hook in the agent's profile folder `profile`, and says where
/// the hook stands afterwards.
///
/// A profile folder that is not there is made for an install and is `Absent` otherwise. A file
/// that is a link is edited where it points, so the link stays. Status reads without the lock: a
/// file is only ever replaced whole, so any reading is a whole one. Codex with the Windows command
/// also gets the app's rules file, under the same lock: an install writes it, a removal deletes
/// it, and the hook counts as registered only with the rule as it would be written now.
///
/// # Errors
///
/// When the core refuses the file, another writer holds the profile, the file changed during the
/// edit, or the disk refuses.
pub fn apply_git_hook(
    action: GitHookAction,
    source: AgentSource,
    profile: &Path,
    command: GitHookCommand<'_>,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookState, GitHookError> {
    let rule = match (source, command) {
        (AgentSource::Codex, GitHookCommand::WindowsExecutor(executor)) => Some(executor),
        _ => None,
    };
    change_profile(action, source, profile, rule, |original| {
        edit_git_hook_written_as(original, action, source, command, is_ours)
    })
}

/// Takes the hook out as `apply_git_hook` does, and leaves Codex's rules file: for a
/// folder that shares it with another one, where the hook stays and needs it.
///
/// # Errors
///
/// As `apply_git_hook`.
pub fn remove_git_hook_and_leave_the_rule(
    source: AgentSource,
    profile: &Path,
    command: GitHookCommand<'_>,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookState, GitHookError> {
    let action = GitHookAction::Remove;
    change_profile(action, source, profile, None, |original| {
        edit_git_hook_written_as(original, action, source, command, is_ours)
    })
}

/// How often and how long apart `take_out_git_hook` tries a profile somebody else is writing.
const TAKE_OUT_TRIES: u32 = 10;
const TAKE_OUT_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// Takes Git protection's hook for `executor`, and Codex's rule with it, out of a profile even
/// where somebody changed its group: the uninstaller's removal, since a hook left behind names a
/// program that is gone and refuses the agent every command. A profile somebody is writing now is
/// tried again for about two seconds: nobody comes back to it later.
///
/// # Errors
///
/// As `apply_git_hook`, but never `Customized`.
pub fn take_out_git_hook(
    source: AgentSource,
    profile: &Path,
    executor: &str,
    is_ours: impl Fn(&str) -> bool,
) -> Result<GitHookState, GitHookError> {
    let rule = (source == AgentSource::Codex).then_some(executor);
    let mut tries = 0;
    loop {
        tries += 1;
        let result = change_profile(GitHookAction::Remove, source, profile, rule, |original| {
            git_hook_profile::take_out_git_hook(original, source, &is_ours)
        });
        match result {
            Err(GitHookError::Busy(_) | GitHookError::Changed(_)) if tries < TAKE_OUT_TRIES => {
                std::thread::sleep(TAKE_OUT_PAUSE);
            }
            result => return result,
        }
    }
}

/// Reads the profile, writes what `edit` makes of it, and does `action` to Codex's rule for the
/// executor `rule`, all under the profile's lock.
fn change_profile(
    action: GitHookAction,
    source: AgentSource,
    profile: &Path,
    rule: Option<&str>,
    edit: impl FnOnce(Option<&[u8]>) -> Result<GitHookEdit, GitHookRefusal>,
) -> Result<GitHookState, GitHookError> {
    if !profile.exists() {
        if link_is_lost(profile) {
            return Err(GitHookError::LinkIsLost(profile.to_path_buf()));
        }
        if action != GitHookAction::Install {
            return Ok(GitHookState::Absent);
        }
        std::fs::create_dir_all(profile)
            .map_err(|error| GitHookError::Disk(profile.to_path_buf(), error.kind()))?;
    }
    let named = profile.join(profile_file_name(source));
    let path = std::fs::canonicalize(&named).map_or(named, plain);
    let _lock = if action == GitHookAction::Status {
        None
    } else {
        Some(ProfileLock::take(profile).map_err(|refused| match refused {
            LockRefused::Busy => GitHookError::Busy(profile.to_path_buf()),
            LockRefused::System => GitHookError::Disk(profile.to_path_buf(), ErrorKind::Other),
        })?)
    };
    let original = read(&path)?;
    let edit = edit(original.as_deref())
        .map_err(|refusal| GitHookError::Refused(refusal, path.clone()))?;
    // The rule before the hook: a rule alone gives the executor no way in, while a hook alone
    // guards Codex with no way for it to reach the window.
    if action == GitHookAction::Install
        && let Some(executor) = rule
    {
        write_rule(profile, executor)?;
    }
    let state = match edit {
        GitHookEdit::Leave(state) => state,
        GitHookEdit::Write { document, state } => {
            let bytes = profile_bytes(&document)
                .ok_or_else(|| GitHookError::Disk(path.clone(), ErrorKind::InvalidData))?;
            // The agent, or the person, may have written the file since it was read: writing now
            // would put back what they replaced.
            if read(&path)? != original {
                return Err(GitHookError::Changed(path));
            }
            replace_file(&path, &bytes)
                .map_err(|error| GitHookError::Disk(path.clone(), error.kind()))?;
            state
        }
    };
    match (action, rule) {
        (GitHookAction::Status, Some(executor))
            if state == GitHookState::Registered && !rule_stands(profile, executor)? =>
        {
            Ok(GitHookState::NeedsRepair)
        }
        (GitHookAction::Remove, Some(_)) => remove_rule(profile).map(|()| state),
        _ => Ok(state),
    }
}

/// The app's rules file in Codex's profile: the app's alone, so it is written and removed whole.
fn rules_path(profile: &Path) -> PathBuf {
    profile.join(CODEX_RULES_FOLDER).join(CODEX_RULES_FILE)
}

fn rule_stands(profile: &Path, executor: &str) -> Result<bool, GitHookError> {
    let found = read(&rules_path(profile))?;
    Ok(codex_rules_state(found.as_deref(), executor) == GitHookState::Registered)
}

fn write_rule(profile: &Path, executor: &str) -> Result<(), GitHookError> {
    if rule_stands(profile, executor)? {
        return Ok(());
    }
    let path = rules_path(profile);
    let bytes = codex_rules_bytes(executor)
        .ok_or_else(|| GitHookError::Disk(path.clone(), ErrorKind::InvalidInput))?;
    replace_file(&path, &bytes).map_err(|error| GitHookError::Disk(path, error.kind()))
}

fn remove_rule(profile: &Path) -> Result<(), GitHookError> {
    let path = rules_path(profile);
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(GitHookError::Disk(path, error.kind()))
        }
        _ => Ok(()),
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, GitHookError> {
    read_bytes(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => GitHookError::LinkIsLost(path.to_path_buf()),
        kind => GitHookError::Disk(path.to_path_buf(), kind),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXECUTOR: &str = r"C:\x\agent-watch-git.exe";

    fn is_ours(command: &str) -> bool {
        command == EXECUTOR || git_hook_profile::codex_windows_executor(command).is_some()
    }

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("AgentWatch{name}.{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn apply(
        action: GitHookAction,
        source: AgentSource,
        profile: &Path,
    ) -> Result<GitHookState, GitHookError> {
        let command = GitHookCommand::WindowsExecutor(EXECUTOR);
        apply_git_hook(action, source, profile, command, is_ours)
    }

    #[test]
    fn a_path_is_named_as_the_person_writes_it() {
        for (verbatim, written) in [
            (
                r"\\?\C:\Users\a\.codex\hooks.json",
                r"C:\Users\a\.codex\hooks.json",
            ),
            (
                r"\\?\UNC\server\share\settings.json",
                r"\\server\share\settings.json",
            ),
            (
                r"\\?\Volume{1}\settings.json",
                r"\\?\Volume{1}\settings.json",
            ),
            (r"C:\plain\settings.json", r"C:\plain\settings.json"),
        ] {
            assert_eq!(plain(PathBuf::from(verbatim)), PathBuf::from(written));
        }
    }

    /// Status reads without the lock; a change waits for it. The lock is held on another thread,
    /// as another of the app's writers would hold it: a mutex is its own thread's to take again.
    #[test]
    fn status_reads_both_profiles_in_the_same_folder_during_a_write_lock() {
        let root = scratch("GitHookLock");
        let sources = [AgentSource::Claude, AgentSource::Codex];
        for source in sources {
            assert_eq!(
                apply(GitHookAction::Install, source, &root),
                Ok(GitHookState::Registered)
            );
        }
        let (held, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let holder = {
            let root = root.clone();
            std::thread::spawn(move || {
                let _lock = ProfileLock::take(&root).unwrap();
                held.0.send(()).unwrap();
                let _ = release.1.recv();
            })
        };
        held.1.recv().unwrap();
        for source in sources {
            assert_eq!(
                apply(GitHookAction::Status, source, &root),
                Ok(GitHookState::Registered)
            );
            assert_eq!(
                apply(GitHookAction::Remove, source, &root),
                Err(GitHookError::Busy(root.clone()))
            );
        }
        release.0.send(()).unwrap();
        holder.join().unwrap();
        for source in sources {
            assert_eq!(
                apply(GitHookAction::Remove, source, &root),
                Ok(GitHookState::Absent)
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Whoever wrote the file between the reading and the write keeps what they wrote.
    #[test]
    fn a_file_changed_during_the_edit_is_not_written_over() {
        let root = scratch("GitHookChanged");
        let path = root.join("hooks.json");
        std::fs::write(&path, "{}").unwrap();
        let (action, source) = (GitHookAction::Install, AgentSource::Codex);
        let command = GitHookCommand::WindowsExecutor(EXECUTOR);
        let result = change_profile(action, source, &root, Some(EXECUTOR), |original| {
            std::fs::write(&path, r#"{"theirs":1}"#).unwrap();
            edit_git_hook_written_as(original, action, source, command, is_ours)
        });
        assert!(
            matches!(result, Err(GitHookError::Changed(_))),
            "{result:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"theirs":1}"#);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The uninstaller waits for another of the app's writers: nobody comes back to a hook it
    /// leaves.
    #[test]
    fn the_uninstaller_waits_for_a_profile_that_is_being_written() {
        let root = scratch("GitHookWait");
        apply(GitHookAction::Install, AgentSource::Codex, &root).unwrap();
        let (held, taken) = std::sync::mpsc::channel();
        let holder = {
            let root = root.clone();
            std::thread::spawn(move || {
                let _lock = ProfileLock::take(&root).unwrap();
                held.send(()).unwrap();
                std::thread::sleep(TAKE_OUT_PAUSE);
            })
        };
        taken.recv().unwrap();
        assert_eq!(
            take_out_git_hook(AgentSource::Codex, &root, EXECUTOR, is_ours),
            Ok(GitHookState::Absent)
        );
        holder.join().unwrap();
        assert!(!rules_path(&root).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex guarded by a hook with no rule could not reach the window, so a rule that cannot be
    /// written keeps the hook out; and a rules file that cannot be read keeps no hook in.
    #[test]
    fn a_rule_the_disk_refuses_leaves_no_hook_behind() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;
        let root = scratch("GitHookRule");
        std::fs::write(root.join(CODEX_RULES_FOLDER), "a file").unwrap();
        let refused = apply(GitHookAction::Install, AgentSource::Codex, &root);
        assert!(
            matches!(refused, Err(GitHookError::Disk(..))),
            "{refused:?}"
        );
        assert!(!root.join("hooks.json").exists());

        std::fs::remove_file(root.join(CODEX_RULES_FOLDER)).unwrap();
        apply(GitHookAction::Install, AgentSource::Codex, &root).unwrap();
        // Held so that it can be deleted and not read.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_DELETE)
            .open(rules_path(&root))
            .unwrap();
        assert!(read_bytes(&rules_path(&root)).is_err());
        assert_eq!(
            apply(GitHookAction::Remove, AgentSource::Codex, &root),
            Ok(GitHookState::Absent)
        );
        drop(held);
        assert!(!rules_path(&root).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
