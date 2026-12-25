//! Puts Agent Watch into the agents on this machine, and takes it back out: the Windows twin of
//! the Swift app's `ToolingInstaller`.
//!
//! What to write and what a configuration means is the core's (`agent_watch_core::agent_install`)
//! and is tested there without a disk. What lives here is the disk: which file, where, and how to
//! leave it in a state another program can read. On Windows Claude Code runs a hook as a program
//! with its words apart and Codex runs it in PowerShell, so each agent's entries are written in
//! that form (`docs/agent-install.md`, «Команда хука на Windows»).

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_watch_core::agent_folders::default_folder_name;
use agent_watch_core::agent_install::{
    CLAUDE_PLUGIN_FOLDER, CLAUDE_PLUGIN_HOOKS, CLAUDE_PLUGIN_MANIFEST, CODEX_HOOKS_FILE,
    HookCommandForm, HookDelivery, HooksFileChange, InstallationState, adding_our_hooks_written_as,
    backup_name, change_codex_hooks, claude_hooks_document_written_as, claude_plugin_manifest,
    configuration_file, hooks, installation_state, is_our_plugin_manifest, read_codex_hooks_file,
    read_hooks_file, removing_our_hooks, sender_paths,
};
use agent_watch_core::{AgentSource, JsonValue, Moment};

use crate::disk_usage::plain;
use crate::system::{LockRefused, ProfileLock};

/// Why a change to an agent was not made. Nothing was written when one is returned, except
/// where it says otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// A path Agent Watch was asked to change or take back but cannot prove it put there.
    NotOurs(PathBuf),
    /// A configuration file that exists but does not read. Never written over: what it holds
    /// cannot be read, so what a write would destroy cannot be known either.
    Unreadable(PathBuf),
    /// Another of the app's writers is changing this folder now. Trying again later is safe.
    Busy(PathBuf),
    /// The file changed while it was being edited. Trying again reads it anew.
    Changed(PathBuf),
    /// The disk refused this path.
    Disk(PathBuf, ErrorKind),
}

/// How each agent on Windows runs a hook, measured with Claude Code 2.1.335 and Codex
/// 0.174.0-alpha.17 on Windows 10.0.22621.
pub fn command_form(source: AgentSource) -> HookCommandForm {
    match source {
        AgentSource::Claude => HookCommandForm::ProgramAndArguments,
        AgentSource::Codex => HookCommandForm::PowerShellCall,
    }
}

/// The installer of one home folder: the default folder of each agent is under it.
pub struct Installer {
    home: PathBuf,
}

impl Installer {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    /// The folder an agent uses when nothing in its environment names another.
    pub fn default_folder(&self, source: AgentSource) -> PathBuf {
        self.home.join(default_folder_name(source))
    }

    /// Where this agent's hook file lives, for a message that has to name it.
    pub fn hooks_path(&self, source: AgentSource, folder: Option<&Path>) -> PathBuf {
        let folder = self.folder(source, folder);
        match source {
            AgentSource::Claude => claude_hooks_path(&folder),
            AgentSource::Codex => codex_hooks_path(&folder),
        }
    }

    /// What `remove_hooks` takes out or edits: Claude Code's plugin folder, Codex's own file.
    pub fn removed_path(&self, source: AgentSource, folder: &Path) -> PathBuf {
        match source {
            AgentSource::Claude => claude_plugin_path(folder),
            AgentSource::Codex => codex_hooks_path(folder),
        }
    }

    /// How much of Agent Watch is in this agent's folder. `delivery` is what is known about the
    /// records ever having run: no file says it, so whoever remembers hands it in.
    pub fn hook_state(
        &self,
        source: AgentSource,
        folder: Option<&Path>,
        delivery: HookDelivery,
    ) -> InstallationState {
        let path = self.hooks_path(source, folder);
        let read = match read_bytes(&path) {
            Ok(bytes) => match source {
                AgentSource::Claude => read_hooks_file(bytes.as_deref()),
                AgentSource::Codex => read_codex_hooks_file(bytes.as_deref()),
            },
            Err(_) => return InstallationState::Unreadable,
        };
        let document = match read {
            Ok(Some(document)) => document,
            Ok(None) if source == AgentSource::Claude => return InstallationState::Absent,
            Ok(None) => JsonValue::Object(std::collections::BTreeMap::new()),
            Err(_) => return InstallationState::Unreadable,
        };
        installation_state(
            &sender_paths(&document, source),
            &hooks(source),
            |sender| Path::new(sender).is_file(),
            delivery,
        )
    }

