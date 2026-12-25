//! The chats the Projects & Recent window lists: which of them a scope, a filter and a search
//! leave, in what order, and when the window is worth reading the disk again.
//!
//! Where each chat is — the working copy its folder belongs to, the link that opens it — is the
//! caller's to find; it arrives in a `CatalogEntry`. So does the moment the window is drawn at.

use std::collections::BTreeSet;

use crate::freshness::{self, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER, SessionFreshness};
use crate::session::{SessionPhase, SessionSnapshot};
use crate::spelling::spelled;
use crate::text::{contains_ignoring_case, trimmed};
use crate::theme::phase_settings_name;
use crate::time::Moment;
use crate::wire::AgentSource;
use crate::working_copies::is_project_candidate;

/// The Git working copy a chat's folder belongs to, as the caller spells its paths: the
/// repository's shared Git folder, the working copy's top, and the project — the folder that
/// holds the Git folder, or the Git folder itself when it is not called `.git`
/// (`working_copies::project_folder`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitWorkingCopy {
    pub common_directory: String,
    pub root: String,
    pub project: String,
}

/// One chat the window can list.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub session: SessionSnapshot,
    /// `None` when its folder is no Git working copy, or the window has not found out yet.
    pub copy: Option<GitWorkingCopy>,
}

impl CatalogEntry {
    pub fn id(&self) -> &str {
        self.session.id()
    }

    /// Whether `needle` appears, ignoring case, in the chat's name, project, branch, agent or
    /// either path of its working copy.
    pub fn matches_search(&self, needle: &str) -> bool {
        let session = &self.session;
        [
            session.title.as_deref(),
            session.project_name.as_deref(),
            session.git_branch.as_deref(),
            Some(session.source().name()),
            self.copy.as_ref().map(|copy| copy.root.as_str()),
            self.copy.as_ref().map(|copy| copy.project.as_str()),
        ]
        .into_iter()
        .flatten()
        .any(|field| contains_ignoring_case(field, needle))
    }
}

spelled! {
    /// Which chats the window shows, named as its picker names them.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum CatalogFilter {
        All = "All",
        Working = "Working",
        Waiting = "Waiting for you",
        Quiet = "No recent activity",
    }
}

impl CatalogFilter {
    /// Whether a chat passes at `now`. Waiting is the waiting chats' own test, so a Codex
    /// question counts in both.
    pub fn includes(self, session: &SessionSnapshot, now: Moment) -> bool {
        match self {
            Self::All => true,
            Self::Working => session.phase.claims_work(),
            Self::Waiting => session.needs_user_reply(),
            Self::Quiet => {
                freshness::evaluate(session, now, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER)
                    == SessionFreshness::NoRecentActivity
            }
        }
    }
}

/// What part of the window's sidebar is chosen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CatalogScope {
    /// The newest chats of every project, at most `RECENT_LIMIT`.
    Recent,
    /// The chats of one repository, named by its shared Git folder.
    Project(String),
    /// The chats whose folder is no known working copy.
    Unknown,
    /// The page of Codex profiles, which lists no chats.
    Profiles,
}

/// How many chats Recent shows.
pub const RECENT_LIMIT: usize = 20;

/// The chats a scope, a filter and a search leave, in the order they are listed: finished
/// turns below the rest, the most recently heard first, then by identifier. Recent stops at
/// `RECENT_LIMIT`, after the filter, so a filter never empties a list that has matches further
/// down. The search ignores the spaces and line breaks around it.
pub fn visible<'a>(
    entries: &'a [CatalogEntry],
    scope: &CatalogScope,
    filter: CatalogFilter,
    search: &str,
    now: Moment,
) -> Vec<&'a CatalogEntry> {
    let needle = trimmed(search);
    let mut matched: Vec<&CatalogEntry> = entries
        .iter()
        .filter(|entry| match scope {
            CatalogScope::Project(id) => {
                entry.copy.as_ref().map(|copy| &copy.common_directory) == Some(id)
            }
            CatalogScope::Unknown => entry.copy.is_none(),
            CatalogScope::Recent | CatalogScope::Profiles => true,
        })
        .filter(|entry| {
            filter.includes(&entry.session, now)
                && (needle.is_empty() || entry.matches_search(needle))
        })
        .collect();
    matched.sort_by(|left, right| {
        let (left, right) = (&left.session, &right.session);
        let finished = |session: &SessionSnapshot| session.phase == SessionPhase::Completed;
        finished(left)
            .cmp(&finished(right))
            .then_with(|| right.last_observed_at.cmp(&left.last_observed_at))
            .then_with(|| left.id().cmp(right.id()))
    });
    if *scope == CatalogScope::Recent {
        matched.truncate(RECENT_LIMIT);
    }
    matched
}

