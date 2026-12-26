//! Where an agent's program is found, in folders of the test's own standing for the search path,
//! the home folder and the roaming profile.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use agent_watch_core::AgentSource;
use agent_watch_windows::agent_programs::{PackageFolder, Places, choice, find};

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
        package: Box::new(|_| Some(PathBuf::from("no package here"))),
    }
}

#[test]
fn the_search_path_comes_before_the_home_folder_and_a_program_before_npm_s_shim() {
    let root = scratch();
    put(&root.0.join("bin\\claude.cmd"));
    put(&root.0.join("bin\\claude.exe"));
    put(&root.0.join("home\\.local\\bin\\claude.exe"));
    assert_eq!(
        find(
            AgentSource::Claude,
            &places(&root.0, &["empty", "bin"]),
            None
        ),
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
        find(AgentSource::Claude, &places, None),
        Some(root.0.join("home\\.local\\bin\\claude.exe"))
    );
    assert_eq!(
        find(AgentSource::Codex, &places, None),
        Some(root.0.join("roaming\\npm\\codex.cmd"))
    );
}

#[test]
fn claude_s_older_local_install_is_claude_s_alone() {
    let root = scratch();
    put(&root.0.join("home\\.claude\\local\\claude.exe"));
    put(&root.0.join("home\\.claude\\local\\codex.exe"));
    let places = places(&root.0, &[]);
    assert!(find(AgentSource::Claude, &places, None).is_some());
    assert_eq!(find(AgentSource::Codex, &places, None), None);
}

/// Written an hour ago, so that a file put now is the later one.
fn put_earlier(path: &Path) {
    put(path);
    let hour = std::time::Duration::from_secs(3600);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - hour)
        .unwrap();
}

/// The desktop app keeps its older programs beside the newest, and a folder of other programs.
#[test]
fn the_codex_desktop_app_s_newest_program_comes_first() {
    let root = scratch();
    let bin = root.0.join("local\\OpenAI\\Codex\\bin");
    let (old, new) = (bin.join("f0ld\\codex.exe"), bin.join("0new\\codex.exe"));
    put(&new);
    put_earlier(&old);
    std::fs::create_dir_all(bin.join("zz-empty")).unwrap();
    put(&root.0.join("roaming\\npm\\codex.cmd"));
    let mut places = places(&root.0, &[]);
    assert_eq!(find(AgentSource::Codex, &places, None), Some(new));
    assert_eq!(find(AgentSource::Claude, &places, None), None);

    places.package = no_package("OpenAI.Codex_2p2nqsd0c76g0");
    assert_eq!(
        find(AgentSource::Codex, &places, None),
        Some(root.0.join("roaming\\npm\\codex.cmd")),
        "the app is gone, and what it left is not updated"
    );
}

/// Every package but this one.
fn no_package(gone: &'static str) -> PackageFolder {
    Box::new(move |family| (family != gone).then(PathBuf::new))
}

/// An update of the Codex app while Agent Watch runs, step by step: the new program is copied
/// under a passing name, then takes its own. The build it brings is dated before the old one, as
/// after a return to an earlier build.
#[test]
fn an_updated_codex_desktop_app_is_followed_by_the_program_its_package_holds() {
    let root = scratch();
    let bin = root.0.join("local\\OpenAI\\Codex\\bin");
    let old = bin.join("0ld\\codex.exe");
    let package = root.0.join("package");
    let packaged = package.join("app\\resources\\codex.exe");
    let mut places = places(&root.0, &[]);
    places.package = Box::new(move |_| Some(package.clone()));
    let used = || find(AgentSource::Codex, &places, Some("desktop"));

    put(&old);
    std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
    std::fs::copy(&old, &packaged).unwrap();
    assert_eq!(used(), Some(old.clone()));

    put_earlier(&packaged);
    assert_eq!(used(), Some(old.clone()), "the app has not started yet");

    let staging = bin.join(".staging-0new-aBcDeF");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::copy(&packaged, staging.join("codex.exe")).unwrap();
    assert_eq!(used(), Some(old.clone()), "the copy may not be whole");

    std::fs::rename(&staging, bin.join("0new")).unwrap();
    let new = Some(bin.join("0new\\codex.exe"));
    assert_eq!(
        used(),
        new,
        "the old one is still there, with the later date"
    );
    std::fs::remove_dir_all(bin.join("0ld")).unwrap();
    assert_eq!(used(), new);
}

#[test]
fn the_claude_desktop_app_s_highest_whole_version_comes_first() {
    let root = scratch();
    let versions = root
        .0
        .join("local\\Claude-Data\\Claude_family\\claude-code");
    let whole = |version: &str| {
        put(&versions.join(version).join("hash\\.verified"));
        versions.join(version).join("hash\\claude.exe")
    };
    let latest = whole("2.1.100");
    put_earlier(&latest);
    put(&whole("2.1.99"));
    put(&versions.join("2.1.101\\hash\\claude.exe"));
    put(&root.0.join("bin\\claude.exe"));
    let mut places = places(&root.0, &["bin"]);
    assert_eq!(find(AgentSource::Claude, &places, None), Some(latest));
    let titles: Vec<String> = choice(AgentSource::Claude, &places, None)
        .options()
        .into_iter()
        .map(|option| option.title)
        .collect();
    assert_eq!(
        titles,
        [
            "Desktop app \u{b7} 2.1.100".to_owned(),
            root.0.join("bin\\claude.exe").to_str().unwrap().to_owned()
        ]
    );

    places.package = no_package("Claude_family");
    assert_eq!(
        find(AgentSource::Claude, &places, None),
        Some(root.0.join("bin\\claude.exe"))
    );
}

/// A choice is told by the file it leads to, in any letter case, and one that is not there is
/// named while the first program stands in for it.
#[test]
fn the_chosen_program_is_started_and_a_lost_one_is_named() {
    let root = scratch();
    put(&root.0.join("one\\claude.exe"));
    put(&root.0.join("two\\claude.exe"));
    let places = places(&root.0, &["one", "two"]);
    let two = root.0.join("two\\claude.exe");
    let chosen = two.to_str().unwrap().to_uppercase();
    assert_eq!(
        find(AgentSource::Claude, &places, Some(&chosen)),
        Some(two.clone())
    );
    std::fs::remove_file(&two).unwrap();
    let programs = choice(AgentSource::Claude, &places, Some(&chosen));
    assert_eq!(programs.missing.as_deref(), Some(chosen.as_str()));
    assert_eq!(programs.options().len(), 2);
    assert_eq!(
        find(AgentSource::Claude, &places, Some(&chosen)),
        Some(root.0.join("one\\claude.exe"))
    );
}

/// `WindowsApps` on the search path holds aliases that open the desktop apps.
#[test]
fn a_start_alias_of_a_desktop_app_is_not_a_program() {
    let root = scratch();
    put(&root.0.join("WindowsApps\\claude.exe"));
    assert_eq!(
        find(
            AgentSource::Claude,
            &places(&root.0, &["WindowsApps"]),
            None
        ),
        None
    );
}

#[test]
fn a_folder_or_another_ending_by_the_name_is_not_a_program() {
    let root = scratch();
    std::fs::create_dir_all(root.0.join("bin\\codex.exe")).unwrap();
    put(&root.0.join("bin\\codex.ps1"));
    put(&root.0.join("bin\\codex"));
    assert_eq!(
        find(AgentSource::Codex, &places(&root.0, &["bin"]), None),
        None
    );
}
