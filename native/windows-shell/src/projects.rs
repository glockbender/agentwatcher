//! The Projects & Recent window, the twin of Swift's `ProjectBrowserModel` and its views: the
//! chats of the desktop clients by project, the chats waiting for a reply, and each agent
//! folder's quota. Which chats a choice leaves, in what order and in what words, and when the
//! disk is worth reading again are the core's (`project_catalog`, `waiting_chats`,
//! `usage_profiles`); this keeps what was read, hands the reads to threads of `src/main.rs` and
//! draws.
//!
//! Nothing is read while the window is closed, and closing it forgets what was read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use agent_watch_core::Moment;
use agent_watch_core::codex_quota::CodexProfileUsage;
use agent_watch_core::project_catalog::{
    self as catalog, CatalogChoice, CatalogEntry, CatalogFilter, CatalogScope, GitWorkingCopy,
};
use agent_watch_core::session::SessionSnapshot;
use agent_watch_core::usage::{AgentUsageLimits, UsageWindow};
use agent_watch_core::usage_profiles as profile_words;
use agent_watch_core::waiting_chats::{self, WaitingChats};
use agent_watch_core::widget_text::compact_elapsed_between;
use agent_watch_core::wire::AgentSource;
use agent_watch_windows::codex_profiles::CodexTranscriptIndex;
use agent_watch_windows::{date_and_time_text, git_working_copy, project_sessions};
use slint::{Model, ModelRc, VecModel};

use crate::ui::{ChatLine, ProfileLine, ProjectPlace, ProjectsWindow};

/// What the window says when Windows started nothing for a chat's link.
const NOT_OPENED: &str = "Windows could not open this chat.";

/// Where the window reads: every folder of each agent, the default one first, and whether the
/// settings let transcripts be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub claude: Vec<PathBuf>,
    pub codex: Vec<PathBuf>,
    pub reads_transcripts: bool,
}

#[derive(Default)]
pub struct Projects {
    choice: CatalogChoice,
    entries: Vec<CatalogEntry>,
    /// The sessions the last read was asked for, by identifier.
    candidates: Vec<SessionSnapshot>,
    source: Option<Source>,
    is_reading: bool,
    /// Somebody asked for the disk to be read again: `Refresh`, or the window coming forward.
    refresh_asked: bool,
    /// Which read is the latest: an answer to an earlier one is dropped.
    read: Generation,
    /// Changes only when the window closes: a reread for a new session must not swallow a click
    /// on a chat that is still listed.
    opened: u64,
    profiles: Profiles,
    /// What the lines on the screen stand for, so that a click names the line as it was drawn.
    places: Vec<CatalogScope>,
    chats: Vec<String>,
    models: Models,
}

/// The models the window draws from, changed line by line: a line replaced whole would lose the
/// press under way on it, and the ages change every second.
#[derive(Default)]
struct Models {
    places: Rc<VecModel<ProjectPlace>>,
    chats: Rc<VecModel<ChatLine>>,
    profiles: Rc<VecModel<ProfileLine>>,
}

/// A read's number and the flag that stops it.
#[derive(Default)]
struct Generation {
    number: u64,
    cancelled: Arc<AtomicBool>,
}

impl Generation {
    /// Stops the read under way and numbers the next one.
    fn next(&mut self) -> (u64, Arc<AtomicBool>) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.cancelled = Arc::default();
        self.number += 1;
        (self.number, Arc::clone(&self.cancelled))
    }
}

/// One read of where the chats are, for a thread to run.
pub struct CatalogRead {
    number: u64,
    cancelled: Arc<AtomicBool>,
    candidates: Vec<SessionSnapshot>,
    claude_folders: Vec<PathBuf>,
}

/// What a read of the chats found.
pub struct CatalogFound {
    number: u64,
    entries: Vec<CatalogEntry>,
}

impl CatalogRead {
    /// Blocks for as long as Git takes, asked once about each folder.
    pub fn run(&self) -> CatalogFound {
        let locations = project_sessions::locations(
            &self.candidates,
            &self.claude_folders,
            &agent_watch_lookup::start_time,
        );
        let mut copies: BTreeMap<&Path, Option<GitWorkingCopy>> = BTreeMap::new();
        let mut entries = Vec::new();
        for session in &self.candidates {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let Some(location) = locations.get(session.id()) else {
                continue;
            };
            let copy = location.directory.as_deref().and_then(|directory| {
                copies
                    .entry(directory)
                    .or_insert_with(|| git_working_copy::read(directory))
                    .clone()
            });
            entries.push(CatalogEntry {
                session: session.clone(),
                copy,
            });
        }
        CatalogFound {
            number: self.number,
            entries,
        }
    }