pub const WINDOW_TITLE: &str = "Projects & Recent";
pub const RECENT: &str = "Recent";
pub const USAGE_PROFILES: &str = "Usage profiles";
pub const PROJECTS: &str = "Projects";
/// The chats of no known working copy, in the sidebar and in a chat's own line.
pub const UNKNOWN_PROJECT: &str = "Unknown project";
pub const SEARCH_PROMPT: &str = "Search chats, projects or branches";
/// What stands in place of the list while the first read of the disk runs.
pub const READING: &str = "Reading projects…";

/// What the window lists, said under the list.
pub fn note() -> String {
    format!(
        "Observed desktop chats with a verified link. Recent shows up to {RECENT_LIMIT}. Closed chats are excluded."
    )
}

/// The projects the sidebar lists: each repository once, by its shared Git folder, in the order
/// of the projects' paths.
pub fn projects(entries: &[CatalogEntry]) -> Vec<&GitWorkingCopy> {
    projects_of(entries.iter().filter_map(|entry| entry.copy.as_ref()))
}

/// `projects` for the working copies alone.
pub fn projects_of<'a>(
    copies: impl IntoIterator<Item = &'a GitWorkingCopy>,
) -> Vec<&'a GitWorkingCopy> {
    let mut seen = BTreeSet::new();
    let mut projects: Vec<&GitWorkingCopy> = copies
        .into_iter()
        .filter(|copy| seen.insert(copy.common_directory.as_str()))
        .collect();
    projects.sort_by(|left, right| left.project.cmp(&right.project));
    projects
}

/// Whether the sidebar has a line for the chats of no known project.
pub fn has_unknown_project(entries: &[CatalogEntry]) -> bool {
    entries.iter().any(|entry| entry.copy.is_none())
}

/// A chat's name in the list.
pub fn title(session: &SessionSnapshot) -> &str {
    session.title.as_deref().unwrap_or("Untitled chat")
}

/// The line under a chat's name: the agent, the state as the settings name it, the work started
/// last, the branch and the working copy, joined by ` · `. Of works started at one moment the
/// first listed is named.
pub fn detail(entry: &CatalogEntry) -> String {
    let session = &entry.session;
    let agent = session.source().short_name();
    let work = session
        .activities
        .iter()
        .rev()
        .max_by_key(|activity| activity.started_at)
        .map(|activity| activity.kind.name());
    let copy = entry
        .copy
        .as_ref()
        .map_or(UNKNOWN_PROJECT, |copy| copy.root.as_str());
    [
        Some(agent),
        Some(phase_settings_name(session.phase)),
        work,
        session.git_branch.as_deref(),
        Some(copy),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}
/// What the window has chosen: the sidebar, the filter, the search and the message about the
/// last chat it could not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogChoice {
    /// `None` while the sidebar has nothing selected, which reads as Recent.
    pub scope: Option<CatalogScope>,
    pub filter: CatalogFilter,
    pub search: String,
    pub message: Option<String>,
}

impl Default for CatalogChoice {
    fn default() -> Self {
        Self {
            scope: Some(CatalogScope::Recent),
            filter: CatalogFilter::All,
            search: String::new(),
            message: None,
        }
    }
}

impl CatalogChoice {
    /// Recent with `filter`, as the menu and the widget open the window: an old search and an
    /// old message go.
    pub fn show_recent(&mut self, filter: CatalogFilter) {
        self.scope = Some(CatalogScope::Recent);
        self.filter = filter;
        self.search.clear();
        self.message = None;
    }

