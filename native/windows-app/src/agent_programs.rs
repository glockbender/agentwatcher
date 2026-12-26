//! Where an agent's programs are installed, the Windows twin of Swift's `AgentInstallationLookup`:
//! the Tooling page and its guide say "Installed on this PC" under the agent's name, with the
//! path, or that it was not found in the common places — and that it can be connected anyway,
//! since the hooks are files the agent reads wherever it was installed from.
//!
//! Two kinds are found: the program the agent's desktop app brought, which is on no search path,
//! and those of the search path and of the folders where installers and Node version managers put
//! an agent under the home folder: the native installer (`.local\bin`), npm's global folder in the
//! roaming profile (`npm`), Claude's older local install, Volta and Bun. Such a program is a file
//! named for the agent with one of the endings Windows starts from a command line — `.exe`
//! first, then npm's `.cmd`.
//!
//! Which of them is started is the core's rule (`agent_program`, ADR-0074).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_watch_core::AgentSource;
use agent_watch_core::agent_program::{AgentPrograms, DesktopProgram, ProgramPath};

use crate::disk_usage::plain_canonical;

/// The endings tried in each folder, in order: a native program before npm's shim.
const ENDINGS: [&str; 2] = ["exe", "cmd"];

/// The Codex desktop app's package. Measured on Codex Desktop 26.1218.6710.0.
const CODEX_PACKAGE: &str = "OpenAI.Codex_2p2nqsd0c76g0";

/// The folder of the account's package of a family, or none when it has no such package.
pub type PackageFolder = Box<dyn Fn(&str) -> Option<PathBuf>>;

/// Where to look, read from the account: the search path as `PATH` holds it, the home folder,
/// and the roaming profile (`%APPDATA%`), where npm's global folder is.
pub struct Places {
    pub search_path: std::ffi::OsString,
    pub home: Option<PathBuf>,
    pub roaming: Option<PathBuf>,
    /// The local profile (`%LOCALAPPDATA%`), where the desktop apps unpack their programs.
    pub local: Option<PathBuf>,
    pub package: PackageFolder,
}

impl Places {
    /// The places of the account this app runs in.
    pub fn of_this_account(home: Option<PathBuf>) -> Self {
        Self {
            search_path: std::env::var_os("PATH").unwrap_or_default(),
            home,
            roaming: std::env::var_os("APPDATA").map(PathBuf::from),
            local: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            package: Box::new(crate::system::package_folder),
        }
    }
}

/// The agent's programs on this PC and the one the app starts. `chosen` is what the settings hold.
pub fn choice(source: AgentSource, places: &Places, chosen: Option<&str>) -> AgentPrograms {
    let chosen = chosen.map(|stored| ProgramPath {
        path: stored.to_owned(),
        key: key(Path::new(stored)),
    });
    AgentPrograms::new(
        &desktop(source, places),
        &others(source, places),
        chosen.as_ref(),
    )
}

/// The program the app starts, or nothing.
pub fn find(source: AgentSource, places: &Places, chosen: Option<&str>) -> Option<PathBuf> {
    choice(source, places, chosen)
        .used
        .map(|program| PathBuf::from(program.path))
}

/// What two paths to one program share: the path with its links resolved, in one letter case. A
/// program that is not there keeps the path it was named by.
fn key(path: &Path) -> String {
    plain_canonical(path)
        .unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .to_lowercase()
}

/// The programs the agent's desktop app brought, its older versions included. None when the app
/// itself is gone: it leaves them behind, and nothing updates them then.
fn desktop(source: AgentSource, places: &Places) -> Vec<DesktopProgram> {
    let Some(local) = &places.local else {
        return Vec::new();
    };
    match source {
        AgentSource::Claude => claude_desktop(local, &places.package),
        AgentSource::Codex => (places.package)(CODEX_PACKAGE)
            .map(|package| codex_desktop(local, &package))
            .unwrap_or_default(),
    }
}

