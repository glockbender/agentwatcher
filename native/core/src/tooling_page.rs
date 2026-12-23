//! The Tooling page as data, and where its guide stands.
//!
//! What the page says about each agent's hooks: a row for the default folder, one for every
//! folder a person listed and one to add another, each with its presses. The shell draws the
//! rows and performs the presses; it reads the disk and hands the reading in, on every visit
//! and after every press, because these files belong to other programs.
//!
//! The IDE section is built in step 5.6 and only its two presses and a row's running state are
//! here, so that the type the shell draws does not change then.

use std::collections::{BTreeMap, BTreeSet};

use crate::agent_install::{InstallationState, SetupJourney};
use crate::codex_trust::{TRUST_HINT, TRUST_TITLE, TRUSTED, TrustOffer};
use crate::tooling_text::{
    ADD_FOLDER_TITLE, FORGET_FOLDER_HINT, FORGET_FOLDER_TITLE, MISSING_FOLDER_TEXT,
    OTHER_FOLDERS_TITLE, folder_hooks_title, hook_action_title, hook_next_step, hook_state_text,
    other_folders_text,
};
use crate::wire::AgentSource;

/// One integration, as the page describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    /// Whether the thing this row is about is running, when that is a question at all: only an
    /// IDE's row has it.
    pub status: Option<RowStatus>,
    /// Where this integration stands, in one sentence.
    pub state: String,
    /// What is on disk: the file this app writes into. A path and nothing else.
    pub details: Vec<String>,
    /// What is left for the person to do, when anything is.
    pub next_step: Option<String>,
    /// The presses this row offers, in the order they would be used.
    pub actions: Vec<Action>,
}

/// Whether an IDE is open right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    Running,
    NotRunning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub title: String,
    pub press: Press,
    /// Off when the press cannot do its work. The button stays in place rather than vanishing:
    /// a button that is not there says nothing, and a row that loses one moves under the hand.
    pub is_enabled: bool,
    /// Why it is off, or what it does, as the button's help tag. Never the only place a reason
    /// is given for something a person has to act on.
    pub hint: Option<String>,
}

impl Action {
    fn new(title: &str, press: Press) -> Self {
        Self {
            title: title.to_owned(),
            press,
            is_enabled: true,
            hint: None,
        }
    }
}

/// What a button on the page does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Press {
    DefaultHooks(AgentSource),
    /// Installation only: a guide drawn before somebody changed the configuration elsewhere
    /// must never be able to remove a connection.
    InstallHooks(AgentSource),
    /// Copy the plugin file's path and open this IDE's Plugins page.
    IdePluginsPage {
        data_directory_name: String,
    },
    /// Ask this IDE whether the plugin is loaded in it, now.
    IdePluginCheck {
        data_directory_name: String,
    },
    /// Install or remove an agent's hooks in a folder a person listed beside its default one.
    FolderHooks {
        source: AgentSource,
        folder: String,
    },
    /// Choose another folder this agent is started with, and list it.
    AddFolder(AgentSource),
    /// Take a listed folder off the list, and Agent Watch's hooks out of it.
    ForgetFolder {
        source: AgentSource,
        folder: String,
    },
    /// Ask Codex about Agent Watch's hooks in this folder, and after a yes have it trust them
    /// (ADR-0067).
    TrustCodexHooks {
        folder: String,
    },
}

/// One of an agent's folders and where its hooks stand there, read in one go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderReading {
    pub folder: String,
    pub is_default: bool,
    /// Whether the folder is on disk at all. A listed folder that is not is a mistyped or
    /// removed path, and installing would create a folder no agent reads.
    pub exists: bool,
    pub state: InstallationState,
    pub hooks_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
}

/// The agents' sections, one per agent in the order they are declared. The IDE section follows
/// them on the page and is not one of them.
///
/// - `hook_state` and `hooks_path`: the default folder's state and the file this app writes
///   into there.
/// - `folders`: every folder of the agent; the default one among them is left out here, since
///   the first row is its.
/// - `home`: the account's home folder, which a listed folder's title is written from.
pub fn agent_sections(
    hook_state: impl Fn(AgentSource) -> InstallationState,
    hooks_path: impl Fn(AgentSource) -> String,
    folders: impl Fn(AgentSource) -> Vec<FolderReading>,
    home: Option<&str>,
) -> Vec<Section> {
    AgentSource::ALL
        .into_iter()
        .map(|source| {
            let mut rows = vec![hooks_row(source, &hook_state(source), &hooks_path(source))];
            rows.extend(
                folders(source)
                    .iter()
                    .filter(|reading| !reading.is_default)
                    .map(|reading| folder_hooks_row(source, reading, home)),
            );
            rows.push(other_folders_row(source));
            Section {
                title: source.shown_name().to_owned(),
                rows,
            }
        })
        .collect()
}

