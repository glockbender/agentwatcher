//! Where an agent's program is installed, the Windows twin of Swift's `AgentInstallationLookup`:
//! the Tooling page and its guide say "Installed on this PC" under the agent's name, with the
//! path, or that it was not found in the common places — and that it can be connected anyway,
//! since the hooks are files the agent reads wherever it was installed from.
//!
//! The places are the search path, then where installers and Node version managers put an
//! agent under the home folder: the native installer (`.local\bin`), npm's global folder in the
//! roaming profile (`npm`), Claude's older local install, Volta and Bun. A program is a file
//! named for the agent with one of the endings Windows starts from a command line — `.exe`
//! first, then npm's `.cmd`.

use std::path::{Path, PathBuf};

use agent_watch_core::AgentSource;

/// The endings tried in each folder, in order: a native program before npm's shim.
const ENDINGS: [&str; 2] = ["exe", "cmd"];

/// Where to look, read from the account: the search path as `PATH` holds it, the home folder,
/// and the roaming profile (`%APPDATA%`), where npm's global folder is.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub search_path: std::ffi::OsString,
    pub home: Option<PathBuf>,
    pub roaming: Option<PathBuf>,
}

impl Places {
    /// The places of the account this app runs in.
    pub fn of_this_account(home: Option<PathBuf>) -> Self {
        Self {
            search_path: std::env::var_os("PATH").unwrap_or_default(),
            home,
            roaming: std::env::var_os("APPDATA").map(PathBuf::from),
        }
    }
}

/// The agent's program, the first found, or nothing.
pub fn find(source: AgentSource, places: &Places) -> Option<PathBuf> {
    let name = match source {
        AgentSource::Claude => "claude",
        AgentSource::Codex => "codex",
    };
    folders(source, places).into_iter().find_map(|folder| {
        ENDINGS
            .iter()
            .map(|ending| folder.join(format!("{name}.{ending}")))
            .find(|candidate| candidate.is_file())
    })
}

fn folders(source: AgentSource, places: &Places) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::split_paths(&places.search_path)
        .filter(|folder| folder.is_absolute())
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

/// The program's path as the page shows it.
pub fn shown(path: &Path) -> String {
    path.as_os_str()
        .to_str()
        .map_or_else(|| path.display().to_string(), str::to_owned)
}