    /// The answer of a read that could not be started: nothing, so the window does not say it is
    /// reading for good.
    pub const fn not_run(&self) -> CatalogFound {
        CatalogFound {
            number: self.number,
            entries: Vec::new(),
        }
    }
}

/// A click on a chat of the catalog: where it is now is asked again, since an archived or closed
/// chat, or a process number used again, makes the link found before wrong.
pub struct OpenChat {
    opened: u64,
    session: SessionSnapshot,
    claude_folders: Vec<PathBuf>,
}

impl OpenChat {
    /// The chat's link now, or `None` when it is no longer there.
    pub fn link(&self) -> Option<String> {
        project_sessions::locations(
            std::slice::from_ref(&self.session),
            &self.claude_folders,
            &agent_watch_lookup::start_time,
        )
        .remove(self.session.id())
        .map(|location| location.link)
    }
}

impl Projects {
    /// Recent with `filter`, as the menu, a link and the beacon open the window.
    pub fn show_recent(&mut self, filter: CatalogFilter) {
        self.choice.show_recent(filter);
    }

    /// The next update reads the disk again whatever has changed.
    pub const fn ask_refresh(&mut self) {
        self.refresh_asked = true;
    }

    /// Takes the sessions as they are now, and answers with the read to start, when one is due.
    pub fn update(&mut self, sessions: &[SessionSnapshot], source: Source) -> Option<CatalogRead> {
        let refresh = std::mem::take(&mut self.refresh_asked);
        let candidates: Vec<SessionSnapshot> =
            catalog::candidates(sessions).into_iter().cloned().collect();
        let now: Vec<&SessionSnapshot> = candidates.iter().collect();
        let before: Vec<&SessionSnapshot> = self.candidates.iter().collect();
        let source_changed = self.source.as_ref() != Some(&source);
        let wanted = catalog::wants_reread(&before, &now, source_changed, refresh);
        if source_changed {
            self.entries.clear();
        }
        self.entries = catalog::refreshed(&self.entries, &now);
        self.candidates = candidates;
        let claude_folders = source.claude.clone();
        self.source = Some(source);
        if !wanted {
            return None;
        }
        let (number, cancelled) = self.read.next();
        self.is_reading = !self.candidates.is_empty();
        self.is_reading.then(|| CatalogRead {
            number,
            cancelled,
            candidates: self.candidates.clone(),
            claude_folders,
        })
    }

    /// The read is over: its chats, each as it is now, unless a later read was asked for.
    pub fn finish_read(&mut self, found: &CatalogFound) -> bool {
        if found.number != self.read.number {
            return false;
        }
        let now: Vec<&SessionSnapshot> = self.candidates.iter().collect();
        self.entries = catalog::refreshed(&found.entries, &now);
        self.is_reading = false;
        true
    }

    /// The window closed: the reads stop, and what they brought is forgotten.
    pub fn close(&mut self) {
        self.read.next();
        self.profiles = Profiles {
            read: Generation {
                number: self.profiles.read.next().0,
                cancelled: Arc::default(),
            },
            ..Profiles::default()
        };
        self.opened += 1;
        self.entries.clear();
        self.candidates.clear();
        self.source = None;
        self.is_reading = false;
        self.choice.message = None;
    }

    pub fn choose_place(&mut self, index: usize) {
        if let Some(scope) = self.places.get(index) {
            self.choice.scope = Some(scope.clone());
        }
    }

    pub fn choose_filter(&mut self, index: usize) {
        if let Some(filter) = CatalogFilter::ALL.get(index) {
            self.choice.filter = *filter;
        }
    }

    pub fn search(&mut self, text: &str) {
        text.clone_into(&mut self.choice.search);
    }

    /// The chat drawn at `index`.
    pub fn chat_at(&self, index: usize) -> Option<&str> {
        self.chats.get(index).map(String::as_str)
    }

    /// Whether the window lists the chats waiting for a reply, whose click reaches a window
    /// rather than a link.
    pub fn shows_waiting_chats(&self) -> bool {
        self.choice.shows_waiting_chats()
    }

