//! The Tooling page's half in the shell: the twin of Swift's `ToolingCoordinator` and
//! `ToolingModel`. It reads the disk in one go, hands the reading to the core's `ToolingModel`,
//! performs the presses that write — installing and removing hooks, listing and forgetting a
//! folder — and keeps `agents-heard.json`, the one memory of whether an agent's hooks have ever
//! reached the app (`agent_watch_core::agents_heard`).
//!
//! Which rows the page has and what they say is the core's (`tooling_page`, `tooling_text`);
//! what a configuration means and how it is written is the core's and `agent_install`'s. The
//! guide's own sentences are Swift's `SetupGuide`'s, word for word, except where Windows has no
//! such thing: the IDE plugin is not on Windows yet, so the guide does not offer it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agent_watch_core::agent_folders::{AgentFolders, Folder, folder_label};
use agent_watch_core::agent_install::{InstallationState, SetupStep, hooks};
use agent_watch_core::agents_heard::{AgentsHeard, HeardFolder};
use agent_watch_core::session_reach::heard_folder;
use agent_watch_core::settings_pages::IconHome;
use agent_watch_core::tooling_page::{
    FolderReading, Press, Row, Section, ToolingModel, ToolingReading, agent_sections, sender_note,
};
use agent_watch_core::tooling_text::{
    agent_installation_text, complaint, hook_action_title, hook_next_step, hooks_installed_message,
    setup_connection_text, setup_widget_toggle_text,
};
use agent_watch_core::widget_settings::{SettingWrite, extra_agent_folders, set_extra_folders};
use agent_watch_core::{AgentSource, HookIngressRequest, JsonValue, Moment};
use agent_watch_sender::machine::canonical_path;
use agent_watch_windows::agent_install::{InstallError, Installer};
use agent_watch_windows::agent_programs::{self, Places};

/// The file beside the settings that remembers which agents were heard from.
const HEARD_FILE: &str = "agents-heard.json";
/// The sender's file beside the app's own: Velopack's `current` folder in an installed copy
/// (ADR-0056), the build's folder in a development one.
pub const SENDER_FILE: &str = "agent-watch-send.exe";

pub const SETUP_TITLE: &str = "Step-by-step setup";
pub const SETUP_BUTTON: &str = "Set Up Again…";
pub const SETUP_FOOTNOTE: &str = "Nothing is removed or reinstalled until you press a button.";
pub const IDE_TITLE: &str = "JetBrains IDEs";
pub const IDE_ROW: &str = "Terminal tab selection";
/// Said where macOS offers the IDE plugin: the plugin is a later step on Windows.
pub const IDE_STATE: &str = "The IDE plugin is not available on Windows yet, so a click on a \
                             session cannot select its terminal tab.";
pub const GUIDE_HEADING: &str = "Connect your agents";
pub const GUIDE_TITLE: &str = "One place to see who needs you";
pub const GUIDE_TEXT: &str =
    "Choose an agent, connect it, then see its first signal. You can add the other agent later.";
pub const STEP_TITLES: [&str; 3] = ["1  Choose", "2  Connect", "3  Try it"];
pub const BACK: &str = "Back";
pub const FINISH_LATER: &str = "Finish Later";
pub const DONE: &str = "Done";
pub const CONTINUE: &str = "Continue →";
const HOOKS_EXPLAINED: &str = "Hooks send small local signals when your agent starts work, needs \
                               an answer or finishes. This is what makes the widget useful.";
const TRY_CLAUDE: &str = "Open Claude Code. In an existing session, run /reload-plugins, or start \
                          a new session. Then send a short request.";
const TRY_CODEX: &str = "Open Codex and accept its trust prompts for the new hooks. Then start a \
                         session and send a short request. Until you trust the hooks, no signals \
                         arrive.";
const HEARD: &str = "A signal has been received from this agent. Send a new request to confirm \
                     your current session in the widget.";
const WAITING: &str = "Waiting for a signal… This page updates when an event arrives. You can \
                       leave it open while you try the agent.";