    /// Whether the window shows the waiting chats' own list rather than its catalog: Recent,
    /// filtered to the waiting.
    pub fn shows_waiting_chats(&self) -> bool {
        matches!(self.scope, None | Some(CatalogScope::Recent))
            && self.filter == CatalogFilter::Waiting
    }
}

/// What the window says when a chat it listed is no longer where its link pointed.
pub const CHAT_GONE: &str = "This chat is no longer available in its desktop app.";

/// What a click on a chat that is no longer where its link pointed comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissedChat {
    /// The chat came back under another process while the old one was looked for: the same click
    /// is asked about again, and the row stays meanwhile.
    AskAgain,
    /// The chat leaves the list and the window says `CHAT_GONE`. `reread` finds the chats on
    /// disk again.
    Gone { reread: bool },
}

/// What a click on `clicked`, not found on disk, comes to when the window has the chat as `now`.
/// `read_may_be_older` says that a reading of the disk is under way or was made since the click: it
/// may name the chat from before it went and bring it back.
pub fn missed(
    clicked: &SessionSnapshot,
    now: Option<&SessionSnapshot>,
    read_may_be_older: bool,
) -> MissedChat {
    if now.is_some_and(|now| now.living_process_id() != clicked.living_process_id()) {
        MissedChat::AskAgain
    } else {
        MissedChat::Gone {
            reread: read_may_be_older,
        }
    }
}

/// The sessions the window may list: chats in a desktop client that are still open and a
/// person's own (`working_copies::is_project_candidate`), by identifier.
pub fn candidates(sessions: &[SessionSnapshot]) -> Vec<&SessionSnapshot> {
    let mut candidates: Vec<&SessionSnapshot> = sessions
        .iter()
        .filter(|session| is_project_candidate(session))
        .collect();
    candidates.sort_by(|left, right| left.id().cmp(right.id()));
    candidates
}

/// The sessions the window's profile page counts: Codex threads not closed.
pub fn profile_sessions(sessions: &[SessionSnapshot]) -> Vec<&SessionSnapshot> {
    sessions
        .iter()
        .filter(|session| {
            session.source() == AgentSource::Codex && session.phase != SessionPhase::SessionClosed
        })
        .collect()
}

/// Whether the window should find its chats on disk again. A change of phase or name is cheap
/// and needs no reading; a new chat, one gone, or one whose transcript, process, project or
/// branch changed does — and so does a change of where it reads (`source_changed`) or a refresh
/// somebody asked for.
pub fn wants_reread(
    previous: &[&SessionSnapshot],
    candidates: &[&SessionSnapshot],
    source_changed: bool,
    refresh: bool,
) -> bool {
    let same = |left: &SessionSnapshot, right: &SessionSnapshot| {
        left.id() == right.id()
            && left.transcript_label() == right.transcript_label()
            && left.living_process_id() == right.living_process_id()
            && left.project_name == right.project_name
            && left.git_branch == right.git_branch
    };
    let same_identities = previous.len() == candidates.len()
        && previous
            .iter()
            .zip(candidates)
            .all(|(left, right)| same(left, right));
    refresh || source_changed || !same_identities
}

/// The entries found before, each with its chat as it is now: a chat no longer among
/// `candidates` goes, and the working copy found for the rest stays.
pub fn refreshed(entries: &[CatalogEntry], candidates: &[&SessionSnapshot]) -> Vec<CatalogEntry> {
    entries
        .iter()
        .filter_map(|entry| {
            let session = candidates
                .iter()
                .find(|session| session.id() == entry.id())?;
            Some(CatalogEntry {
                session: (*session).clone(),
                copy: entry.copy.clone(),
            })
        })
        .collect()
}

spelled! {
    /// A page of the app a link names: `agentwatch://projects`, and `agentwatch-dev://` for a
    /// development copy.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum WatchDestination {
        Projects = "projects",
        Waiting = "waiting",
        Settings = "settings",
    }
}

impl WatchDestination {
    /// The page `link` names, when it is exactly one of the three for this kind of copy:
    /// nothing after the name, before it or around it.
    pub fn from_link(link: &str, development: bool) -> Option<Self> {
        let prefix = if development {
            "agentwatch-dev://"
        } else {
            "agentwatch://"
        };
        Self::named(link.strip_prefix(prefix)?)
    }
}
