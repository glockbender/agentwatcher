//! Press through the app's window in a disposable macOS guest, with the agents' own programs from
//! this Mac's desktop apps beside it: connecting the agents, trust in Codex, the program to start,
//! an update of a desktop app while Agent Watch runs, the tabs, Quit in the Dock and starting at
//! login.
//!
//! Free: a stand-in on the guest's own address answers for the model, and nobody signs in.
mod guest;
use crate::machine::*;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// A folder as one file: the folder a guest shares breaks the links inside a bundle.
fn pack(folder: &Path, archive: &Path) -> R {
    let parent = folder.parent().ok_or("A folder to pack has no parent")?;
    let name = folder.file_name().ok_or("A folder to pack has no name")?;
    checked(
        Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-cf")
            .arg(archive)
            .arg("-C")
            .arg(parent)
            .arg(name),
    )
}

/// `2.1.354` as numbers, so that `2.1.9` stands before `2.1.10`.
fn numbers(version: &str) -> Vec<u64> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// The program in one version's folder, where a download that has just begun has none yet.
fn claude_program(version: &Path) -> Option<PathBuf> {
    fs::read_dir(version)
        .ok()?
        .flatten()
        .map(|build| build.path().join("claude.app/Contents/MacOS/claude"))
        .find(|program| program.is_file())
}

/// The two newest versions of Claude Code that Claude Desktop keeps, the older one first.
fn claude_versions(folder: &Path) -> R<[String; 2]> {
    let mut found: Vec<String> = fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(|c: char| c.is_ascii_digit()))
        .filter(|name| claude_program(&folder.join(name)).is_some())
        .collect();
    found.sort_by_key(|name| numbers(name));
    let newest = found.split_off(found.len().saturating_sub(2));
    newest.try_into().map_err(|_| {
        format!(
            "The update of Claude Code needs two versions of it in {}. Claude Desktop keeps the \
             one before beside the new one; name another such folder in AGENT_WATCH_TEST_CLAUDE.",
            folder.display()
        )
    })
}

fn stand_in(share: &Path) -> R {
    let target = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".build/devtool"));
    checked(
        cmd("rustup", &["run", "1.98.1", "cargo", "build", "--locked"])
            .args(["--manifest-path", "native/git-protection-e2e/Cargo.toml"])
            .arg("--target-dir")
            .arg(&target),
    )?;
    io(fs::copy(
        target.join("debug/agent-watch-git-e2e"),
        share.join("model"),
    ))?;
    Ok(())
}

pub(super) fn host(args: &[String]) -> R {
    if !args.is_empty() {
        return Err("Usage: e2e-desktop".into());
    }
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is missing")?);
    let named = |key: &str, usual: PathBuf| env::var_os(key).map_or(usual, PathBuf::from);
    let codex = named(
        "AGENT_WATCH_TEST_CODEX",
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli".into(),
    );
    if !codex.join("bin/codex").is_file() {
        return Err(format!(
            "No Codex package in {}. Install the ChatGPT app, or name another package in \
             AGENT_WATCH_TEST_CODEX.",
            codex.display()
        ));
    }
    let claude = named(
        "AGENT_WATCH_TEST_CLAUDE",
        home.join("Library/Application Support/Claude/claude-code"),
    );
    let [old, new] = claude_versions(&claude)?;
    let run = Run::new("agent-watch-desktop-test")?;
    let share = &run.share;
    let check = || {
        stand_in(share)?;
        let app = run.bundle("AGENT_WATCH_TEST_BUNDLE")?;
        pack(&app, &share.join("app.tar"))?;
        pack(&codex, &share.join("codex.tar"))?;
        for version in [&old, &new] {
            pack(
                &claude.join(version),
                &share.join(format!("claude-{version}.tar")),
            )?;
        }
        run.in_machine(
            "aw-desktop",
            &["desktop-guest", &old, &new],
            Some(&["desktop-guest", "after-restart"]),
            Duration::from_secs(3600),
        )
    };
    let result = check();
    // A gigabyte of copies, made here and of no use to anybody who reads a failure.
    for entry in fs::read_dir(share).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|kind| kind == "tar") {
            let _ = fs::remove_file(entry.path());
        }
    }
    result?;
    run.passed()
}

pub(super) fn run_guest(args: &[String]) -> R {
    guest::run(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_newest_versions_are_taken_by_number() {
        let folder = env::temp_dir().join(format!("aw-versions-{}", std::process::id()));
        for name in ["2.1.9", "2.1.10", "2.0.99", ".staging"] {
            let program = folder.join(name).join("build/claude.app/Contents/MacOS");
            fs::create_dir_all(&program).unwrap();
            fs::write(program.join("claude"), "").unwrap();
        }
        fs::create_dir_all(folder.join("2.1.11/build")).unwrap();
        let found = claude_versions(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found.unwrap(), ["2.1.9", "2.1.10"]);
        fs::create_dir_all(folder.join("2.1.11/build")).unwrap();
        let none = claude_versions(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert!(none.unwrap_err().contains("AGENT_WATCH_TEST_CLAUDE"));
    }
}
