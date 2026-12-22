//! Real files in a real folder: the cases of `ToolingInstallerTests` under the same names, and the
//! forms Windows needs. What this writer is for is what it leaves on disk for another program,
//! so a test that stubbed the disk would check only the part that was never in doubt.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use agent_watch_core::AgentSource;
use agent_watch_core::agent_install::{HookDelivery, InstallationState, hooks};
use agent_watch_windows::agent_install::{InstallError, Installer};

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn make_home() -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let home = std::env::temp_dir().join(format!(
        "AgentWatchToolingTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    Scratch(home)
}

/// A sender in a folder whose name holds both kinds of quote PowerShell reads, so a word that
/// does not survive its quoting shows here.
fn make_sender(home: &Path) -> String {
    let folder = home.join("O'Brien O’Neil");
    std::fs::create_dir_all(&folder).unwrap();
    let sender = folder.join("agent-watch-send.exe");
    std::fs::write(&sender, b"").unwrap();
    sender.to_str().unwrap().to_owned()
}

fn install(installer: &Installer, source: AgentSource, sender: &str) -> Result<(), InstallError> {
    installer.install_hooks(source, None, sender, &hooks(source))
}

fn backups(path: &Path) -> usize {
    let name = path.file_name().unwrap().to_str().unwrap();
    std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_str()
                .unwrap()
                .starts_with(&format!("{name}.agentwatch-backup"))
        })
        .count()
}

#[test]
fn installing_leaves_a_plugin_claude_code_would_load_and_reads_back_as_installed() {
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());

    install(&installer, AgentSource::Claude, &sender).unwrap();

    // The manifest is what makes the folder a plugin rather than a bare skill.
    assert!(
        home.join(r".claude\skills\agent-watch\.claude-plugin\plugin.json")
            .is_file()
    );
    assert_eq!(
        installer.hook_state(AgentSource::Claude, None, HookDelivery::Arrived),
        InstallationState::Installed
    );
}

#[test]
fn removing_takes_the_plugin_away_entirely() {
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());
    install(&installer, AgentSource::Claude, &sender).unwrap();

    installer.remove_hooks(AgentSource::Claude, None).unwrap();

    assert_eq!(
        installer.hook_state(AgentSource::Claude, None, HookDelivery::Arrived),
        InstallationState::Absent
    );
    assert!(
        !home.join(r".claude\skills\agent-watch").exists(),
        "an uninstall that leaves the folder leaves a plugin Claude Code still loads"
    );
}

/// Removal deletes a folder, so it has to be sure the folder is ours.
#[test]
fn a_folder_of_the_same_name_that_is_not_ours_is_left_alone() {
    let home = make_home();
    let theirs = home.join(r".claude\skills\agent-watch");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("SKILL.md"), "their own skill").unwrap();

    assert!(matches!(
        Installer::new(home.to_path_buf()).remove_hooks(AgentSource::Claude, None),
        Err(InstallError::NotOurs(_))
    ));
    assert!(theirs.join("SKILL.md").is_file());
}

/// Rust only: an install that stopped before its manifest, or a removal that stopped after it,
/// leaves folders with no file in them. Those are the app's to finish; a file makes them somebody's.
#[test]
fn a_plugin_folder_left_empty_halfway_is_installed_into_and_removed() {
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());
    let plugin = home.join(r".claude\skills\agent-watch");
    std::fs::create_dir_all(plugin.join("hooks")).unwrap();
    std::fs::create_dir_all(plugin.join(".claude-plugin")).unwrap();

    installer.remove_hooks(AgentSource::Claude, None).unwrap();
    assert!(!plugin.exists());

    std::fs::create_dir_all(plugin.join(".claude-plugin")).unwrap();
    install(&installer, AgentSource::Claude, &sender).unwrap();
    assert_eq!(
        installer.hook_state(AgentSource::Claude, None, HookDelivery::Arrived),
        InstallationState::Installed
    );
}