    /// Writes the agent's hooks against `sender_path`, in the folder given or the default one.
    ///
    /// # Errors
    ///
    /// When the folder or file is somebody else's, cannot be read, is being changed by another
    /// of the app's writers, or the disk refuses.
    pub fn install_hooks(
        &self,
        source: AgentSource,
        folder: Option<&Path>,
        sender_path: &str,
        hooks: &[&str],
    ) -> Result<(), InstallError> {
        let folder = self.folder(source, folder);
        let form = command_form(source);
        match source {
            AgentSource::Claude => {
                // Writing a manifest into somebody else's folder of the same name would make it
                // look like ours, and removal trusts the manifest.
                refuse_a_folder_that_is_not_ours(&folder)?;
                write(&claude_plugin_manifest(), &claude_manifest_path(&folder))?;
                write(
                    &claude_hooks_document_written_as(sender_path, hooks, form),
                    &claude_hooks_path(&folder),
                )
            }
            AgentSource::Codex => change_codex(&folder, |document| {
                adding_our_hooks_written_as(document, source, sender_path, hooks, form)
            }),
        }
    }

    /// Takes the agent's hooks out of the folder given or the default one.
    ///
    /// # Errors
    ///
    /// As `install_hooks`.
    pub fn remove_hooks(
        &self,
        source: AgentSource,
        folder: Option<&Path>,
    ) -> Result<(), InstallError> {
        let folder = self.folder(source, folder);
        match source {
            AgentSource::Claude => {
                let plugin = claude_plugin_path(&folder);
                refuse_a_folder_that_is_not_ours(&folder)?;
                if !plugin.exists() {
                    return Ok(());
                }
                // The hooks first: a removal that stops halfway then leaves the manifest, which
                // is what lets the next one go on.
                let hooks = plugin.join("hooks");
                if hooks.exists() {
                    std::fs::remove_dir_all(&hooks).map_err(|error| disk(&hooks, &error))?;
                }
                std::fs::remove_dir_all(&plugin).map_err(|error| disk(&plugin, &error))
            }
            // A folder that is gone holds no hooks, and taking them out does not make it.
            AgentSource::Codex if !folder.exists() => {
                if link_is_lost(&folder) {
                    Err(InstallError::Unreadable(codex_hooks_path(&folder)))
                } else {
                    Ok(())
                }
            }
            AgentSource::Codex => change_codex(&folder, |document| {
                removing_our_hooks(document, AgentSource::Codex)
            }),
        }
    }

    fn folder(&self, source: AgentSource, folder: Option<&Path>) -> PathBuf {
        folder.map_or_else(|| self.default_folder(source), Path::to_path_buf)
    }
}

/// The folder Claude Code loads a personal plugin from: `skills/` in whichever folder it was
/// started with.
fn claude_plugin_path(folder: &Path) -> PathBuf {
    folder.join(PathBuf::from_iter(CLAUDE_PLUGIN_FOLDER))
}

fn claude_manifest_path(folder: &Path) -> PathBuf {
    claude_plugin_path(folder).join(PathBuf::from_iter(CLAUDE_PLUGIN_MANIFEST))
}

fn claude_hooks_path(folder: &Path) -> PathBuf {
    claude_plugin_path(folder).join(PathBuf::from_iter(CLAUDE_PLUGIN_HOOKS))
}

/// Codex's hooks file in whichever folder it was started with.
fn codex_hooks_path(folder: &Path) -> PathBuf {
    folder.join(CODEX_HOOKS_FILE)
}

