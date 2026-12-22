//! Where an agent's program is found, in folders of the test's own standing for the search path,
//! the home folder and the roaming profile.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use agent_watch_core::AgentSource;
use agent_watch_windows::agent_programs::{Places, find};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of the test's own, removed with it unless the test failed.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn scratch() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchAgentProgramsTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Scratch(root)
}

fn put(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"").unwrap();
}

fn places(root: &Path, search: &[&str]) -> Places {
    Places {
        search_path: std::env::join_paths(search.iter().map(|folder| root.join(folder))).unwrap(),
        home: Some(root.join("home")),
        roaming: Some(root.join("roaming")),
        local: Some(root.join("local")),
    }
}

#[test]
fn the_search_path_comes_first_and_a_program_before_npm_s_shim() {
    let root = scratch();
    put(&root.0.join("bin\\claude.cmd"));
    put(&root.0.join("bin\\claude.exe"));
    put(&root.0.join("home\\.local\\bin\\claude.exe"));
    assert_eq!(
        find(AgentSource::Claude, &places(&root.0, &["empty", "bin"])),
        Some(root.0.join("bin\\claude.exe"))
    );
}

#[test]
fn the_native_installer_and_npm_are_found_without_the_search_path() {
    let root = scratch();
    put(&root.0.join("home\\.local\\bin\\claude.exe"));
    put(&root.0.join("roaming\\npm\\codex.cmd"));
    let places = places(&root.0, &[]);
    assert_eq!(
        find(AgentSource::Claude, &places),
        Some(root.0.join("home\\.local\\bin\\claude.exe"))
    );
    assert_eq!(
        find(AgentSource::Codex, &places),
        Some(root.0.join("roaming\\npm\\codex.cmd"))
    );
}

#[test]
fn claude_s_older_local_install_is_claude_s_alone() {
    let root = scratch();
    put(&root.0.join("home\\.claude\\local\\claude.exe"));
    put(&root.0.join("home\\.claude\\local\\codex.exe"));
    let places = places(&root.0, &[]);
    assert!(find(AgentSource::Claude, &places).is_some());
    assert_eq!(find(AgentSource::Codex, &places), None);
}

/// The desktop app keeps its older programs beside the newest, and one it is still unpacking.
#[test]
fn the_codex_desktop_app_s_newest_program_comes_last() {
    let root = scratch();
    let bin = root.0.join("local\\OpenAI\\Codex\\bin");
    let (old, new) = (bin.join("f0ld\\codex.exe"), bin.join("0new\\codex.exe"));
    put(&new);
    put(&old);
    std::fs::create_dir_all(bin.join("zz-empty")).unwrap();
    let hour = std::time::Duration::from_secs(3600);
    let file = std::fs::File::options().write(true).open(&old).unwrap();
    file.set_modified(std::time::SystemTime::now() - hour)
        .unwrap();
    let places = places(&root.0, &[]);
    assert_eq!(find(AgentSource::Codex, &places), Some(new));
    assert_eq!(find(AgentSource::Claude, &places), None);

    put(&root.0.join("roaming\\npm\\codex.cmd"));
    assert_eq!(
        find(AgentSource::Codex, &places),
        Some(root.0.join("roaming\\npm\\codex.cmd"))
    );
}

#[test]
fn a_folder_or_another_ending_by_the_name_is_not_a_program() {
    let root = scratch();
    std::fs::create_dir_all(root.0.join("bin\\codex.exe")).unwrap();
    put(&root.0.join("bin\\codex.ps1"));
    put(&root.0.join("bin\\codex"));
    assert_eq!(find(AgentSource::Codex, &places(&root.0, &["bin"])), None);
}
