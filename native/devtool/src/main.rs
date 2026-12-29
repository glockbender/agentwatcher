mod ci;
#[cfg(unix)]
mod desktop;
mod documents;
mod gates;
#[cfg(unix)]
mod git_tests;
mod hooks;
#[cfg(unix)]
mod machine;
#[cfg(unix)]
mod media;
mod notes;
#[cfg(unix)]
mod packaging;
mod sentences;
#[cfg(unix)]
mod update;

use std::{env, path::Path, process::ExitCode};

const USAGE: &str = "\
Usage: scripts/devtool COMMAND [arguments]

Build and run        core-ffi, build-app [debug|release] [output.app], dev [--git]
Release              release, release-notes VERSION, probe-release [TAG], sparkle-tools
Release files        changelog check|section VERSION [FILE], appcast VERSION URL SIGNATURE [FILE]
Repository checks    check-docs, check-troubleshooting, measurements [--check], pre-commit, pre-push
Repository setup     setup
Writing              measure-sentences FILE.md
Client tests         git-e2e --help, test-cli-close, test-git-upgrade
Update tests         e2e-update [--from TAG [--as OLDER_VERSION]]
Window tests         e2e-desktop
README recordings    media --help
CI checks            ci app-version TAG, ci app-signing, ci draft TAG";

/// The commands that drive macOS, a virtual machine or a Unix process. Their modules are built
/// on Unix alone, so that the rest — the document checks and the sentence counter — builds
/// wherever the repository is edited.
#[cfg(not(unix))]
const UNIX_ONLY: [&str; 15] = [
    "update-guest",
    "desktop-guest",
    "e2e-desktop",
    "core-ffi",
    "media",
    "build-app",
    "dev",
    "release",
    "release-certificate",
    "probe-release",
    "sparkle-tools",
    "git-e2e",
    "test-cli-close",
    "test-git-upgrade",
    "e2e-update",
];

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    if command == "--help" || command == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    #[cfg(not(unix))]
    if UNIX_ONLY.contains(&command.as_str()) {
        return Err(format!("{command} needs a Unix system"));
    }
    #[cfg(unix)]
    if command == "update-guest" {
        return update::run_guest(rest);
    }
    #[cfg(unix)]
    if command == "desktop-guest" {
        return desktop::run_guest(rest);
    }
    // Git starts a hook at the top of the working tree being committed or pushed; the gate checks
    // that tree, not the checkout the tool was built from.
    if command == "pre-commit" || command == "pre-push" {
        return gates::run(command);
    }
    // The gates are installed for the repository the caller stands in, and a file is named from
    // there too.
    if command == "setup" {
        return hooks::run();
    }
    if command == "measure-sentences" {
        return sentences::run(rest);
    }
    if command == "media"
        && let Some(repo) = env::var_os("AW_MEDIA_REPO")
    {
        env::set_current_dir(repo).map_err(|e| format!("AW_MEDIA_REPO: {e}"))?;
    }
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let root = cwd
        .ancestors()
        .find(|p| p.join("native/devtool/Cargo.toml").is_file())
        .or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2))
        .ok_or("Cannot locate the Agent Watch checkout")?;
    env::set_current_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    match command.as_str() {
        #[cfg(unix)]
        "media" => media::run(rest),
        "ci" => ci::run(rest),
        "changelog" | "appcast" | "release-notes" => notes::run(command, rest),
        #[cfg(unix)]
        "core-ffi"
        | "build-app"
        | "dev"
        | "release"
        | "release-certificate"
        | "probe-release"
        | "sparkle-tools" => packaging::run(command, rest),
        #[cfg(unix)]
        "git-e2e" | "test-cli-close" | "test-git-upgrade" => git_tests::run(command, rest),
        "check-docs" | "check-troubleshooting" | "measurements" => documents::run(command, rest),
        #[cfg(unix)]
        "e2e-update" => update::host(rest),
        #[cfg(unix)]
        "e2e-desktop" => desktop::host(rest),
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