/// Refuses unless the plugin folder is absent, carries our own manifest — the installer is the
/// only thing that writes one — or holds no file at all, as an install or a removal that stopped
/// halfway leaves it. One behind a link whose target is away is not absent.
fn refuse_a_folder_that_is_not_ours(folder: &Path) -> Result<(), InstallError> {
    let plugin = claude_plugin_path(folder);
    if !plugin.exists() {
        return if link_is_lost(&plugin) {
            Err(InstallError::Unreadable(plugin))
        } else {
            Ok(())
        };
    }
    let ours = std::fs::read(claude_manifest_path(folder))
        .is_ok_and(|manifest| is_our_plugin_manifest(&manifest));
    if ours || holds_no_file(&plugin) {
        Ok(())
    } else {
        Err(InstallError::NotOurs(plugin))
    }
}

/// Whether there is nothing in a folder but folders. One that cannot be read, or holds a link,
/// counts as holding something.
fn holds_no_file(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_dir()) && holds_no_file(&entry.path())
            })
        })
    })
}

/// Merges into Codex's own file under the folder's lock, saving the file first: it holds
/// somebody else's hooks beside ours.
fn change_codex(
    folder: &Path,
    change: impl FnOnce(&JsonValue) -> JsonValue,
) -> Result<(), InstallError> {
    std::fs::create_dir_all(folder).map_err(|error| disk(folder, &error))?;
    let _lock = ProfileLock::take(folder).map_err(|refused| match refused {
        LockRefused::Busy => InstallError::Busy(folder.to_path_buf()),
        LockRefused::System => InstallError::Disk(folder.to_path_buf(), ErrorKind::Other),
    })?;
    // A file that is a link is edited where it points, so the link stays; the copy goes beside
    // the link, not into somebody's folder of configuration files.
    let named = codex_hooks_path(folder);
    let path = std::fs::canonicalize(&named).map_or_else(|_| named.clone(), plain);
    let bytes = read_bytes(&path).map_err(|_| InstallError::Unreadable(path.clone()))?;
    match change_codex_hooks(bytes.as_deref(), change) {
        Err(_) => Err(InstallError::Unreadable(path)),
        Ok(HooksFileChange::Unchanged) => Ok(()),
        Ok(HooksFileChange::Write { document, back_up }) => {
            if back_up && let Some(bytes) = &bytes {
                save_a_copy(&named, bytes)?;
            }
            // Codex, or the person, may have written the file since it was read.
            if read_bytes(&path).map_err(|_| InstallError::Unreadable(path.clone()))? != bytes {
                return Err(InstallError::Changed(path));
            }
            write(&document, &path)
        }
    }
}

/// A file's bytes, `None` when there is none. Any other failure is not "none": to a writer the
/// two are opposites. `NotFound` is such a failure only for a lost link.
pub(crate) fn read_bytes(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound && !link_is_lost(path) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `path`, or a folder above it, is a link or a junction whose target is not there: a
/// disk that is away. What stands behind it comes back with the disk, hooks included.
pub(crate) fn link_is_lost(path: &Path) -> bool {
    path.ancestors().any(|part| {
        std::fs::symlink_metadata(part).is_ok_and(|found| found.file_type().is_symlink())
            && !part.exists()
    })
}

/// Whether `file` in `folder` is on the disk the same one as in another of the agent's `known`
/// folders, the default one first: two of them can share a part through a link, and what is taken
/// out of one is then gone from the other. The default folder counts even when `folder` is a link
/// to it.
pub fn is_shared(folder: &Path, known: &[PathBuf], file: impl Fn(&Path) -> PathBuf) -> bool {
    let (Ok(own), Ok(here)) = (
        std::fs::canonicalize(folder),
        std::fs::canonicalize(file(folder)),
    ) else {
        return false;
    };
    known.iter().enumerate().any(|(at, other)| {
        (at == 0 || std::fs::canonicalize(other).is_ok_and(|other| other != own))
            && std::fs::canonicalize(file(other)).is_ok_and(|there| there == here)
    })
}

/// Saves the bytes of a file the app is about to change and does not own, beside it, under a
/// name of the moment; a copy of the same second gets the next suffix rather than being written
/// over. The bytes are the ones the change was decided on, read under the lock.
fn save_a_copy(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Err(InstallError::Disk(
            path.to_path_buf(),
            ErrorKind::InvalidInput,
        ));
    };
    let now = now().ok_or_else(|| InstallError::Disk(path.to_path_buf(), ErrorKind::Other))?;
    for attempt in 1.. {
        let copy = backup_name(name, now, attempt)
            .map(|copy| folder.join(copy))
            .ok_or_else(|| InstallError::Disk(path.to_path_buf(), ErrorKind::Other))?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy)
        {
            Ok(mut file) => {
                return file
                    .write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .map_err(|error| disk(&copy, &error));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(disk(&copy, &error)),
        }
    }
    Err(InstallError::Disk(path.to_path_buf(), ErrorKind::Other))
}