    /// The question a click on a chat of the catalog asks before anything is opened.
    pub fn open(&self, id: &str) -> Option<OpenChat> {
        let session = self.candidates.iter().find(|session| session.id() == id)?;
        Some(OpenChat {
            opened: self.opened,
            session: session.clone(),
            claude_folders: self.source.as_ref()?.claude.clone(),
        })
    }

    /// Whether the window that asked `chat` is still the one open.
    pub const fn still_open(&self, chat: &OpenChat) -> bool {
        self.opened == chat.opened
    }

    /// What the click came to: a chat no longer where it was leaves the list. `was_opened` says
    /// whether Windows took the link, and is `None` when there was none. A chat whose process has
    /// changed since the click was asked about under the old one: the answer is then the question
    /// to ask again, and the row stays meanwhile.
    pub fn finish_open(&mut self, chat: &OpenChat, was_opened: Option<bool>) -> Option<OpenChat> {
        match was_opened {
            Some(true) => {}
            Some(false) => self.choice.message = Some(NOT_OPENED.to_owned()),
            None => {
                let moved = self
                    .open(chat.session.id())
                    .filter(|now| now.session.agent_process_id != chat.session.agent_process_id);
                if moved.is_some() {
                    return moved;
                }
                self.entries.retain(|entry| entry.id() != chat.session.id());
                self.choice.message = Some(catalog::CHAT_GONE.to_owned());
                // A read started before the click may still name the chat, and would bring it back.
                self.ask_refresh();
            }
        }
        None
    }

    /// The read of the agents' quotas to start, when the page that shows them is open and what it
    /// reads has changed.
    pub fn due_profiles(&mut self, sessions: &[SessionSnapshot]) -> Option<ProfilesRead> {
        let source = self.source.as_ref()?;
        if self.choice.scope != Some(CatalogScope::Profiles) {
            self.profiles.leave();
            return None;
        }
        self.profiles.due(ProfilesAsked {
            folders: source.codex.clone(),
            labels: catalog::profile_sessions(sessions)
                .into_iter()
                .map(|session| session.transcript_label().to_owned())
                .collect(),
            reads_transcripts: source.reads_transcripts,
        })
    }

    pub fn finish_profiles(&mut self, found: ProfilesFound) -> bool {
        self.profiles.finish(found)
    }

    /// `Refresh` on the usage page: the transcripts are looked for from the start.
    pub fn reload_profiles(&mut self) {
        self.profiles.asked = None;
        self.profiles.indexes.clear();
    }

    /// Draws the window for `now`.
    pub fn draw(
        &mut self,
        window: &ProjectsWindow,
        sessions: &[SessionSnapshot],
        waiting: &WaitingChats,
        claude: Option<&AgentUsageLimits>,
        now: Moment,
    ) {
        window.set_places(ModelRc::from(self.models.places.clone()));
        window.set_chats(ModelRc::from(self.models.chats.clone()));
        window.set_profiles(ModelRc::from(self.models.profiles.clone()));
        self.draw_places(window);
        window.set_filter(position(
            CatalogFilter::ALL
                .iter()
                .position(|filter| *filter == self.choice.filter),
        ));
        if window.get_search() != self.choice.search.as_str() {
            window.set_search(self.choice.search.as_str().into());
        }
        let shows_profiles = self.choice.scope == Some(CatalogScope::Profiles);
        window.set_shows_profiles(shows_profiles);
        let lines = if shows_profiles {
            self.profile_lines(sessions, claude)
        } else {
            Vec::new()
        };
        replace(&self.models.profiles, lines);
        let (ids, lines, empty) = if self.choice.shows_waiting_chats() {
            self.waiting_lines(waiting)
        } else {
            self.catalog_lines(now)
        };
        self.chats = ids;
        replace(&self.models.chats, lines);
        window.set_empty_text(empty.into());
        let of_catalog = !self.choice.shows_waiting_chats();
        window.set_message(
            self.choice
                .message
                .as_deref()
                .filter(|_| of_catalog)
                .unwrap_or_default()
                .into(),
        );
        window.set_note(if of_catalog {
            catalog::note().into()
        } else {
            slint::SharedString::default()
        });
    }