const NEEDS_ATTENTION: &str = "The connection needs attention. Go Back to repair it.";
const READY_HEADING: &str = "✓ Your agent has reported to Agent Watch";
const TRY_HEADING: &str = "Try your first session";
const READ_THE_WIDGET: &str = "Read the widget";
const WIDGET_EXPLAINED: &str =
    "Working → Needs you → Done\nClick a session to return to it. Hover for details. ";
const FAILED: &str = "Could not change the integration: ";

/// One reading of everything the page shows, taken in one go so every row describes the same
/// moment (Swift's `ToolingFacts`).
pub struct Facts {
    pub reading: ToolingReading,
    folders: BTreeMap<AgentSource, Vec<FolderReading>>,
    hooks_paths: BTreeMap<AgentSource, String>,
    pub programs: BTreeMap<AgentSource, Option<String>>,
}

/// The page as it is drawn: the overview's sections, or the guide's step.
pub struct Drawing {
    pub sections: Vec<Section>,
    /// Each press of the drawing, by the index its button carries.
    pub presses: Vec<Press>,
    pub guide: Option<Guide>,
}

/// The guide's step, in words.
pub struct Guide {
    /// 0 choose, 1 connect, 2 try it, 3 heard from.
    pub step: i32,
    pub choices: Vec<Choice>,
    pub heading: String,
    pub lines: Vec<String>,
    pub detail: String,
    pub button: String,
    /// The groups under the step: heading and text.
    pub notes: Vec<(String, String)>,
    pub finish: &'static str,
    pub can_continue: bool,
}

/// One agent on the guide's first step.
pub struct Choice {
    pub source: AgentSource,
    pub installed: &'static str,
    pub path: String,
    pub connection: &'static str,
    pub button: String,
}

pub struct Tooling {
    installer: Installer,
    home: Option<PathBuf>,
    heard: AgentsHeard,
    heard_file: Option<PathBuf>,
    model: ToolingModel,
    facts: Option<Facts>,
    last_error: Option<String>,
    sender: PathBuf,
    tied_to_this_build: bool,
}

