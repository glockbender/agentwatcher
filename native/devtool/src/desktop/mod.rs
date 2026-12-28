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

/// A version of Claude Code and the folder that holds its `claude.app`.
type Version = (String, PathBuf);

/// The versions Claude Desktop keeps, each in `<version>/<hash>/claude.app`.
fn desktop_versions(folder: &Path) -> Vec<Version> {
    named_folders(folder)
        .filter_map(|(name, path)| {
            let build = claude_program(&path)?.ancestors().nth(4)?.to_owned();
            Some((name, build))
        })
        .collect()
}

/// The versions Claude Code in the terminal keeps, each in `<version>@<hashes>/claude.app`: the same
/// bundle as the one of Claude Desktop.
fn terminal_versions(folder: &Path) -> Vec<Version> {
    named_folders(folder)
        .filter(|(_, path)| path.join("claude.app/Contents/MacOS/claude").is_file())
        .filter_map(|(name, path)| Some((name.split_once('@')?.0.to_owned(), path)))
        .collect()
}

/// The folders named after a version. A folder that is not there has none.
fn named_folders(folder: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(name, _)| name.starts_with(|c: char| c.is_ascii_digit()))
}

/// The two newest versions of Claude Code, the older one first. Claude Desktop clears away the one
/// before, so the terminal's copies are looked at too.
fn claude_versions(desktop: &Path, terminal: Option<&Path>) -> R<[Version; 2]> {
    let mut found = desktop_versions(desktop);
    for version in terminal.map(terminal_versions).unwrap_or_default() {
        if !found.iter().any(|(name, _)| *name == version.0) {
            found.push(version);
        }
    }
    found.sort_by_key(|(name, _)| numbers(name));
    let newest = found.split_off(found.len().saturating_sub(2));
    newest.try_into().map_err(|_| {
        format!(
            "The update of Claude Code needs two versions of it in {}{}. Name another folder like \
             the first one in AGENT_WATCH_TEST_CLAUDE.",
            desktop.display(),
            terminal.map_or(String::new(), |t| format!(" and {}", t.display())),
        )
    })
}

/// Packs a version as Claude Desktop keeps it, `<version>/<build>/claude.app`, wherever it lies.
fn pack_version((name, build): &Version, stage: &Path, archive: &Path) -> R {
    let folder = stage.join(name);
    mkdir(&folder)?;
    io(std::os::unix::fs::symlink(build, folder.join("build")))?;
    checked(
        Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            // The link itself is followed, those inside the bundle stay links.
            .args(["-cHf", at(archive)?, "-C", at(stage)?])
            .arg(format!("{name}/build")),
    )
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
    // A folder named by hand is the only one looked at.
    let [old, new] = match env::var_os("AGENT_WATCH_TEST_CLAUDE") {
        // Links are made to what is in it, so its path has to hold from anywhere.
        Some(folder) => claude_versions(&io(std::path::absolute(folder))?, None)?,
        None => claude_versions(
            &home.join("Library/Application Support/Claude/claude-code"),
            Some(&home.join(".local/share/claude/versions/bundles")),
        )?,
    };
    eprintln!("Claude Code: {}, then {}", old.1.display(), new.1.display());
    let run = Run::new("agent-watch-desktop-test")?;
    let share = &run.share;
    let check = || {
        stand_in(share)?;
        let app = run.bundle("AGENT_WATCH_TEST_BUNDLE")?;
        pack(&app, &share.join("app.tar"))?;
        pack(&codex, &share.join("codex.tar"))?;
        for version in [&old, &new] {
            pack_version(
                version,
                &run.work.join("claude"),
                &share.join(format!("claude-{}.tar", version.0)),
            )?;
        }
        run.in_machine(
            "aw-desktop",
            &["desktop-guest", &old.0, &new.0],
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

    fn program(build: &Path) {
        let folder = build.join("claude.app/Contents/MacOS");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("claude"), "").unwrap();
    }

    #[test]
    fn the_two_newest_versions_are_taken_by_number() {
        let folder = env::temp_dir().join(format!("aw-versions-{}", std::process::id()));
        for name in ["2.1.9", "2.1.10", "2.0.99", ".staging"] {
            program(&folder.join(name).join("build"));
        }
        fs::create_dir_all(folder.join("2.1.11/build")).unwrap();
        let found = claude_versions(&folder, None);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            found.unwrap(),
            ["2.1.9", "2.1.10"].map(|v| (v.to_owned(), folder.join(v).join("build")))
        );
        fs::create_dir_all(folder.join("2.1.11/build")).unwrap();
        let none = claude_versions(&folder, None);
        fs::remove_dir_all(&folder).unwrap();
        assert!(none.unwrap_err().contains("AGENT_WATCH_TEST_CLAUDE"));
    }

    #[test]
    fn a_version_claude_desktop_no_longer_keeps_comes_from_the_terminal() {
        let root = env::temp_dir().join(format!("aw-terminal-{}", std::process::id()));
        let (desktop, terminal) = (root.join("desktop"), root.join("terminal"));
        program(&desktop.join("2.1.10/one"));
        program(&terminal.join("2.1.8@aa.bb"));
        program(&terminal.join("2.1.9@cc.dd"));
        program(&terminal.join("2.1.10@one.ee"));
        std::os::unix::fs::symlink("claude", {
            terminal.join("2.1.9@cc.dd/claude.app/Contents/MacOS/link")
        })
        .unwrap();
        let found = claude_versions(&desktop, Some(&terminal)).unwrap();
        assert_eq!(found[0].1, terminal.join("2.1.9@cc.dd"));
        assert_eq!(found[1].1, desktop.join("2.1.10/one"));

        // In the machine it lies as Claude Desktop would have left it.
        let (archive, machine) = (root.join("claude.tar"), root.join("machine"));
        pack_version(&found[0], &root.join("stage"), &archive).unwrap();
        fs::create_dir_all(&machine).unwrap();
        checked(
            Command::new("tar")
                .arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(&machine),
        )
        .unwrap();
        // The machine has none of this Mac's folders for a link to lead to.
        fs::remove_dir_all(&terminal).unwrap();
        let unpacked = claude_program(&machine.join("2.1.9")).unwrap();
        let link = fs::read_link(unpacked.with_file_name("link"));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(link.unwrap(), Path::new("claude"));
    }
}