    fn draw_places(&mut self, window: &ProjectsWindow) {
        let place = |title: &str, path: &str| ProjectPlace {
            title: title.into(),
            path: path.into(),
        };
        let mut scopes = vec![CatalogScope::Recent, CatalogScope::Profiles];
        let mut lines = vec![
            place(catalog::RECENT, ""),
            place(catalog::USAGE_PROFILES, ""),
        ];
        for copy in catalog::projects(&self.entries) {
            let name = Path::new(&copy.project).file_name().map_or_else(
                || copy.project.clone().into(),
                |name| name.to_string_lossy(),
            );
            lines.push(place(&name, &copy.project));
            scopes.push(CatalogScope::Project(copy.common_directory.clone()));
        }
        if catalog::has_unknown_project(&self.entries) {
            lines.push(place(catalog::UNKNOWN_PROJECT, ""));
            scopes.push(CatalogScope::Unknown);
        }
        // A project whose last chat went leaves nothing selected, as in Swift: the chats of a
        // scope that is gone are none.
        let selected = scopes
            .iter()
            .position(|scope| Some(scope) == self.choice.scope.as_ref());
        window.set_selected(position(selected));
        self.places = scopes;
        replace(&self.models.places, lines);
    }

    fn catalog_lines(&self, now: Moment) -> (Vec<String>, Vec<ChatLine>, &'static str) {
        let scope = self.choice.scope.clone().unwrap_or(CatalogScope::Recent);
        let shown = catalog::visible(
            &self.entries,
            &scope,
            self.choice.filter,
            &self.choice.search,
            now,
        );
        let ids = shown.iter().map(|entry| entry.id().to_owned()).collect();
        let lines = shown
            .into_iter()
            .map(|entry| ChatLine {
                title: catalog::title(&entry.session).into(),
                age: compact_elapsed_between(now, entry.session.last_observed_at).into(),
                heard_at: date_and_time_text(entry.session.last_observed_at).into(),
                detail: catalog::detail(entry).into(),
                ..ChatLine::default()
            })
            .collect();
        let empty = if self.is_reading {
            catalog::READING
        } else {
            waiting_chats::NO_MATCH
        };
        (ids, lines, empty)
    }

    fn waiting_lines(&self, waiting: &WaitingChats) -> (Vec<String>, Vec<ChatLine>, &'static str) {
        let shown = waiting.visible_rows(&self.choice.search, &self.entries);
        let ids = shown.iter().map(|row| row.id.clone()).collect();
        let lines = shown
            .into_iter()
            .map(|row| ChatLine {
                title: row.title.as_str().into(),
                detail: row.detail.as_str().into(),
                note: if waiting.unavailable_id() == Some(row.id.as_str()) {
                    waiting_chats::UNAVAILABLE.into()
                } else {
                    slint::SharedString::default()
                },
                resettable: row.can_reset_beacon,
                ..ChatLine::default()
            })
            .collect();
        (ids, lines, waiting.empty_text())
    }

    fn profile_lines(
        &self,
        sessions: &[SessionSnapshot],
        claude: Option<&AgentUsageLimits>,
    ) -> Vec<ProfileLine> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let line = |heading: &str, index: usize, folder: &Path| ProfileLine {
            heading: if index == 0 { heading } else { "" }.into(),
            path: folder.to_string_lossy().as_ref().into(),
            ..ProfileLine::default()
        };
        let claude_lines = source.claude.iter().enumerate().map(|(index, folder)| {
            let mut line = line("Claude", index, folder);
            let limits = claude.filter(|_| index == 0);
            if let Some(note) = profile_words::claude_note(index == 0, limits.is_some()) {
                line.note = note.into();
            } else if let Some(limits) = limits {
                put_reading(&mut line, limits);
            }
            line
        });
        let codex_lines = source.codex.iter().enumerate().map(|(index, folder)| {
            let mut line = line("Codex", index, folder);
            let status = profile_words::codex_status(
                source.reads_transcripts,
                self.profiles.found.get(folder),
                self.profiles.is_loading,
            );
            if let Some(note) = profile_words::codex_note(&status) {
                line.note = note.into();
            } else if let profile_words::CodexStatus::Found(usage) = status {
                put_reading(&mut line, &usage.limits);
                line.tokens = tokens_text(usage, sessions).unwrap_or_default().into();
            }
            line
        });
        claude_lines.chain(codex_lines).collect()
    }
}

/// What the usage page reads for: a change of any of it starts a new read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProfilesAsked {
    folders: Vec<PathBuf>,
    labels: BTreeSet<String>,
    reads_transcripts: bool,
}