/// Rust only: a removal the disk stops on the hooks' file keeps the manifest, so the next one
/// goes through.
#[test]
fn a_removal_that_stopped_on_the_hooks_can_be_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());
    install(&installer, AgentSource::Claude, &sender).unwrap();
    let plugin = home.join(r".claude\skills\agent-watch");
    // Shared for reading and writing, not for deleting, as many editors open a file.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(plugin.join(r"hooks\hooks.json"))
        .unwrap();

    assert!(matches!(
        installer.remove_hooks(AgentSource::Claude, None),
        Err(InstallError::Disk(_, _))
    ));
    assert!(plugin.join(r".claude-plugin\plugin.json").is_file());
    drop(held);
    installer.remove_hooks(AgentSource::Claude, None).unwrap();
    assert!(!plugin.exists());
}

/// Codex keeps its hooks in a file of its own that may hold somebody else's too: a merge, and
/// the file is saved before each change.
#[test]
fn codex_hooks_are_installed_into_its_own_file_and_taken_back_out_of_it() {
    let home = make_home();
    let sender = make_sender(&home);
    let hooks_path = home.join(r".codex\hooks.json");
    std::fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
    std::fs::write(
        &hooks_path,
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"say bye"}]}]}}"#,
    )
    .unwrap();
    let installer = Installer::new(home.to_path_buf());

    install(&installer, AgentSource::Codex, &sender).unwrap();
    assert_eq!(
        installer.hook_state(AgentSource::Codex, None, HookDelivery::Arrived),
        InstallationState::Installed
    );

    installer.remove_hooks(AgentSource::Codex, None).unwrap();
    assert_eq!(
        installer.hook_state(AgentSource::Codex, None, HookDelivery::Arrived),
        InstallationState::Absent
    );
    assert!(
        std::fs::read_to_string(&hooks_path)
            .unwrap()
            .contains("say bye"),
        "somebody else's hook must survive both operations"
    );
    // Two changes, so two copies, the second within the same second as the first.
    assert_eq!(backups(&hooks_path), 2, "each change saves the file first");
}

#[test]
fn installing_into_a_folder_that_is_not_ours_is_refused() {
    let home = make_home();
    let sender = make_sender(&home);
    let theirs = home.join(r".claude\skills\agent-watch");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("SKILL.md"), "their own skill").unwrap();
    let installer = Installer::new(home.to_path_buf());

    assert!(matches!(
        install(&installer, AgentSource::Claude, &sender),
        Err(InstallError::NotOurs(_))
    ));
    assert_eq!(
        std::fs::read_to_string(theirs.join("SKILL.md")).unwrap(),
        "their own skill"
    );
    assert_eq!(
        installer.hook_state(AgentSource::Claude, None, HookDelivery::Arrived),
        InstallationState::Absent
    );
}

/// A merge into a file that could not be read is a replacement wearing a merge's name.
#[test]
fn an_unreadable_codex_hooks_file_stops_the_merge_instead_of_replacing_it() {
    let home = make_home();
    let sender = make_sender(&home);
    let hooks_path = home.join(r".codex\hooks.json");
    std::fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
    let theirs = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"say bye"#;
    std::fs::write(&hooks_path, theirs).unwrap();
    let installer = Installer::new(home.to_path_buf());

    assert!(matches!(
        install(&installer, AgentSource::Codex, &sender),
        Err(InstallError::Unreadable(_))
    ));
    assert_eq!(std::fs::read_to_string(&hooks_path).unwrap(), theirs);
}

#[test]
fn installing_codex_hooks_refuses_unexpected_json_shapes() {
    let home = make_home();
    let sender = make_sender(&home);
    let hooks_path = home.join(r".codex\hooks.json");
    std::fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
    let installer = Installer::new(home.to_path_buf());
    for json in ["[]", r#"{"hooks":[]}"#, r#"{"hooks":{"Stop":{}}}"#] {
        std::fs::write(&hooks_path, json).unwrap();
        assert_eq!(
            installer.hook_state(AgentSource::Codex, None, HookDelivery::Unknown),
            InstallationState::Unreadable
        );
        assert!(install(&installer, AgentSource::Codex, &sender).is_err());
        assert_eq!(std::fs::read_to_string(&hooks_path).unwrap(), json);
    }
}