impl Tooling {
    /// `home` holds the agents' default folders; `support` holds the heard file.
    pub fn new(home: Option<PathBuf>, support: Option<&Path>) -> Self {
        let heard_file = support.map(|folder| folder.join(HEARD_FILE));
        let heard = heard_file
            .as_ref()
            .and_then(|file| std::fs::read(file).ok())
            .map_or_else(|| AgentsHeard::read(&[]), |bytes| AgentsHeard::read(&bytes));
        let folder = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_owned));
        let sender = folder.as_ref().map_or_else(
            || PathBuf::from(SENDER_FILE),
            |folder| folder.join(SENDER_FILE),
        );
        // Velopack's `current` beside its `Update.exe`: the path every update keeps
        // (ADR-0056). Anywhere else the hooks name this build, which goes away with it.
        let installed = folder.as_ref().is_some_and(|folder| {
            folder.file_name().is_some_and(|name| name == "current")
                && folder
                    .parent()
                    .is_some_and(|root| root.join("Update.exe").is_file())
        });
        Self {
            installer: Installer::new(home.clone().unwrap_or_default()),
            home,
            heard,
            heard_file,
            model: ToolingModel::new(),
            facts: None,
            last_error: None,
            sender,
            tied_to_this_build: !installed,
        }
    }

    /// The sender every hook names.
    pub fn sender_path(&self) -> String {
        self.sender.to_string_lossy().into_owned()
    }

    /// Records that something arrived from an agent: called for every request read, before
    /// anything is made of it, since the arrival is what proves the hooks reach the app.
    pub fn heard_from(&mut self, request: &HookIngressRequest, at: Moment) {
        let Some(default) = self.default_canonical(request.source) else {
            return;
        };
        let folder = heard_folder(request, &default);
        if self.heard.record(request.source, &folder, at) {
            self.write_heard();
        }
    }

    /// The page came on screen: the disk read again, and a failure of an earlier visit
    /// forgotten — the rows already say what is wrong now.
    pub fn page_opened(&mut self, settings: &BTreeMap<String, JsonValue>) {
        self.last_error = None;
        let facts = self.read(settings);
        self.model.page_opened(facts.reading.clone());
        self.facts = Some(facts);
    }

    /// The disk read again, after a press or an agent's first event.
    pub fn reread(&mut self, settings: &BTreeMap<String, JsonValue>) {
        let facts = self.read(settings);
        self.model.reread(facts.reading.clone());
        self.facts = Some(facts);
    }

    /// Whether events from these agents change the page: only an agent's first one does.
    pub fn wants_reading(&self) -> bool {
        let heard: BTreeSet<AgentSource> = AgentSource::ALL
            .into_iter()
            .filter(|source| self.heard.has_heard(*source))
            .collect();
        self.facts.is_some() && self.model.wants_reading_after_events(&heard)
    }

    /// What the empty widget says when nothing can report to the app, read from the hooks'
    /// files now: every folder of both agents counts.
    pub fn complaint(&self, settings: &BTreeMap<String, JsonValue>) -> Option<&'static str> {
        let folders = self.folders(settings);
        let states: Vec<InstallationState> = AgentSource::ALL
            .into_iter()
            .flat_map(|source| {
                let default = folders.default_folder(source);
                folders
                    .folders(source)
                    .map(move |folder| self.state(source, folder, Some(folder) == default))
            })
            .collect();
        complaint(&states)
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn start_setup(&mut self) {
        self.model.start_setup();
    }

    pub fn choose(&mut self, index: usize) {
        if let Some(source) = AgentSource::ALL.get(index) {
            self.model.choose(*source);
        }
    }

    pub fn back(&mut self) {
        self.model.back();
    }

    pub fn finish(&mut self) {
        self.model.finish_setup();
    }

    pub fn continue_on(&mut self) {
        self.model.continue_to_verification();
    }

    /// The guide's install press, if it offers one now.
    pub fn connect_press(&self) -> Option<Press> {
        self.model.connect()
    }

    /// Performs a press that writes into an agent's folder, and says what the event log should
    /// read. A press that lists or forgets a folder answers with the setting to write as well.
    pub fn press(
        &mut self,
        press: &Press,
        settings: &BTreeMap<String, JsonValue>,
    ) -> (Vec<String>, Option<SettingWrite>) {
        self.last_error = None;
        let folders = self.folders(settings);
        let outcome = match press {
            Press::DefaultHooks(source) => self.toggle(*source, None, true, &folders),
            Press::InstallHooks(source) => self.toggle(*source, None, false, &folders),
            Press::FolderHooks { source, folder } => {
                self.toggle(*source, Some(Path::new(folder)), true, &folders)
            }
            Press::ForgetFolder { source, folder } => {
                return self.forget(*source, folder, settings, &folders);
            }
            // The plugin is not on Windows yet, and a folder is listed through its dialog.
            Press::AddFolder(_) | Press::IdePluginsPage { .. } | Press::IdePluginCheck { .. } => {
                Ok(Vec::new())
            }
        };
        (self.logged(outcome), None)
    }

    /// Lists a folder a person chose, or says it is listed already. Nothing is written into it.
    pub fn add_folder(
        &self,
        source: AgentSource,
        chosen: &Path,
        settings: &BTreeMap<String, JsonValue>,
    ) -> (String, Option<SettingWrite>) {
        let shown = chosen.to_string_lossy().into_owned();
        let canonical = canonical_path(chosen);
        let folders = self.folders(settings);
        let name = source.shown_name();
        if folders
            .folders(source)
            .any(|folder| canonical_path(folder) == canonical)
        {
            return (format!("{shown} is already one of {name}'s folders"), None);
        }
        let mut listed = extra_agent_folders(settings, source);
        listed.push(shown.clone());
        let paths: Vec<&str> = listed.iter().map(String::as_str).collect();
        (
            format!("Listed {shown} as a {name} folder"),
            Some(set_extra_folders(source, &paths)),
        )
    }

    /// The page as it now stands.
    pub fn drawing(&self, shortcut: Option<&str>) -> Drawing {
        let Some(facts) = &self.facts else {
            return Drawing {
                sections: Vec::new(),
                presses: Vec::new(),
                guide: None,
            };
        };
        let mut sections = agent_sections(
            |source| facts.reading.hook_state(source),
            |source| facts.hooks_paths.get(&source).cloned().unwrap_or_default(),
            |source| facts.folders.get(&source).cloned().unwrap_or_default(),
            self.home.as_ref().and_then(|home| home.to_str()),
        );
        sections.push(Section {
            title: IDE_TITLE.to_owned(),
            rows: vec![Row {
                title: IDE_ROW.to_owned(),
                status: None,
                state: IDE_STATE.to_owned(),
                details: Vec::new(),
                next_step: None,
                actions: Vec::new(),
            }],
        });
        if let Some(note) = sender_note(&self.sender_path(), self.tied_to_this_build) {
            sections.push(Section {
                title: String::new(),
                rows: vec![note],
            });
        }
        let presses = sections
            .iter()
            .flat_map(|section| &section.rows)
            .flat_map(|row| &row.actions)
            .map(|action| action.press.clone())
            .collect();
        Drawing {
            sections,
            presses,
            guide: self.guide(facts, shortcut),
        }
    }

    /// The heading hint of an agent's section: whether its program was found.
    pub fn installation_hint(&self, source: AgentSource) -> &'static str {
        let path = self
            .facts
            .as_ref()
            .and_then(|facts| facts.programs.get(&source).cloned().flatten());
        agent_installation_text(path.as_deref(), IconHome::Tray)
    }

    /// Takes Agent Watch's hooks out of every folder of both agents, for the uninstaller.
    /// Fail-open: a folder that refuses is left, and the rest are still tried.
    /// Every folder of each agent, the default one first: the profiles Git protection's hook goes
    /// into, as Swift's `GitProtectionProfiles` lists them.
    pub fn agent_profiles(
        &self,
        settings: &BTreeMap<String, JsonValue>,
    ) -> Vec<(AgentSource, PathBuf)> {
        let folders = self.folders(settings);
        let mut profiles = Vec::new();
        for source in AgentSource::ALL {
            profiles.extend(
                folders
                    .folders(source)
                    .map(|folder| (source, folder.clone())),
            );
        }
        profiles
    }

    pub fn remove_everything(&self, settings: &BTreeMap<String, JsonValue>) {
        let folders = self.folders(settings);
        for source in AgentSource::ALL {
            for folder in folders.folders(source) {
                let _ = self.installer.remove_hooks(source, Some(folder));
            }
        }
    }

    fn guide(&self, facts: &Facts, shortcut: Option<&str>) -> Option<Guide> {
        let journey = self.model.journey()?;
        let state_of = |source| facts.reading.hook_state(source);
        let mut guide = Guide {
            step: match journey.step() {
                SetupStep::Choose => 0,
                SetupStep::Connect => 1,
                SetupStep::Verify => 2,
                SetupStep::Ready => 3,
            },
            choices: Vec::new(),
            heading: String::new(),
            lines: Vec::new(),
            detail: String::new(),
            button: String::new(),
            notes: Vec::new(),
            finish: if journey.step() == SetupStep::Ready {
                DONE
            } else {
                FINISH_LATER
            },
            can_continue: self.model.can_continue(),
        };
        match (journey.step(), journey.source()) {
            (SetupStep::Choose, _) => {
                guide.choices = AgentSource::ALL
                    .into_iter()
                    .map(|source| {
                        let path = facts.programs.get(&source).cloned().flatten();
                        Choice {
                            source,
                            installed: agent_installation_text(path.as_deref(), IconHome::Tray),
                            path: path.unwrap_or_default(),
                            connection: setup_connection_text(&state_of(source)),
                            button: format!("Set Up {}", source.shown_name()),
                        }
                    })
                    .collect();
            }
            (SetupStep::Connect, Some(source)) => {
                let state = state_of(source);
                let path = facts.hooks_paths.get(&source).cloned().unwrap_or_default();
                guide.heading = format!("Connect {}", source.shown_name());
                guide.lines = vec![
                    HOOKS_EXPLAINED.to_owned(),
                    setup_connection_text(&state).to_owned(),
                ];
                guide.detail = format!("Writes {path}");
                if state.wants_installing()
                    && let Some(title) = hook_action_title(&state)
                {
                    guide.button = format!("{title} Connection");
                }
                if state == InstallationState::Unreadable
                    && let Some(next) = hook_next_step(&state, source, &path, None)
                {
                    guide.lines.push(next);
                }
            }
            (SetupStep::Verify | SetupStep::Ready, Some(source)) => {
                let ready = journey.step() == SetupStep::Ready;
                let state = state_of(source);
                (if ready { READY_HEADING } else { TRY_HEADING }).clone_into(&mut guide.heading);
                guide.lines = vec![
                    match source {
                        AgentSource::Claude => TRY_CLAUDE,
                        AgentSource::Codex => TRY_CODEX,
                    }
                    .to_owned(),
                    (if ready { HEARD } else { WAITING }).to_owned(),
                ];
                if !matches!(
                    state,
                    InstallationState::Installed | InstallationState::Unheard
                ) {
                    guide.lines.push(NEEDS_ATTENTION.to_owned());
                }
                guide.notes.push((
                    READ_THE_WIDGET.to_owned(),
                    format!(
                        "{WIDGET_EXPLAINED}{}",
                        setup_widget_toggle_text(shortcut, IconHome::Tray)
                    ),
                ));
            }
            _ => {}
        }
        Some(guide)
    }

    fn read(&self, settings: &BTreeMap<String, JsonValue>) -> Facts {
        let folders = self.folders(settings);
        let places = Places::of_this_account(self.home.clone());
        let mut readings = BTreeMap::new();
        let mut hook_states = BTreeMap::new();
        let mut hooks_paths = BTreeMap::new();
        let mut programs = BTreeMap::new();
        for source in AgentSource::ALL {
            let default = folders.default_folder(source).cloned();
            let list: Vec<FolderReading> = folders
                .folders(source)
                .map(|folder| {
                    let is_default = Some(folder) == default.as_ref();
                    FolderReading {
                        folder: folder.to_string_lossy().into_owned(),
                        is_default,
                        exists: folder.is_dir(),
                        state: self.state(source, folder, is_default),
                        hooks_path: self
                            .installer
                            .hooks_path(source, Some(folder))
                            .to_string_lossy()
                            .into_owned(),
                    }
                })
                .collect();
            if let Some(reading) = list.iter().find(|reading| reading.is_default) {
                hook_states.insert(source, reading.state.clone());
                hooks_paths.insert(source, reading.hooks_path.clone());
            }
            readings.insert(source, list);
            programs.insert(
                source,
                agent_programs::find(source, &places).map(|path| agent_programs::shown(&path)),
            );
        }
        Facts {
            reading: ToolingReading {
                hook_states,
                received_sources: AgentSource::ALL
                    .into_iter()
                    .filter(|source| self.heard.has_heard(*source))
                    .collect(),
            },
            folders: readings,
            hooks_paths,
            programs,
        }
    }

    fn state(&self, source: AgentSource, folder: &Path, is_default: bool) -> InstallationState {
        let key = Self::heard_key(folder, is_default);
        self.installer
            .hook_state(source, Some(folder), self.heard.delivery(source, &key))
    }

    fn heard_key(folder: &Path, is_default: bool) -> HeardFolder {
        if is_default {
            HeardFolder::Default
        } else {
            HeardFolder::Listed {
                label: folder_label(&canonical_path(folder)),
            }
        }
    }

    fn default_canonical(&self, source: AgentSource) -> Option<String> {
        self.home
            .as_ref()
            .map(|_| canonical_path(&self.installer.default_folder(source)))
    }

    /// Every folder of each agent: the default one, then those a person listed, absolute and
    /// each once.
    pub fn folders(&self, settings: &BTreeMap<String, JsonValue>) -> AgentFolders<PathBuf> {
        let entry = |folder: PathBuf| Folder {
            canonical_path: canonical_path(&folder),
            folder,
        };
        let extra = AgentSource::ALL.into_iter().flat_map(|source| {
            extra_agent_folders(settings, source)
                .into_iter()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(move |path| (source, entry(path)))
                .collect::<Vec<_>>()
        });
        AgentFolders::new(
            entry(self.installer.default_folder(AgentSource::Claude)),
            entry(self.installer.default_folder(AgentSource::Codex)),
            extra,
        )
    }

    /// Installs or removes an agent's hooks in one of its folders — the default one unless
    /// another is named — as Swift's `toggleHooks`.
    fn toggle(
        &mut self,
        source: AgentSource,
        folder: Option<&Path>,
        allow_removal: bool,
        folders: &AgentFolders<PathBuf>,
    ) -> Result<Vec<String>, String> {
        let folder = folder.map_or_else(|| self.installer.default_folder(source), Path::to_owned);
        let is_default = folders.default_folder(source) == Some(&folder);
        let key = Self::heard_key(&folder, is_default);
        let listed = (!is_default).then(|| folder.to_string_lossy().into_owned());
        let state = self.state(source, &folder, is_default);
        if state == InstallationState::Unreadable {
            return Err(format!(
                "{} cannot be read",
                self.installer.hooks_path(source, Some(&folder)).display()
            ));
        }
        if state.wants_installing() {
            // A listed folder that is not there is a mistyped or removed path. The default
            // folder may simply not exist yet, and installing into it is what it always did.
            if listed.is_some() && !folder.is_dir() {
                return Err(format!("{} does not exist", folder.display()));
            }
            if !self.sender.is_file() {
                return Err(format!(
                    "the hook sender is missing: {}",
                    self.sender.display()
                ));
            }
            self.installer
                .install_hooks(source, Some(&folder), &self.sender_path(), &hooks(source))
                .map_err(|error| described(&error))?;
            // After the write, so a failed install claims nothing.
            if self.heard.record_install(source, &key) {
                self.write_heard();
            }
            Ok(vec![hooks_installed_message(source, listed.as_deref())])
        } else if allow_removal {
            self.installer
                .remove_hooks(source, Some(&folder))
                .map_err(|error| described(&error))?;
            if self.heard.forget_install(source, &key) {
                self.write_heard();
            }
            Ok(vec![format!(
                "{} hooks removed{}",
                source.shown_name(),
                listed
                    .map(|folder| format!(" from {folder}"))
                    .unwrap_or_default()
            )])
        } else {
            Ok(Vec::new())
        }
    }

    /// Takes a listed folder off the list, and Agent Watch's hooks out of it first, Git
    /// protection's among them: the uninstaller looks only in listed folders, and Git
    /// protection's hook left behind would then refuse the agent every command. A removal that
    /// fails leaves the folder listed, so the row that says what went wrong stays.
    fn forget(
        &mut self,
        source: AgentSource,
        folder: &str,
        settings: &BTreeMap<String, JsonValue>,
        folders: &AgentFolders<PathBuf>,
    ) -> (Vec<String>, Option<SettingWrite>) {
        let path = PathBuf::from(folder);
        if folders.default_folder(source) == Some(&path) {
            return (Vec::new(), None);
        }
        if let Err(error) = crate::git_protection::remove_hook(source, &path) {
            return (self.logged(Err(error)), None);
        }
        let mut lines = Vec::new();
        match self.state(source, &path, false) {
            InstallationState::Absent => {}
            InstallationState::Unreadable => lines.push(format!(
                "{} cannot be read — left as it is",
                self.installer.hooks_path(source, Some(&path)).display()
            )),
            _ => {
                if let Err(error) = self.installer.remove_hooks(source, Some(&path)) {
                    return (self.logged(Err(described(&error))), None);
                }
            }
        }
        if self
            .heard
            .forget_install(source, &Self::heard_key(&path, false))
        {
            self.write_heard();
        }
        let canonical = canonical_path(&path);
        let kept: Vec<String> = extra_agent_folders(settings, source)
            .into_iter()
            .filter(|listed| canonical_path(Path::new(listed)) != canonical)
            .collect();
        let paths: Vec<&str> = kept.iter().map(String::as_str).collect();
        lines.push(format!(
            "{folder} is no longer a {} folder",
            source.shown_name()
        ));
        (lines, Some(set_extra_folders(source, &paths)))
    }

    /// The log's lines for an outcome; a failure is also kept for the page to show.
    fn logged(&mut self, outcome: Result<Vec<String>, String>) -> Vec<String> {
        match outcome {
            Ok(lines) => lines,
            Err(error) => {
                self.last_error = Some(format!("{FAILED}{error}"));
                vec![format!("Tooling change failed: {error}")]
            }
        }
    }

    /// Fail-open: a file that cannot be written loses one sentence on a page, never an event.
    fn write_heard(&self) {
        if let (Some(file), Some(bytes)) = (&self.heard_file, self.heard.file()) {
            if let Some(folder) = file.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = std::fs::write(file, bytes);
        }
    }
}