/// The usage page's readings of the Codex folders.
#[derive(Default)]
struct Profiles {
    asked: Option<ProfilesAsked>,
    found: BTreeMap<PathBuf, CodexProfileUsage>,
    indexes: BTreeMap<PathBuf, CodexTranscriptIndex>,
    is_loading: bool,
    read: Generation,
}

/// One read of the Codex folders' quotas, for a thread to run.
pub struct ProfilesRead {
    number: u64,
    cancelled: Arc<AtomicBool>,
    folders: Vec<PathBuf>,
    labels: BTreeSet<String>,
    indexes: BTreeMap<PathBuf, CodexTranscriptIndex>,
}

/// What it found, and where the transcripts are for the next one.
pub struct ProfilesFound {
    number: u64,
    found: BTreeMap<PathBuf, CodexProfileUsage>,
    indexes: BTreeMap<PathBuf, CodexTranscriptIndex>,
}

impl ProfilesRead {
    pub fn run(self) -> ProfilesFound {
        let mut indexes = self.indexes;
        let mut found = BTreeMap::new();
        for folder in &self.folders {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let index = indexes.entry(folder.clone()).or_default();
            index.locate(&self.labels, folder, &self.cancelled);
            if let Some(usage) = index.latest_usage(&self.labels, &self.cancelled) {
                found.insert(folder.clone(), usage);
            }
        }
        ProfilesFound {
            number: self.number,
            found,
            indexes,
        }
    }
}

impl Profiles {
    fn due(&mut self, asked: ProfilesAsked) -> Option<ProfilesRead> {
        if self.asked.as_ref() == Some(&asked) {
            return None;
        }
        let (number, cancelled) = self.read.next();
        self.is_loading = asked.reads_transcripts;
        self.asked = Some(asked.clone());
        if !asked.reads_transcripts {
            self.found.clear();
            return None;
        }
        Some(ProfilesRead {
            number,
            cancelled,
            folders: asked.folders,
            labels: asked.labels,
            indexes: self.indexes.clone(),
        })
    }

    fn finish(&mut self, read: ProfilesFound) -> bool {
        if read.number != self.read.number {
            return false;
        }
        self.found = read.found;
        self.indexes = read.indexes;
        self.is_loading = false;
        true
    }

    /// Another page is shown: the page starts from nothing when it is opened again.
    fn leave(&mut self) {
        if self.asked.take().is_some() {
            self.read.next();
            self.found.clear();
            self.indexes.clear();
            self.is_loading = false;
        }
    }
}

fn put_reading(line: &mut ProfileLine, limits: &AgentUsageLimits) {
    line.observed = format!("Observed {}", date_and_time_text(limits.observed_at)).into();
    line.five_hours = window_text(profile_words::FIVE_HOURS, limits.five_hour.as_ref()).into();
    line.seven_days = window_text(profile_words::SEVEN_DAYS, limits.seven_day.as_ref()).into();
}

fn window_text(name: &str, window: Option<&UsageWindow>) -> String {
    let Some(window) = window else {
        return String::new();
    };
    let remaining = percent(profile_words::remaining_percent(window.used_percentage));
    let renewal = window.resets_at.map_or_else(
        || profile_words::RENEWAL_UNKNOWN.to_owned(),
        |at| format!("Renewal {}", date_and_time_text(at)),
    );
    format!("{name}  ·  {remaining}% remaining at reading  ·  {renewal}")
}

/// At most one decimal place, and none where it would be a zero.
fn percent(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}

/// The chat's own total beside its name, while the chat is still open.
fn tokens_text(usage: &CodexProfileUsage, sessions: &[SessionSnapshot]) -> Option<String> {
    let count = usage.chat_tokens?;
    let session = sessions.iter().find(|session| {
        session.source() == AgentSource::Codex && session.transcript_label() == usage.session_label
    })?;
    let name = session.title.as_deref().unwrap_or("the observed chat");
    Some(format!(
        "Tokens in {name} at this reading: {}",
        grouped(count)
    ))
}

