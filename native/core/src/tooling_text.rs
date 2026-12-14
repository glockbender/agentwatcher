//! Every word the Tooling page says about agents' hooks, the guide's words, and the one
//! sentence the empty widget may say about them.
//!
//! The IDE half of the page has words of its own; they are step 5.6's, with the rest of the
//! IDE.

use crate::agent_folders::variable_name;
use crate::agent_install::InstallationState;
use crate::settings_pages::IconHome;
use crate::wire::AgentSource;

/// How far Agent Watch got into one agent's hooks, in one line.
///
/// Only the states that ask something of a person carry a mark — ! for a problem, ◑ for
/// waiting on the agent — so that a mark on this page always means "look here"; the words stay
/// beside it, since a shape alone is not an answer (ADR-0003).
pub fn hook_state_text(state: &InstallationState) -> String {
    match state {
        InstallationState::Absent => "Not installed".to_owned(),
        InstallationState::Installed => "Installed · events are arriving".to_owned(),
        InstallationState::Unheard => "◑ Installed · nothing has arrived yet".to_owned(),
        InstallationState::Incomplete { missing } => {
            format!("! Hooks missing: {}", missing.join(", "))
        }
        InstallationState::Stale { sender_paths } => format!(
            "! Points to a program that is gone: {}",
            sender_paths.join(", ")
        ),
        InstallationState::Unreadable => "! The file exists but cannot be read".to_owned(),
    }
}

/// What is left for the person to do, when anything is.
///
/// Both cases are facts about somebody else's product rather than about this app, and both look
/// exactly like a broken installation to the person who does not know them. `folder` is a folder
/// a person listed, or `None` for the agent's default one: only an agent started with that folder
/// reads these hooks, so the step says how to start it.
pub fn hook_next_step(
    state: &InstallationState,
    source: AgentSource,
    path: &str,
    folder: Option<&str>,
) -> Option<String> {
    match state {
        InstallationState::Unheard => Some(match (source, folder) {
            (AgentSource::Claude, None) => "Claude Code loads a plugin once per session. Run \
                                            /reload-plugins, or start a new session."
                .to_owned(),
            (AgentSource::Claude, Some(folder)) => format!(
                "Claude Code loads a plugin once per session. Start a new session with \
                 {}={folder}, or run /reload-plugins in one.",
                variable_name(AgentSource::Claude)
            ),
            (AgentSource::Codex, None) => "Open Codex and accept its prompt to trust these \
                                           hooks. Until then they do not run."
                .to_owned(),
            // Codex keeps its trust in each folder separately, so approving the default
            // folder's hooks says nothing about these.
            (AgentSource::Codex, Some(folder)) => format!(
                "Start Codex with {}={folder} and accept its prompt to trust these hooks. Until \
                 then they do not run.",
                variable_name(AgentSource::Codex)
            ),
        }),
        // The one state where the app offers nothing: its only repair is a write, and this is
        // where writing over contents nobody can state is what must not happen.
        InstallationState::Unreadable => Some(format!(
            "Agent Watch does not change a file it cannot read. Fix or move {path}, then open \
             this page again."
        )),
        InstallationState::Absent
        | InstallationState::Installed
        | InstallationState::Incomplete { .. }
        | InstallationState::Stale { .. } => None,
    }
}

/// The row of a folder a person listed, named by the folder: every agent's rows say `Hooks`,
/// and the folder is what tells two of them apart.
///
/// `home` is the account's home folder, which the Swift app reads from the system and this
/// crate is handed: a folder inside it is written from `~`.
pub fn folder_hooks_title(folder: &str, home: Option<&str>) -> String {
    format!("Hooks in {}", abbreviating_with_tilde(folder, home))
}

/// `folder` with the home folder written as `~`, when it is the home folder or inside it.
///
/// A folder whose name only starts like the home folder's — `/Users/someone-else` beside
/// `/Users/someone` — is kept whole, as Foundation keeps it (`testFoldersInsideTheHomeAreTitledAlike`
/// of `ToolingRulesFixtureTests`). Foundation also folds a doubled slash, which this keeps: a folder
/// typed into the settings by hand as `~//work` is titled so here, as
/// `testAListedFolderReachesTheRuleAsURLPathGivesIt` pins.
fn abbreviating_with_tilde(folder: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|home| !home.is_empty()) else {
        return folder.to_owned();
    };
    match folder.strip_prefix(home) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_owned(),
    }
}

pub const MISSING_FOLDER_TEXT: &str =
    "The folder is not there. Check the path, or forget the folder.";
pub const FORGET_FOLDER_TITLE: &str = "Forget Folder";
pub const FORGET_FOLDER_HINT: &str =
    "Takes Agent Watch's hooks out of this folder too, then takes it off the list.";
pub const OTHER_FOLDERS_TITLE: &str = "Other folders";
pub const ADD_FOLDER_TITLE: &str = "Add Folder…";