/// A configuration the app cannot read is not an absent one: installing over it would be a
/// promise to repair something whose contents are unknown.
#[test]
fn a_configuration_that_cannot_be_read_is_reported_as_such_rather_than_as_absent() {
    let home = make_home();
    for path in [
        home.join(r".claude\settings.json"),
        home.join(r".codex\hooks.json"),
        home.join(r".claude\skills\agent-watch\hooks\hooks.json"),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
    }
    let installer = Installer::new(home.to_path_buf());

    assert_eq!(
        installer.hook_state(AgentSource::Claude, None, HookDelivery::Arrived),
        InstallationState::Unreadable
    );
    assert_eq!(
        installer.hook_state(AgentSource::Codex, None, HookDelivery::Arrived),
        InstallationState::Unreadable
    );
    assert!(!InstallationState::Unreadable.wants_installing());
}

/// An agent started with its variable reads hooks from that folder only, so that is where they
/// go, and the default folder is left as it was.
#[test]
fn hooks_go_into_the_folder_they_are_installed_in_and_nowhere_else() {
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());
    let codex_work = home.join(".codex-work");
    let claude_work = home.join(".claude-work");

    for (source, folder) in [
        (AgentSource::Codex, &codex_work),
        (AgentSource::Claude, &claude_work),
    ] {
        installer
            .install_hooks(source, Some(folder), &sender, &hooks(source))
            .unwrap();
        assert_eq!(
            installer.hook_state(source, Some(folder), HookDelivery::Arrived),
            InstallationState::Installed
        );
        assert_eq!(
            installer.hook_state(source, None, HookDelivery::Arrived),
            InstallationState::Absent,
            "{source:?}'s default folder"
        );
    }
    assert_eq!(
        installer.hooks_path(AgentSource::Codex, Some(&codex_work)),
        codex_work.join("hooks.json")
    );
    assert_eq!(
        installer.hooks_path(AgentSource::Claude, Some(&claude_work)),
        claude_work.join(r"skills\agent-watch\hooks\hooks.json")
    );
    assert!(!home.join(".codex").exists());
    assert!(!home.join(".claude").exists());

    installer
        .remove_hooks(AgentSource::Claude, Some(&claude_work))
        .unwrap();
    assert_eq!(
        installer.hook_state(
            AgentSource::Claude,
            Some(&claude_work),
            HookDelivery::Arrived
        ),
        InstallationState::Absent
    );
}

// MARK: - Windows only

/// Claude Code on Windows runs a hook as a program with its words apart, Codex in PowerShell:
/// each file holds its agent's form, and nothing but the written file is left beside it.
#[test]
fn each_agent_gets_the_command_its_windows_runs() {
    let home = make_home();
    let sender = make_sender(&home);
    let installer = Installer::new(home.clone());
    install(&installer, AgentSource::Claude, &sender).unwrap();
    install(&installer, AgentSource::Codex, &sender).unwrap();

    let claude: serde_json::Value = serde_json::from_slice(
        &std::fs::read(installer.hooks_path(AgentSource::Claude, None)).unwrap(),
    )
    .unwrap();
    let entry = &claude["hooks"]["Stop"][0]["hooks"][0];
    assert_eq!(entry["command"], sender.as_str());
    assert_eq!(
        entry["args"],
        serde_json::json!(["--source", "claude", "--event", "Stop"])
    );

    let codex = std::fs::read_to_string(installer.hooks_path(AgentSource::Codex, None)).unwrap();
    let quoted = sender.replace('\'', "''").replace('’', "’’");
    assert!(
        codex.contains(&format!("& '{quoted}' --source codex --event Stop").replace('\\', "\\\\")),
        "{codex}"
    );

    // A new file is not somebody else's, so no copy; and no temporary file is left behind.
    let codex_folder: Vec<_> = std::fs::read_dir(home.join(".codex"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(codex_folder, ["hooks.json"]);
}