/// A count with a comma between its thousands.
fn grouped(count: i64) -> String {
    let digits = count.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn position(index: Option<usize>) -> i32 {
    index
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// Makes `model` hold `lines`, touching only those that differ.
fn replace<T: Clone + PartialEq + 'static>(model: &VecModel<T>, lines: Vec<T>) {
    while model.row_count() > lines.len() {
        model.remove(model.row_count() - 1);
    }
    for (index, line) in lines.into_iter().enumerate() {
        match model.row_data(index) {
            Some(held) if held == line => {}
            Some(_) => model.set_row_data(index, line),
            None => model.push(line),
        }
    }
}

/// The window's fixed words.
pub fn label(window: &ProjectsWindow) {
    window.set_window_title(catalog::WINDOW_TITLE.into());
    window.set_projects_heading(catalog::PROJECTS.into());
    window.set_settings_text("Settings".into());
    window.set_refresh_text(profile_words::REFRESH.into());
    window.set_search_prompt(catalog::SEARCH_PROMPT.into());
    window.set_filters(ModelRc::new(VecModel::from(
        CatalogFilter::ALL
            .iter()
            .map(|filter| filter.name().into())
            .collect::<Vec<slint::SharedString>>(),
    )));
    window.set_reset_text(waiting_chats::RESET_BEACON_TITLE.into());
    window.set_profiles_title(profile_words::TITLE.into());
    window.set_profiles_note(profile_words::PROFILE_NOTE.into());
}

#[cfg(test)]
mod tests {
    use agent_watch_core::wire::SessionClientKind;

    use super::*;

    fn at(seconds: i64) -> Moment {
        Moment::from_unix_seconds(1_800_000_000 + seconds)
    }

    /// A Claude Desktop chat the window may list.
    fn chat(label: &str) -> SessionSnapshot {
        let id = SessionSnapshot::id_for(AgentSource::Claude, label);
        let mut session = SessionSnapshot::new(&id, AgentSource::Claude, 0, at(0));
        session.client_kind = Some(SessionClientKind::Desktop);
        session.agent_process_id = Some(4242);
        session
    }

    fn source() -> Source {
        Source {
            claude: vec![PathBuf::from(r"C:\h\.claude")],
            codex: vec![PathBuf::from(r"C:\h\.codex")],
            reads_transcripts: true,
        }
    }

    fn found(read: &CatalogRead) -> CatalogFound {
        CatalogFound {
            number: read.number,
            entries: read
                .candidates
                .iter()
                .map(|session| CatalogEntry {
                    session: session.clone(),
                    copy: None,
                })
                .collect(),
        }
    }

    #[test]
    fn the_disk_is_read_for_a_new_chat_and_when_asked_not_for_every_event() {
        let mut projects = Projects::default();
        let mut first = chat("one");
        let read = projects
            .update(std::slice::from_ref(&first), source())
            .unwrap();
        assert!(projects.is_reading);
        assert!(projects.finish_read(&found(&read)));
        first.last_observed_at = at(5);
        assert!(
            projects
                .update(std::slice::from_ref(&first), source())
                .is_none()
        );
        // The chat found before is shown as it is now.
        assert_eq!(projects.entries[0].session.last_observed_at, at(5));
        projects.ask_refresh();
        assert!(
            projects
                .update(std::slice::from_ref(&first), source())
                .is_some()
        );
        assert!(
            projects
                .update(std::slice::from_ref(&first), source())
                .is_none()
        );
        assert!(projects.update(&[first, chat("two")], source()).is_some());
    }

    #[test]
    fn a_later_read_stops_the_earlier_one_and_drops_its_answer() {
        let mut projects = Projects::default();
        let early = projects.update(&[chat("one")], source()).unwrap();
        let late = projects
            .update(&[chat("one"), chat("two")], source())
            .unwrap();
        assert!(early.cancelled.load(Ordering::Relaxed));
        assert!(!late.cancelled.load(Ordering::Relaxed));
        assert!(!projects.finish_read(&found(&early)));
        assert!(projects.is_reading);
        assert!(projects.finish_read(&found(&late)));
        assert_eq!(projects.entries.len(), 2);
    }

    #[test]
    fn with_no_chat_nothing_is_read() {
        let mut projects = Projects::default();
        let mut terminal = chat("one");
        terminal.client_kind = Some(SessionClientKind::Cli);
        assert!(projects.update(&[terminal], source()).is_none());
        assert!(!projects.is_reading);
    }

    #[test]
    fn a_chat_that_is_gone_leaves_the_list_and_says_so() {
        let mut projects = Projects::default();
        let read = projects
            .update(&[chat("one"), chat("two")], source())
            .unwrap();
        projects.finish_read(&found(&read));
        let id = chat("one").id().to_owned();
        let click = projects.open(&id).unwrap();
        assert!(projects.finish_open(&click, Some(false)).is_none());
        assert_eq!(projects.choice.message.as_deref(), Some(NOT_OPENED));
        assert!(projects.finish_open(&click, None).is_none());
        assert_eq!(projects.choice.message.as_deref(), Some(catalog::CHAT_GONE));
        assert_eq!(projects.entries.len(), 1);
        assert_eq!(projects.entries[0].id(), chat("two").id());
    }

    #[test]
    fn a_chat_under_a_new_process_since_the_click_is_looked_for_again() {
        let mut projects = Projects::default();
        let mut moved = chat("one");
        let read = projects
            .update(std::slice::from_ref(&moved), source())
            .unwrap();
        projects.finish_read(&found(&read));
        let click = projects.open(moved.id()).unwrap();
        moved.agent_process_id = Some(5353);
        projects.update(&[moved], source());

        let again = projects.finish_open(&click, None).expect("asked again");
        assert_eq!(again.session.agent_process_id, Some(5353));
        assert_eq!(projects.entries.len(), 1);
        assert_eq!(projects.choice.message, None);
        // Not found under the new process either, it is gone.
        assert!(projects.finish_open(&again, None).is_none());
        assert!(projects.entries.is_empty());
    }

    #[test]
    fn a_read_under_way_does_not_bring_back_a_chat_that_is_gone() {
        let mut projects = Projects::default();
        let chats = [chat("one"), chat("two")];
        let read = projects.update(&chats, source()).unwrap();
        projects.finish_read(&found(&read));
        projects.ask_refresh();
        let early = projects.update(&chats, source()).unwrap();
        let click = projects.open(chats[0].id()).unwrap();
        assert!(projects.finish_open(&click, None).is_none());
        assert!(projects.update(&chats, source()).is_some());
        assert!(!projects.finish_read(&found(&early)));
        assert_eq!(projects.entries.len(), 1);
        assert_eq!(projects.choice.message.as_deref(), Some(catalog::CHAT_GONE));
    }

    #[test]
    fn a_reread_keeps_a_click_and_closing_the_window_drops_it() {
        let mut projects = Projects::default();
        projects.update(&[chat("one")], source());
        let click = projects.open(chat("one").id()).unwrap();
        projects.ask_refresh();
        projects.update(&[chat("one")], source());
        assert!(projects.still_open(&click));
        projects.close();
        assert!(!projects.still_open(&click));
        assert!(projects.entries.is_empty() && projects.source.is_none());
    }

    #[test]
    fn the_quotas_are_read_once_per_question_and_only_on_their_page() {
        let mut projects = Projects::default();
        projects.update(&[], source());
        assert!(projects.due_profiles(&[]).is_none());
        projects.choice.scope = Some(CatalogScope::Profiles);
        let read = projects.due_profiles(&[]).unwrap();
        assert!(projects.due_profiles(&[]).is_none());
        assert!(projects.profiles.is_loading);
        assert!(projects.finish_profiles(read.run()));
        assert!(!projects.profiles.is_loading);
        projects.reload_profiles();
        assert!(projects.due_profiles(&[]).is_some());
        projects.choice.scope = Some(CatalogScope::Recent);
        assert!(projects.due_profiles(&[]).is_none());
        assert!(projects.profiles.asked.is_none());
    }

    #[test]
    fn transcripts_switched_off_read_no_quota() {
        let mut projects = Projects::default();
        let off = Source {
            reads_transcripts: false,
            ..source()
        };
        projects.update(&[], off);
        projects.choice.scope = Some(CatalogScope::Profiles);
        assert!(projects.due_profiles(&[]).is_none());
        let lines = projects.profile_lines(&[], None);
        assert_eq!(
            lines[1].note,
            "Transcript reading is off in General settings."
        );
        assert_eq!(
            (lines[0].heading.as_str(), lines[1].heading.as_str()),
            ("Claude", "Codex")
        );
    }

    #[test]
    fn figures_are_written_short_and_grouped() {
        assert_eq!(percent(57.5), "57.5");
        assert_eq!(percent(100.0), "100");
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn a_list_changes_only_the_lines_that_differ() {
        let model = VecModel::from(vec![1, 2, 3]);
        replace(&model, vec![1, 5]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5]);
        replace(&model, vec![1, 5, 7]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5, 7]);
    }
}
