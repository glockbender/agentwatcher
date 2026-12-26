//! The Tooling page's half in the shell: the twin of Swift's `ToolingCoordinator` and
//! `ToolingModel`. It reads the disk in one go, hands the reading to the core's `ToolingModel`,
//! performs the presses that write — installing and removing hooks, listing and forgetting a
//! folder — and keeps `agents-heard.json`, the one memory of whether an agent's hooks have ever
//! reached the app (`agent_watch_core::agents_heard`).
//!
//! Which rows the page has and what they say is the core's (`tooling_page`, `tooling_text`);
//! what a configuration means and how it is written is the core's and `agent_install`'s. What a
//! press on a folder's hooks does and what is said of it is the core's too (`tooling_changes`), and
//! so are the guide's words (`setup_guide`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agent_watch_core::agent_folders::{AgentFolders, Folder, folder_label};
use agent_watch_core::agent_install::{InstallationState, SetupStep, hooks};
use agent_watch_core::agent_program::AgentPrograms;
use agent_watch_core::agents_heard::{AgentsHeard, HeardFolder};
use agent_watch_core::codex_trust::{Purpose, TRUST_TITLE, TrustOffer};
use agent_watch_core::listed_folders::{
    self, Forgetting, HooksLeaving, Leaving, Place, hooks_leaving, is_listed,
};
use agent_watch_core::session_reach::heard_folder;
use agent_watch_core::settings_pages::IconHome;
use agent_watch_core::setup_guide;
use agent_watch_core::tooling_changes::{self, Failure, Line, Step};
use agent_watch_core::tooling_page::{
    FolderReading, Press, Section, ToolingModel, ToolingReading, agent_sections,
    offering_codex_trust, sender_note,
};
use agent_watch_core::tooling_text::{
    agent_installation_text, complaint, hooks_installed_message, setup_connection_text,
};
use agent_watch_core::widget_settings::{
    SettingWrite, agent_program, extra_agent_folders, set_extra_folders,
};
use agent_watch_core::{AgentSource, HookIngressRequest, JsonValue, Moment};
use agent_watch_sender::machine::canonical_path;
use agent_watch_windows::agent_install::{InstallError, Installer};
use agent_watch_windows::agent_programs::{self, Places};

use crate::git_protection;

/// The file beside the settings that remembers which agents were heard from.
const HEARD_FILE: &str = "agents-heard.json";
/// The sender's file beside the app's own: Velopack's `current` folder in an installed copy
/// (ADR-0056), the build's folder in a development one.
pub const SENDER_FILE: &str = "agent-watch-send.exe";