fn described(error: &InstallError) -> String {
    match error {
        InstallError::NotOurs(path) => {
            format!("{} was not written by Agent Watch", path.display())
        }
        InstallError::Unreadable(path) => format!("{} cannot be read", path.display()),
        InstallError::Busy(path) => format!(
            "{} is being changed by another Agent Watch; try again",
            path.display()
        ),
        InstallError::Changed(path) => {
            format!(
                "{} changed while it was being edited; try again",
                path.display()
            )
        }
        InstallError::Disk(path, kind) => format!("{}: {kind}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The uninstaller looks only in listed folders, and Git protection's hook left in a forgotten
    /// one would block the agent once its program is gone. A folder it cannot be taken out of
    /// stays listed.
    #[test]
    fn forgetting_a_folder_takes_git_protections_hook_out_of_it() {
        let root = std::env::temp_dir().join(format!(
            "aw-forget-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        let listed = root.join("work");
        std::fs::create_dir_all(&listed).unwrap();
        let entry = r#"{"type": "command", "command": "C:\\AgentWatch\\agent-watch-git.exe",
            "args": ["hook"], "onFailure": "block", "timeout": 10}"#;
        let profile = listed.join("settings.json");
        let group = |entries: &str| {
            format!(
                r#"{{"hooks": {{"PreToolUse": [{{"matcher": "Bash|PowerShell", "hooks": [{entries}]}}]}}}}"#
            )
        };
        let folder = listed.to_string_lossy().into_owned();
        let write = set_extra_folders(AgentSource::Claude, &[&folder]);
        let settings = BTreeMap::from([(write.key.to_owned(), write.value)]);
        let press = Press::ForgetFolder {
            source: AgentSource::Claude,
            folder,
        };
        let mut tooling = Tooling::new(Some(root.clone()), None);

        let customized = group(&format!(
            r#"{entry}, {{"type": "command", "command": "theirs"}}"#
        ));
        std::fs::write(&profile, &customized).unwrap();
        let (_, kept) = tooling.press(&press, &settings);
        assert!(kept.is_none(), "still listed");
        assert!(tooling.last_error().is_some());
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), customized);

        std::fs::write(&profile, group(entry)).unwrap();
        let (_, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "off the list");
        let left = std::fs::read_to_string(&profile).unwrap();
        assert!(!left.contains("agent-watch-git.exe"), "{left}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