/// `OpenAI\Codex\bin\<hash>\codex.exe`, copied out of the package by the app when it starts after
/// an update. The hash names no version, and the copy keeps the date of its build, which says
/// nothing of what is installed: a build made later may be an older one. So the copy of the
/// program the installed package holds is taken, known by the size and the date they share. Until
/// the app has made that copy, every one counts, and the core takes the one dated last. One of
/// the folders holds another program. Measured on Codex Desktop 26.1218.6710.0.
fn codex_desktop(local: &Path, package: &Path) -> Vec<DesktopProgram> {
    let mut copies: Vec<PathBuf> = folders_in(&local.join("OpenAI\\Codex\\bin"))
        .iter()
        .map(|folder| folder.join("codex.exe"))
        .collect();
    let installed = size_and_date(&package.join("app\\resources\\codex.exe"));
    let is_installed = |copy: &PathBuf| installed.is_some() && size_and_date(copy) == installed;
    if copies.iter().any(is_installed) {
        copies.retain(is_installed);
    }
    copies
        .iter()
        .filter_map(|copy| desktop_program(copy, None))
        .collect()
}

fn size_and_date(file: &Path) -> Option<(u64, SystemTime)> {
    let about = std::fs::metadata(file).ok()?;
    Some((about.len(), about.modified().ok()?))
}

/// `Claude-Data\<package family>\claude-code\<version>\<hash>\claude.exe`, with a `.verified`
/// beside a program that has been downloaded whole. Measured on Claude.app 20.3155.1.0.
fn claude_desktop(local: &Path, package_of: &PackageFolder) -> Vec<DesktopProgram> {
    let mut found = Vec::new();
    for package in folders_in(&local.join("Claude-Data")) {
        let family = package.file_name().and_then(|name| name.to_str());
        if family.and_then(package_of).is_none() {
            continue;
        }
        for version in folders_in(&package.join("claude-code")) {
            let named = version.file_name().and_then(|name| name.to_str());
            let named = named.filter(|name| name.starts_with(|first: char| first.is_ascii_digit()));
            found.extend(
                folders_in(&version)
                    .iter()
                    .filter(|build| build.join(".verified").is_file())
                    .filter_map(|build| desktop_program(&build.join("claude.exe"), named)),
            );
        }
    }
    found
}

fn desktop_program(path: &Path, version: Option<&str>) -> Option<DesktopProgram> {
    let about = std::fs::metadata(path).ok()?;
    about.is_file().then_some(())?;
    Some(DesktopProgram {
        path: path.to_str()?.to_owned(),
        key: key(path),
        version: version.map(str::to_owned),
        modified: about
            .modified()
            .ok()
            .and_then(|written| written.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs_f64()),
    })
}

/// The folders of `folder`, but not one whose name starts with a dot: Codex fills
/// `.staging-<hash>-<letters>` and renames it once the copy is whole. Measured on Codex Desktop
/// 26.1218.6710.0.
fn folders_in(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// The programs installed for the command line, one for a folder, in the order they are looked up.
fn others(source: AgentSource, places: &Places) -> Vec<ProgramPath> {
    let name = match source {
        AgentSource::Claude => "claude",
        AgentSource::Codex => "codex",
    };
    folders(source, places)
        .into_iter()
        .filter_map(|folder| {
            let program = ENDINGS
                .iter()
                .map(|ending| folder.join(format!("{name}.{ending}")))
                .find(|candidate| candidate.is_file())?;
            Some(ProgramPath {
                path: program.to_str()?.to_owned(),
                key: key(&program),
            })
        })
        .collect()
}

fn folders(source: AgentSource, places: &Places) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::split_paths(&places.search_path)
        .filter(|folder| folder.is_absolute() && !holds_aliases(folder))
        .collect();
    if let Some(home) = &places.home {
        let mut under_home = vec![".local\\bin"];
        if source == AgentSource::Claude {
            under_home.push(".claude\\local");
        }
        under_home.extend([".volta\\bin", ".bun\\bin"]);
        folders.extend(under_home.into_iter().map(|folder| home.join(folder)));
    }
    if let Some(roaming) = &places.roaming {
        folders.push(roaming.join("npm"));
    }
    folders
}

/// Windows keeps the start aliases of packaged apps in a folder of the search path: a name there
/// opens a desktop app, not a program for the command line.
fn holds_aliases(folder: &Path) -> bool {
    folder
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("WindowsApps"))
}