/// The system's clock as the core counts time; `None` before 1970 or past the year 2262.
pub(crate) fn now() -> Option<Moment> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_nanos()).ok())
        .map(Moment::from_unix_nanoseconds)
}

/// Writes a configuration file the app owns, in the form `JSONEncoder` gives it.
fn write(document: &JsonValue, path: &Path) -> Result<(), InstallError> {
    let bytes = configuration_file(document)
        .ok_or_else(|| InstallError::Disk(path.to_path_buf(), ErrorKind::InvalidData))?;
    replace_file(path, &bytes).map_err(|error| disk(path, &error))
}

/// Writes a file whole or not at all: the bytes go to a file beside it, which then takes its
/// name. A reader sees the old file or the new one, never half of one.
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // One name per write, so two writes at once in this process or another never share one.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Err(ErrorKind::InvalidInput.into());
    };
    std::fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(
        ".{name}.agentwatch-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    written
        .and_then(|()| std::fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

fn disk(path: &Path, error: &std::io::Error) -> InstallError {
    InstallError::Disk(path.to_path_buf(), error.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two of the app's writers never merge into one profile at once: while one holds the
    /// folder, the other is told it is busy and writes nothing. The lock is the folder's, so
    /// another spelling of it is the same lock.
    #[test]
    fn a_second_writer_of_one_profile_is_told_it_is_busy() {
        let home = std::env::temp_dir().join(format!("AgentWatchLockTests.{}", std::process::id()));
        let folder = home.join(".codex");
        std::fs::create_dir_all(&folder).unwrap();
        let (held, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let other = folder.to_str().unwrap().to_uppercase() + "\\";
        let holder = std::thread::spawn(move || {
            let _lock = ProfileLock::take(Path::new(&other)).unwrap();
            held.0.send(()).unwrap();
            let _ = release.1.recv();
        });
        held.1.recv().unwrap();

        let installer = Installer::new(home.clone());
        let hooks = hooks(AgentSource::Codex);
        assert_eq!(
            installer.install_hooks(AgentSource::Codex, None, r"C:\x.exe", &hooks),
            Err(InstallError::Busy(folder.clone()))
        );
        assert!(!folder.join("hooks.json").exists());

        release.0.send(()).unwrap();
        holder.join().unwrap();
        installer
            .install_hooks(AgentSource::Codex, None, r"C:\x.exe", &hooks)
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Codex, or the person, wrote the file between the reading and the write: it is theirs.
    #[test]
    fn a_file_changed_during_the_edit_is_not_written_over() {
        let folder =
            std::env::temp_dir().join(format!("AgentWatchChangedTests.{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = codex_hooks_path(&folder);
        std::fs::write(&path, "{}").unwrap();
        let hooks = hooks(AgentSource::Codex);
        let result = change_codex(&folder, |document| {
            std::fs::write(&path, r#"{"theirs":1}"#).unwrap();
            let form = command_form(AgentSource::Codex);
            adding_our_hooks_written_as(document, AgentSource::Codex, r"C:\x.exe", &hooks, form)
        });
        assert!(
            matches!(result, Err(InstallError::Changed(_))),
            "{result:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"theirs":1}"#);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn taking_hooks_out_of_a_folder_that_is_gone_does_not_make_it() {
        let home = std::env::temp_dir().join(format!("AgentWatchGoneTests.{}", std::process::id()));
        for source in [AgentSource::Claude, AgentSource::Codex] {
            let result = Installer::new(home.clone()).remove_hooks(source, None);
            assert_eq!(result, Ok(()), "{source:?}");
        }
        assert!(!home.exists());
    }
}