/// Why an agent can need more than one row of hooks. The variable is named because that is
/// what a person typed into their shell, and the folder is where its hooks then have to be.
pub fn other_folders_text(source: AgentSource) -> String {
    format!(
        "{} started with {}=<folder> reads hooks from that folder only. Add the folder to \
         install them there too.",
        source.shown_name(),
        variable_name(source)
    )
}

/// The one press a hook row offers, if it offers one.
///
/// Installing over a broken installation repairs it — our entries are replaced, not repeated —
/// so the word changes with the problem: "Install" over an installation that is already there
/// reads as a mistake.
pub const fn hook_action_title(state: &InstallationState) -> Option<&'static str> {
    match state {
        InstallationState::Absent => Some("Install"),
        InstallationState::Installed | InstallationState::Unheard => Some("Remove"),
        InstallationState::Incomplete { .. } => Some("Repair"),
        InstallationState::Stale { .. } => Some("Point at this build"),
        InstallationState::Unreadable => None,
    }
}

/// What the widget says when nothing can report to it, and nothing otherwise.
///
/// The only thing Agent Watch asks for is one integration. With one, it says nothing about the
/// others ever: running only Claude on a machine that also has Codex is a decision, not a
/// half-finished setup. `states` are every folder's of every agent.
pub fn complaint(states: &[InstallationState]) -> Option<&'static str> {
    let can_report = states.iter().any(|state| {
        matches!(
            state,
            InstallationState::Installed | InstallationState::Incomplete { .. }
        )
    });
    if can_report {
        return None;
    }
    // Ahead of the others because it is the one the app cannot fix: the rest end in a press,
    // this one ends in a person opening a file.
    if states.contains(&InstallationState::Unreadable) {
        return Some("A hook configuration file cannot be read. See Tooling.");
    }
    // Not a reminder but a fact: these entries exist and cannot run.
    if states
        .iter()
        .any(|state| matches!(state, InstallationState::Stale { .. }))
    {
        return Some("Reinstall from Tooling — Agent Watch moved.");
    }
    // The hooks are installed, so installing them is the one thing that cannot help.
    if states.contains(&InstallationState::Unheard) {
        return Some("Hooks are installed, but no event has arrived. See Tooling.");
    }
    // The action first, so that it survives a narrow widget that truncates the second line.
    Some("Install hooks from Tooling in Settings.")
}

/// What to say after this agent's hooks are installed: Claude Code and Codex each need a
/// different half-sentence, and both look like a failure without it.
pub fn hooks_installed_message(source: AgentSource, folder: Option<&str>) -> String {
    // A listed folder's hooks reach only an agent started with that folder, which is the one
    // thing a person who has just pressed Install may not have in mind.
    if let Some(folder) = folder {
        let start = format!("{}={folder}", variable_name(source));
        return match source {
            AgentSource::Claude => {
                format!("Claude hooks installed in {folder} — start a new session with {start}")
            }
            AgentSource::Codex => format!(
                "Codex hooks installed in {folder} — start Codex with {start} and approve them"
            ),
        };
    }
    match source {
        // A plugin Claude Code has already loaded does not pick up new hooks by itself.
        AgentSource::Claude => {
            "Claude hooks installed — run /reload-plugins or start a new session".to_owned()
        }
        // Codex skips a hook whose definition it has not been asked to trust.
        AgentSource::Codex => {
            "Codex hooks installed — approve them in Codex, or nothing will fire".to_owned()
        }
    }
}

/// Whether the agent's program was found, under its name in the guide and the overview. The
/// machine is named as the system names it: where the icon lives says which system that is.
pub const fn agent_installation_text(path: Option<&str>, home: IconHome) -> &'static str {
    match (path, home) {
        (None, _) => "○ Not found in common locations · you can still connect it",
        (Some(_), IconHome::MenuBar) => "✓ Installed on this Mac",
        (Some(_), IconHome::Tray) => "✓ Installed on this PC",
    }
}

/// How the guide says the widget is shown and hidden. The combination only while it works: a
/// guide that printed a dead one would promise what the menu, for the same reason, will not.
/// Without one, the menu that brings the widget back is the icon's, wherever the icon lives.
pub fn setup_widget_toggle_text(shortcut: Option<&str>, home: IconHome) -> String {
    match shortcut {
        None => format!(
            "Show Widget in the {} brings the widget back. A shortcut can be set in \
             Settings → General.",
            match home {
                IconHome::MenuBar => "menu bar",
                IconHome::Tray => "tray icon's menu",
            }
        ),
        Some(shortcut) => format!(
            "{shortcut} shows or hides the widget (you can change it in Settings → General)."
        ),
    }
}

/// Where one agent's connection stands, as the guide says it.
pub const fn setup_connection_text(state: &InstallationState) -> &'static str {
    match state {
        InstallationState::Installed => "✓ Connection installed",
        InstallationState::Unheard => "◑ Connection installed · waiting for the first event",
        InstallationState::Absent => "○ Not connected yet",
        InstallationState::Incomplete { .. } | InstallationState::Stale { .. } => {
            "! Connection needs repair"
        }
        InstallationState::Unreadable => "! Configuration cannot be read",
    }
}