/// The sections with the press that has Codex trust Agent Watch's hooks (ADR-0067), in each of
/// Codex's rows whose hooks are all there. Apart from `agent_sections`, because only the shell
/// knows whether Codex can be asked and what it answered.
///
/// The press stands beside hooks that have been heard from as well: they are untrusted again
/// after a repair, and the row cannot know it without asking.
pub fn offering_codex_trust(
    mut sections: Vec<Section>,
    folders: &[FolderReading],
    offer: impl Fn(&str) -> TrustOffer,
) -> Vec<Section> {
    let codex = AgentSource::ALL
        .iter()
        .position(|source| *source == AgentSource::Codex);
    let Some(section) = codex.and_then(|index| sections.get_mut(index)) else {
        return sections;
    };
    // The rows of `agent_sections`: the default folder's, then the listed ones in their order.
    let (default, listed): (Vec<_>, Vec<_>) =
        folders.iter().partition(|reading| reading.is_default);
    for (row, reading) in section
        .rows
        .iter_mut()
        .zip(default.into_iter().chain(listed))
    {
        let is_complete = matches!(
            reading.state,
            InstallationState::Installed | InstallationState::Unheard
        );
        let offer = offer(&reading.folder);
        if !is_complete || offer == TrustOffer::Unavailable {
            continue;
        }
        if offer == TrustOffer::Trusted {
            if reading.state == InstallationState::Unheard {
                row.next_step = Some(TRUSTED.to_owned());
            }
            continue;
        }
        let press = Action {
            is_enabled: offer == TrustOffer::Ask,
            hint: Some(TRUST_HINT.to_owned()),
            ..Action::new(
                TRUST_TITLE,
                Press::TrustCodexHooks {
                    folder: reading.folder.clone(),
                },
            )
        };
        // First: while nothing arrives it is what the person came for, and `Remove` is not.
        row.actions.insert(0, press);
    }
    sections
}

/// The program every entry runs, shown only when the stable link to it could not be made. In
/// the ordinary case its path is an internal detail; this is the case where it matters, because
/// the entries stop working when this copy of the app goes away.
pub fn sender_note(sender_path: &str, is_tied_to_this_build: bool) -> Option<Row> {
    is_tied_to_this_build.then(|| Row {
        title: "Sender".to_owned(),
        status: None,
        state: "The hooks name this copy of Agent Watch directly.".to_owned(),
        details: vec![sender_path.to_owned()],
        next_step: Some("! They stop working if it is moved or deleted.".to_owned()),
        actions: Vec::new(),
    })
}

fn hooks_row(source: AgentSource, state: &InstallationState, path: &str) -> Row {
    Row {
        title: "Hooks".to_owned(),
        status: None,
        state: hook_state_text(state),
        details: vec![format!("Writes {path}")],
        next_step: hook_next_step(state, source, path, None),
        actions: hook_action_title(state)
            .map(|title| Action::new(title, Press::DefaultHooks(source)))
            .into_iter()
            .collect(),
    }
}

/// Hooks in a folder a person listed: the same states and press as the default folder's row,
/// and a second press to take the folder off the list.
///
/// A folder that is not on disk keeps its row and its buttons. Installing is off, because it
/// would create a folder no agent reads; forgetting stays on, because that is the repair. The
/// reason stays on the install press whenever the folder is not there, even with the press on.
fn folder_hooks_row(source: AgentSource, reading: &FolderReading, home: Option<&str>) -> Row {
    let install = hook_action_title(&reading.state).map(|title| Action {
        title: title.to_owned(),
        press: Press::FolderHooks {
            source,
            folder: reading.folder.clone(),
        },
        is_enabled: reading.exists || !reading.state.wants_installing(),
        hint: (!reading.exists).then(|| MISSING_FOLDER_TEXT.to_owned()),
    });
    let forget = Action {
        hint: Some(FORGET_FOLDER_HINT.to_owned()),
        ..Action::new(
            FORGET_FOLDER_TITLE,
            Press::ForgetFolder {
                source,
                folder: reading.folder.clone(),
            },
        )
    };
    Row {
        title: folder_hooks_title(&reading.folder, home),
        status: None,
        state: if reading.exists {
            hook_state_text(&reading.state)
        } else {
            format!("! {MISSING_FOLDER_TEXT}")
        },
        details: vec![format!("Writes {}", reading.hooks_path)],
        next_step: hook_next_step(
            &reading.state,
            source,
            &reading.hooks_path,
            Some(&reading.folder),
        ),
        actions: install.into_iter().chain([forget]).collect(),
    }
}

/// Where a person learns that one agent can have more than one folder, and adds one.
fn other_folders_row(source: AgentSource) -> Row {
    Row {
        title: OTHER_FOLDERS_TITLE.to_owned(),
        status: None,
        state: other_folders_text(source),
        details: Vec::new(),
        next_step: None,
        actions: vec![Action::new(ADD_FOLDER_TITLE, Press::AddFolder(source))],
    }
}