/// One reading of everything the page shows, taken in one go so every row describes the same
/// moment (Swift's `ToolingFacts`).
pub struct Facts {
    pub reading: ToolingReading,
    folders: BTreeMap<AgentSource, Vec<FolderReading>>,
    hooks_paths: BTreeMap<AgentSource, String>,
    programs: BTreeMap<AgentSource, AgentPrograms>,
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
    /// Which of the core's `STEP_TITLES` is the current one.
    pub step: usize,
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

/// The folders a person listed for each agent, and what they came to.
type FoundFolders = (Vec<Vec<String>>, AgentFolders<PathBuf>);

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
    /// The agents' folders for the listed ones they were found for.
    folders: RefCell<Option<FoundFolders>>,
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
            folders: RefCell::default(),
            heard,
            heard_file,
            model: ToolingModel::new(),
            facts: None,
            last_error: None,
            sender,
            tied_to_this_build: !installed,
        }
    }

    /// The account's home folder, which holds the agents' default ones.
    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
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

    /// The guide's press for its step, if it offers one now: the installation, and once Codex's
    /// hooks are there, having Codex trust them.
    pub fn connect_press(&self) -> Option<Press> {
        let is_trying = self
            .model
            .journey()
            .is_some_and(|journey| journey.step() == SetupStep::Verify);
        if is_trying {
            return Some(Press::TrustCodexHooks {
                folder: self
                    .installer
                    .default_folder(AgentSource::Codex)
                    .to_string_lossy()
                    .into_owned(),
            });
        }
        self.model.connect()
    }

    /// What the row of one of Codex's folders offers about its trust.
    fn trust_offer(facts: &Facts, folder: &Path) -> TrustOffer {
        let has_program = facts
            .programs
            .get(&AgentSource::Codex)
            .is_some_and(|programs| programs.used.is_some());
        crate::codex_trust::offer(folder, Purpose::Reporting, has_program)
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
        if is_about_codex(press) {
            for folder in folders.folders(AgentSource::Codex) {
                crate::codex_trust::hooks_changed(folder);
            }
        }
        let outcome = match press {
            Press::DefaultHooks(source) => self.toggle(*source, None, true, &folders),
            Press::InstallHooks(source) => self.toggle(*source, None, false, &folders),
            Press::FolderHooks { source, folder } => {
                self.toggle(*source, Some(Path::new(folder)), true, &folders)
            }
            Press::ForgetFolder { source, folder } => {
                return self.forget(*source, folder, settings, &folders);
            }
            // A folder is listed through its dialog, and Codex is asked on a thread of its own.
            Press::AddFolder(_) | Press::TrustCodexHooks { .. } => Ok(Vec::new()),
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
        let known: Vec<String> = self
            .folders(settings)
            .folders(source)
            .map(|folder| canonical_path(folder))
            .collect();
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        if is_listed(&canonical, &known) {
            return (Line::AlreadyListed { folder: &shown }.text(source), None);
        }
        let mut listed = extra_agent_folders(settings, source);
        listed.push(shown.clone());
        let paths: Vec<&str> = listed.iter().map(String::as_str).collect();
        (
            Line::Listed { folder: &shown }.text(source),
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
        sections = offering_codex_trust(
            sections,
            facts
                .folders
                .get(&AgentSource::Codex)
                .map_or(&[], Vec::as_slice),
            |folder| Self::trust_offer(facts, Path::new(folder)),
        );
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
        let used = self.programs(source).and_then(|found| found.used.as_ref());
        agent_installation_text(used.map(|program| program.path.as_str()), IconHome::Tray)
    }

    /// The agent's programs on this PC and the one the app starts, once the page has been read.
    pub fn programs(&self, source: AgentSource) -> Option<&AgentPrograms> {
        self.facts.as_ref()?.programs.get(&source)
    }

    /// The settings file did not take which program to start.
    pub fn program_not_saved(&mut self) {
        self.last_error = Some("Agent Watch could not save which program to start.".to_owned());
    }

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

    /// Takes Agent Watch's hooks out of every folder of both agents, for the uninstaller.
    /// Fail-open: a folder that refuses is left, and the rest are still tried.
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
            step: setup_guide::step_index(journey.step()),
            choices: Vec::new(),
            heading: String::new(),
            lines: Vec::new(),
            detail: String::new(),
            button: String::new(),
            notes: Vec::new(),
            finish: setup_guide::finish_title(journey.step()),
            can_continue: self.model.can_continue(),
        };
        match (journey.step(), journey.source()) {
            (SetupStep::Choose, _) => {
                guide.choices = AgentSource::ALL
                    .into_iter()
                    .map(|source| {
                        let used = facts
                            .programs
                            .get(&source)
                            .and_then(|found| found.used.as_ref());
                        let path = used.map(|program| program.path.clone());
                        Choice {
                            source,
                            installed: agent_installation_text(path.as_deref(), IconHome::Tray),
                            path: path.unwrap_or_default(),
                            connection: setup_connection_text(&state_of(source)),
                            button: setup_guide::choose_title(source),
                        }
                    })
                    .collect();
            }
            (SetupStep::Connect, Some(source)) => {
                let state = state_of(source);
                let path = facts.hooks_paths.get(&source).cloned().unwrap_or_default();
                let words = setup_guide::connecting(source, &state, &path);
                guide.heading = words.heading;
                guide.lines = vec![
                    setup_guide::HOOKS_EXPLAINED.to_owned(),
                    words.connection.to_owned(),
                ];
                guide.lines.extend(words.next_step);
                guide.detail = words.writes;
                guide.button = words.button.unwrap_or_default();
            }
            (SetupStep::Verify | SetupStep::Ready, Some(source)) => {
                let trust = Self::trust_offer(facts, &self.installer.default_folder(source));
                let words = setup_guide::trying(
                    source,
                    &state_of(source),
                    journey.step() == SetupStep::Ready,
                    trust,
                );
                words.heading.clone_into(&mut guide.heading);
                if words.trust_button.is_some() {
                    TRUST_TITLE.clone_into(&mut guide.button);
                }
                guide.lines = vec![words.what_to_do, words.signal.to_owned()];
                guide.lines.extend(words.problem.map(str::to_owned));
                guide.notes.push((
                    setup_guide::READ_THE_WIDGET.to_owned(),
                    setup_guide::widget_explained(shortcut, IconHome::Tray),
                ));
            }
            _ => {}
        }
        Some(guide)
    }

    fn read(&self, settings: &BTreeMap<String, JsonValue>) -> Facts {
        self.folders.take();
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
                agent_programs::choice(source, &places, agent_program(settings, source)),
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
    /// each once. Asked on every refresh, and telling two spellings of one folder apart asks the
    /// disk, so the answer is kept until the list changes or the Tooling page is read again.
    pub fn folders(&self, settings: &BTreeMap<String, JsonValue>) -> AgentFolders<PathBuf> {
        let listed: Vec<_> = AgentSource::ALL
            .into_iter()
            .map(|source| extra_agent_folders(settings, source))
            .collect();
        if let Some((found_for, folders)) = &*self.folders.borrow()
            && *found_for == listed
        {
            return folders.clone();
        }
        let folders = self.find_folders(settings);
        self.folders.replace(Some((listed, folders.clone())));
        folders
    }

    fn find_folders(&self, settings: &BTreeMap<String, JsonValue>) -> AgentFolders<PathBuf> {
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
        match tooling_changes::step(&state, listed.is_some(), folder.is_dir(), allow_removal) {
            Step::Install => {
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
            }
            Step::Remove => {
                self.installer
                    .remove_hooks(source, Some(&folder))
                    .map_err(|error| described(&error))?;
                if self.heard.forget_install(source, &key) {
                    self.write_heard();
                }
                let folder = listed.as_deref();
                Ok(vec![Line::HooksRemoved { folder }.text(source)])
            }
            Step::Nothing => Ok(Vec::new()),
            Step::Refuse(failure) => {
                let named = match failure {
                    Failure::Unreadable => self.installer.hooks_path(source, Some(&folder)),
                    _ => folder,
                };
                Err(failure.text(&named.to_string_lossy()))
            }
        }
    }

    /// Takes a listed folder off the list, and Agent Watch's hooks out of it first, Git
    /// protection's among them: the uninstaller looks only in listed folders, and Git
    /// protection's hook left behind would then refuse the agent every command. A removal that
    /// fails leaves the folder listed, so the row that says what went wrong stays.
    ///
    /// Git protection's goes last: a removal that stops before it leaves the agent protected.
    fn forget(
        &mut self,
        source: AgentSource,
        folder: &str,
        settings: &BTreeMap<String, JsonValue>,
        folders: &AgentFolders<PathBuf>,
    ) -> (Vec<String>, Option<SettingWrite>) {
        let path = PathBuf::from(folder);
        let known: Vec<PathBuf> = folders.folders(source).cloned().collect();
        let listed = extra_agent_folders(settings, source);
        let paths: Vec<FolderPaths> = known.iter().map(|of| self.paths(source, of)).collect();
        let places: Vec<Place> = paths.iter().map(FolderPaths::place).collect();
        let resolved: Vec<String> = listed
            .iter()
            .map(|listed| canonical_path(Path::new(listed)))
            .collect();
        let resolved: Vec<&str> = resolved.iter().map(String::as_str).collect();
        let forgotten = self.paths(source, &path);
        let Some(forgetting) = listed_folders::forgetting(&forgotten.place(), &places, &resolved)
        else {
            return (Vec::new(), None);
        };
        let mut lines = match self.take_hooks_out(source, &path, &forgetting, &known) {
            Ok(lines) => lines,
            Err(error) => return (self.logged(Err(error)), None),
        };
        let kept: Vec<&str> = forgetting
            .kept
            .iter()
            .filter_map(|at| listed.get(*at))
            .map(String::as_str)
            .collect();
        lines.push(Line::NoLongerListed { folder }.text(source));
        (lines, Some(set_extra_folders(source, &kept)))
    }

    /// A folder and what the app writes in it, where links lead.
    fn paths(&self, source: AgentSource, folder: &Path) -> FolderPaths {
        FolderPaths {
            folder: canonical_path(folder),
            hooks: canonical_path(&self.installer.removed_path(source, folder)),
            profile: canonical_path(&git_protection::profile_file(source, folder)),
        }
    }

    /// Takes everything of ours out of a folder but what another of the agent's `known` folders
    /// uses too, and says for the log which files were left alone.
    fn take_hooks_out(
        &mut self,
        source: AgentSource,
        path: &Path,
        forgetting: &Forgetting,
        known: &[PathBuf],
    ) -> Result<Vec<String>, String> {
        let left = |file: PathBuf, other: usize| {
            known.get(other).map(|other| left_for(source, &file, other))
        };
        let mut lines = Vec::new();
        match forgetting.hooks {
            Leaving::TakeOut => lines.extend(self.remove_forgotten(source, path)?),
            Leaving::SharedWith(other) => {
                lines.extend(left(self.installer.removed_path(source, path), other));
            }
            Leaving::SaidAlready => {}
        }
        if self
            .heard
            .forget_install(source, &Self::heard_key(path, false))
        {
            self.write_heard();
        }
        match forgetting.profile {
            Leaving::TakeOut => {
                if let Some(line) = git_protection::forget_hook(source, path, known)?
                    && !lines.contains(&line)
                {
                    lines.push(line);
                }
            }
            Leaving::SharedWith(other) => {
                lines.extend(left(git_protection::profile_file(source, path), other));
            }
            Leaving::SaidAlready => {}
        }
        Ok(lines)
    }

    /// Takes the agent's own hooks out of a folder that leaves the list. A file that does not
    /// read is tried too, where the core would leave it at once (`hooks_leaving`): the try tells
    /// somebody else's plugin of our name from the remains of ours.
    fn remove_forgotten(&self, source: AgentSource, path: &Path) -> Result<Option<String>, String> {
        let state = self.state(source, path, false);
        if hooks_leaving(&state, source) == HooksLeaving::Nothing {
            return Ok(None);
        }
        match self.installer.remove_hooks(source, Some(path)) {
            Ok(()) => Ok(None),
            // Somebody else's plugin of the same name, or a damaged one, with no hook of ours
            // that could be read in it: nothing to come back for.
            Err(InstallError::NotOurs(plugin))
                if matches!(
                    state,
                    InstallationState::Absent | InstallationState::Unreadable
                ) =>
            {
                let file = &plugin.to_string_lossy();
                Ok(Some(Line::LeftNotOurs { file }.text(source)))
            }
            // Git protection's hook lives in the same file, and its removal decides whether the
            // folder may go with the file as it is.
            Err(InstallError::Unreadable(file)) if source == AgentSource::Codex => {
                Ok(Some(left_unread(source, &file)))
            }
            Err(error) => Err(described(&error)),
        }
    }

    /// The log's lines for an outcome; a failure is also kept for the page to show.
    fn logged(&mut self, outcome: Result<Vec<String>, String>) -> Vec<String> {
        match outcome {
            Ok(lines) => lines,
            Err(error) => {
                self.last_error = Some(tooling_changes::failed_on_the_page(&error));
                vec![tooling_changes::failed_in_the_log(&error)]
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

/// What `listed_folders` compares of a folder: it, and the app's two files in it.
struct FolderPaths {
    folder: String,
    hooks: String,
    profile: String,
}

impl FolderPaths {
    fn place(&self) -> Place<'_> {
        Place {
            folder: &self.folder,
            hooks: &self.hooks,
            profile: &self.profile,
        }
    }
}

/// Whether a press writes into Codex's file, so that what Codex said of it before is over.
fn is_about_codex(press: &Press) -> bool {
    match press {
        Press::DefaultHooks(source)
        | Press::InstallHooks(source)
        | Press::FolderHooks { source, .. }
        | Press::ForgetFolder { source, .. } => *source == AgentSource::Codex,
        _ => false,
    }
}

/// The log's line for a file another of the agent's folders uses too.
pub fn left_for(source: AgentSource, file: &Path, other: &Path) -> String {
    let (file, other) = (&file.to_string_lossy(), &other.to_string_lossy());
    Line::SharedWith { file, other }.text(source)
}

/// The log's line for a file that does not parse.
pub fn left_unread(source: AgentSource, file: &Path) -> String {
    let file = &file.to_string_lossy();
    Line::LeftUnread { file }.text(source)
}

fn described(error: &InstallError) -> String {
    let (failure, path) = match error {
        InstallError::NotOurs(path) => (Failure::NotOurs, path),
        InstallError::Unreadable(path) => (Failure::Unreadable, path),
        InstallError::Busy(path) => (Failure::Busy, path),
        InstallError::Changed(path) => (Failure::ChangedMeanwhile, path),
        InstallError::Disk(path, kind) => return format!("{}: {kind}", path.display()),
    };
    failure.text(&path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folders::{junction, scratch};

    /// The uninstaller looks only in listed folders, and Git protection's hook left in a forgotten
    /// one would block the agent once its program is gone. A folder it cannot be taken out of
    /// stays listed.
    #[test]
    fn forgetting_a_folder_takes_git_protections_hook_out_of_it() {
        let root = scratch("forget");
        let listed = root.join("work");
        std::fs::create_dir_all(&listed).unwrap();
        let profile = listed.join("settings.json");
        let (settings, press) = listing(&listed);
        let mut tooling = Tooling::new(Some(root.clone()), None);

        let customized = group(&format!(
            r#"{GIT_ENTRY}, {{"type": "command", "command": "theirs"}}"#
        ));
        std::fs::write(&profile, &customized).unwrap();
        let (_, kept) = tooling.press(&press, &settings);
        assert!(kept.is_none(), "still listed");
        assert!(tooling.last_error().is_some());
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), customized);

        std::fs::write(&profile, group(GIT_ENTRY)).unwrap();
        let (_, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "off the list");
        let left = std::fs::read_to_string(&profile).unwrap();
        assert!(!left.contains("agent-watch-git.exe"), "{left}");
        let _ = std::fs::remove_dir_all(&root);
    }

    const GIT_ENTRY: &str = r#"{"type": "command", "command": "C:\\AgentWatch\\agent-watch-git.exe",
        "args": ["hook"], "onFailure": "block", "timeout": 10}"#;

    fn group(entries: &str) -> String {
        format!(
            r#"{{"hooks": {{"PreToolUse": [{{"matcher": "Bash|PowerShell", "hooks": [{entries}]}}]}}}}"#
        )
    }

    /// Settings that list `folder` for Claude Code, and the press that forgets it.
    fn listing(folder: &Path) -> (BTreeMap<String, JsonValue>, Press) {
        let folder = folder.to_string_lossy().into_owned();
        let write = set_extra_folders(AgentSource::Claude, &[&folder]);
        let press = Press::ForgetFolder {
            source: AgentSource::Claude,
            folder,
        };
        (BTreeMap::from([(write.key.to_owned(), write.value)]), press)
    }

    fn install(tooling: &Tooling, folder: &Path) {
        let claude = AgentSource::Claude;
        tooling
            .installer
            .install_hooks(claude, Some(folder), r"C:\x.exe", &hooks(claude))
            .unwrap();
    }

    /// What a folder shares with another of the agent's through a link is the other's too, and
    /// forgetting the first must not disconnect or unprotect the second.
    #[test]
    fn forgetting_a_folder_leaves_what_another_one_uses() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let home = root.join(".claude");
        install(&tooling, &home);
        std::fs::write(home.join("settings.json"), group(GIT_ENTRY)).unwrap();
        let plugin = tooling.installer.hooks_path(AgentSource::Claude, None);

        // Only the skills are shared: the folder's own Git hook goes.
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        junction(&work.join("skills"), &home.join("skills"));
        std::fs::write(work.join("settings.json"), group(GIT_ENTRY)).unwrap();
        let (settings, press) = listing(&work);
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "{lines:?}");
        assert!(lines[0].contains("is also used by"), "{lines:?}");
        assert!(plugin.is_file());
        let left = std::fs::read_to_string(work.join("settings.json")).unwrap();
        assert!(!left.contains("agent-watch-git.exe"), "{left}");

        // The whole folder is the default one under another name.
        let alias = root.join("alias");
        junction(&alias, &home);
        let (settings, press) = listing(&alias);
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "{lines:?}");
        assert!(plugin.is_file());
        let left = std::fs::read_to_string(home.join("settings.json")).unwrap();
        assert!(left.contains("agent-watch-git.exe"), "{left}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Codex keeps both hooks in one file: a folder that became a link to the default one leaves
    /// the list, the file stays as it is, and the log says so once.
    #[test]
    fn a_codex_folder_that_became_the_default_one_leaves_its_hooks() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let codex = AgentSource::Codex;
        let home = root.join(".codex");
        std::fs::create_dir_all(&home).unwrap();
        tooling
            .installer
            .install_hooks(codex, Some(&home), r"C:\x.exe", &hooks(codex))
            .unwrap();
        let file = tooling.installer.hooks_path(codex, None);
        let before = std::fs::read_to_string(&file).unwrap();
        let alias = root.join("alias");
        junction(&alias, &home);

        let folder = alias.to_string_lossy().into_owned();
        let write = set_extra_folders(codex, &[&folder]);
        let settings = BTreeMap::from([(write.key.to_owned(), write.value)]);
        let press = Press::ForgetFolder {
            source: codex,
            folder,
        };
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "{lines:?}");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("is also used by"), "{lines:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A hook on a disk that is away comes back with the disk, so the folder stays listed until
    /// it can be looked at.
    #[test]
    fn a_folder_behind_a_lost_link_stays_listed() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let (disk, away) = (root.join("disk"), root.join("away"));
        std::fs::create_dir_all(&disk).unwrap();
        std::fs::write(disk.join("settings.json"), group(GIT_ENTRY)).unwrap();
        let work = root.join("work");
        junction(&work, &disk);
        let (settings, press) = listing(&work);

        std::fs::rename(&disk, &away).unwrap();
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_none(), "{lines:?}");
        assert!(tooling.last_error().is_some());

        std::fs::rename(&away, &disk).unwrap();
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "{lines:?}");
        let left = std::fs::read_to_string(disk.join("settings.json")).unwrap();
        assert!(!left.contains("agent-watch-git.exe"), "{left}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Git protection's hook goes last, so a removal that stops earlier leaves the agent
    /// protected.
    #[test]
    fn a_removal_that_fails_leaves_git_protection_in_place() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let work = root.join("work");
        let (settings, press) = listing(&work);
        install(&tooling, &work);
        std::fs::write(work.join("settings.json"), group(GIT_ENTRY)).unwrap();
        let theirs = work.join(r"skills\agent-watch\.claude-plugin\plugin.json");
        std::fs::write(theirs, r#"{"name": "theirs"}"#).unwrap();
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_none(), "{lines:?}");
        let left = std::fs::read_to_string(work.join("settings.json")).unwrap();
        assert!(left.contains("agent-watch-git.exe"), "{left}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A plugin folder of our name without a hook of ours is left alone, with a line in the log;
    /// one our own removal left halfway is finished.
    #[test]
    fn a_plugin_that_is_not_ours_does_not_hold_the_folder() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let work = root.join("work");
        let plugin = work.join(r"skills\agent-watch");
        let manifest = plugin.join(r".claude-plugin\plugin.json");
        let (settings, press) = listing(&work);
        for theirs in [r#"{"name": "theirs"}"#, r#"{"name": "#] {
            for hooks in [None, Some("{ broken")] {
                let _ = std::fs::remove_dir_all(&plugin);
                std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
                std::fs::write(&manifest, theirs).unwrap();
                if let Some(hooks) = hooks {
                    std::fs::create_dir_all(plugin.join("hooks")).unwrap();
                    std::fs::write(plugin.join(r"hooks\hooks.json"), hooks).unwrap();
                }
                let (lines, write) = tooling.press(&press, &settings);
                assert!(write.is_some(), "{lines:?}");
                assert!(
                    lines[0].contains("holds files Agent Watch did not write"),
                    "{lines:?}"
                );
                assert_eq!(std::fs::read_to_string(&manifest).unwrap(), theirs);
            }
        }

        std::fs::remove_dir_all(&plugin).unwrap();
        install(&tooling, &work);
        std::fs::remove_dir_all(plugin.join("hooks")).unwrap();
        let (lines, write) = tooling.press(&press, &settings);
        assert!(write.is_some(), "{lines:?}");
        assert!(!plugin.exists(), "{lines:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A broken file keeps the folder listed only while our hook may be in it.
    #[test]
    fn a_broken_profile_holds_the_folder_only_when_it_names_our_program() {
        let root = scratch("forget");
        let mut tooling = Tooling::new(Some(root.clone()), None);
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let profile = work.join("settings.json");
        let (settings, press) = listing(&work);
        for (broken, forgotten) in [
            (r#"{"hooks": "#.to_owned(), true),
            (group(GIT_ENTRY).replace("]}]}}", ""), false),
        ] {
            std::fs::write(&profile, &broken).unwrap();
            let (lines, write) = tooling.press(&press, &settings);
            assert_eq!(write.is_some(), forgotten, "{lines:?}");
            assert_eq!(std::fs::read_to_string(&profile).unwrap(), broken);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