/// What of one reading of the disk the page's own rules look at: the default folder's state of
/// each agent, and which agents have been heard from.
///
/// Taken in one go and handed over as a value, so every rule describes the same moment. An
/// agent with no state here is one nothing could be read about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolingReading {
    pub hook_states: BTreeMap<AgentSource, InstallationState>,
    pub received_sources: BTreeSet<AgentSource>,
}

impl ToolingReading {
    /// What the page shows before its first reading, and when the application that answers
    /// has gone: nothing claimed, and so nothing offered.
    pub fn unavailable() -> Self {
        Self::default()
    }

    pub fn hook_state(&self, source: AgentSource) -> InstallationState {
        self.hook_states
            .get(&source)
            .cloned()
            .unwrap_or(InstallationState::Unreadable)
    }
}

/// Where the page's guide stands, beside the last reading.
///
/// Held by the application rather than by the page, because the settings window lets go of
/// its pages when it closes: a guide followed beside a terminal must still be on its step when
/// the window is opened again. Nothing here writes: a press that writes is returned to the
/// shell, which performs it and hands in a new reading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolingModel {
    reading: ToolingReading,
    journey: Option<SetupJourney>,
}

impl ToolingModel {
    pub fn new() -> Self {
        Self::default()
    }

    /// A model where a shell that asks through the bridge held it: the last reading and the
    /// guide's place.
    pub fn resumed(reading: ToolingReading, journey: Option<SetupJourney>) -> Self {
        Self { reading, journey }
    }

    pub const fn reading(&self) -> &ToolingReading {
        &self.reading
    }

    pub const fn journey(&self) -> Option<SetupJourney> {
        self.journey
    }

    /// The page came on screen, with what the disk says now. With nothing connected at all, the
    /// visit starts the guide: the overview of an empty installation is a column of `Install`
    /// buttons with nothing to say which comes first.
    pub fn page_opened(&mut self, fresh: ToolingReading) {
        let nothing_connected = AgentSource::ALL
            .into_iter()
            .all(|source| fresh.hook_state(source) == InstallationState::Absent);
        if self.journey.is_none() && nothing_connected {
            self.journey = Some(SetupJourney::new());
        }
        self.show(fresh);
    }

    /// The disk read again, after a press or a first event.
    pub fn reread(&mut self, fresh: ToolingReading) {
        self.show(fresh);
    }

    /// Whether events from these agents are worth another look at the disk: only an agent's
    /// first event changes this page.
    pub fn wants_reading_after_events(&self, sources: &BTreeSet<AgentSource>) -> bool {
        *sources != self.reading.received_sources
    }

    /// Starts the guide over. Nothing is read: the page in front of the person was drawn from
    /// a reading that every press and every first event keeps current.
    pub fn start_setup(&mut self) {
        self.journey = Some(SetupJourney::new());
    }

    pub fn choose(&mut self, source: AgentSource) {
        if let Some(journey) = &mut self.journey {
            journey.choose(source);
        }
    }

    pub fn back(&mut self) {
        if let Some(journey) = &mut self.journey {
            journey.back();
        }
    }

    /// Leaves the guide for the overview. Nothing is written.
    pub fn finish_setup(&mut self) {
        self.journey = None;
    }

    /// The press that installs the chosen agent's hooks. Install only: a guide drawn before
    /// somebody changed the configuration elsewhere must never be able to take a connection
    /// away.
    pub fn connect(&self) -> Option<Press> {
        self.chosen().map(Press::InstallHooks)
    }

    /// The hooks are written, so trying the agent can tell something.
    pub fn can_continue(&self) -> bool {
        self.chosen().is_some_and(|source| {
            matches!(
                self.reading.hook_state(source),
                InstallationState::Installed | InstallationState::Unheard
            )
        })
    }

    /// On to trying the agent — and straight past it when the agent has already been heard
    /// from, which the reading in hand can say without another look at the disk.
    pub fn continue_to_verification(&mut self) {
        let Some(source) = self.chosen() else {
            return;
        };
        let hooks = self.reading.hook_state(source);
        if let Some(journey) = &mut self.journey {
            journey.continue_to_verification(&hooks);
        }
        self.observe_journey();
    }

    fn chosen(&self) -> Option<AgentSource> {
        self.journey.as_ref().and_then(SetupJourney::source)
    }

    fn show(&mut self, fresh: ToolingReading) {
        self.reading = fresh;
        self.observe_journey();
    }

    fn observe_journey(&mut self) {
        let Some(source) = self.chosen() else {
            return;
        };
        let hooks = self.reading.hook_state(source);
        let received = self.reading.received_sources.contains(&source);
        if let Some(journey) = &mut self.journey {
            journey.observe(&hooks, received);
        }
    }
}
