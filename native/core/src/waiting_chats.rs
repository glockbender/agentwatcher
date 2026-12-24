//! The chats waiting for a reply, as the waiting beacon's list shows them: which, in what
//! order, what a search leaves, and which chat could not be opened.
//!
//! Opening a chat and resetting a beacon are the caller's: it is handed the identifier and
//! answers whether a window came forward.

use crate::project_catalog::CatalogEntry;
use crate::session::SessionSnapshot;
use crate::text::canonically_equal;
use crate::text::{contains_ignoring_case, trimmed};
use crate::wire::AgentSource;

/// What the list says when no chat waits.
pub const NOTHING_WAITING: &str = "All caught up. No chats are waiting for a reply.";

/// What the list says when chats wait and the search leaves none.
pub const NO_MATCH: &str = "No matching chats";

/// What a chat says under its name once a click on it brought nothing forward.
pub const UNAVAILABLE: &str = "Couldn’t open this chat. Open it in its app or try again.";

/// The menu item that resets a Codex chat's beacon.
pub const RESET_BEACON_TITLE: &str = "Reset Beacon";

/// The same item in the beacon's own menu while no chat's wait may be reset; it is then disabled.
pub const NOTHING_TO_RESET_TITLE: &str = "Reset Beacon: No Codex Questions";

/// One chat in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingChat {
    pub id: String,
    /// The chat's name, its project's, or `Chat` and the last eight characters of its
    /// identifier.
    pub title: String,
    /// The agent, the project unless it is already the title, and the branch, joined by ` · `.
    pub detail: String,
    /// Whether the chat waits on a question Codex asked while it kept working — the one kind
    /// of wait a person may clear by hand.
    pub can_reset_beacon: bool,
}

impl WaitingChat {
    pub fn new(session: &SessionSnapshot) -> Self {
        let title = session
            .title
            .clone()
            .or_else(|| session.project_name.clone())
            .unwrap_or_else(|| {
                let tail: String = session.id().chars().rev().take(8).collect();
                format!("Chat {}", tail.chars().rev().collect::<String>())
            });
        let agent = session.source().short_name();
        // Swift compares the two as `String`s, which holds canonically equal spellings equal: a
        // folder name and a title a model wrote may spell one name composed and decomposed.
        let project = session
            .project_name
            .as_deref()
            .filter(|project| !canonically_equal(project, &title));
        let detail = [Some(agent), project, session.git_branch.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let can_reset_beacon =
            session.source() == AgentSource::Codex && session.has_open_codex_question();
        Self {
            id: session.id().to_owned(),
            title,
            detail,
            can_reset_beacon,
        }
    }
}

/// The list and the chat a click could not open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WaitingChats {
    rows: Vec<WaitingChat>,
    unavailable_id: Option<String>,
}

impl WaitingChats {
    pub fn rows(&self) -> &[WaitingChat] {
        &self.rows
    }

    /// The chat a click brought nothing forward for, while it is still listed.
    pub fn unavailable_id(&self) -> Option<&str> {
        self.unavailable_id.as_deref()
    }

    /// The list for `sessions`: every one that needs a reply and is not a headless run, the
    /// most recently heard first, then by identifier. Answers whether the list changed; a chat
    /// that leaves takes its "could not open" with it.
    pub fn update(&mut self, sessions: &[SessionSnapshot]) -> bool {
        let mut waiting: Vec<&SessionSnapshot> = sessions
            .iter()
            .filter(|session| session.needs_user_reply() && !session.is_headless_run())
            .collect();
        waiting.sort_by(|left, right| {
            right
                .last_observed_at
                .cmp(&left.last_observed_at)
                .then_with(|| left.id().cmp(right.id()))
        });
        let waiting: Vec<WaitingChat> = waiting.into_iter().map(WaitingChat::new).collect();
        if waiting == self.rows {
            return false;
        }
        self.rows = waiting;
        if let Some(unavailable) = &self.unavailable_id
            && !self.rows.iter().any(|row| &row.id == unavailable)
        {
            self.unavailable_id = None;
        }
        true
    }

    /// The chats a search leaves: those whose name or detail holds it, ignoring case, and those
    /// whose entry in the catalog matches it — so a chat is found by its working copy's path too.
    /// The whole list is searched, not the catalog's first twenty.
    pub fn visible_rows(
        &self,
        search: &str,
        project_entries: &[CatalogEntry],
    ) -> Vec<&WaitingChat> {
        let needle = trimmed(search);
        if needle.is_empty() {
            return self.rows.iter().collect();
        }
        let project_matches: Vec<&str> = project_entries
            .iter()
            .filter(|entry| entry.matches_search(needle))
            .map(CatalogEntry::id)
            .collect();
        self.rows
            .iter()
            .filter(|row| {
                project_matches.contains(&row.id.as_str())
                    || contains_ignoring_case(&row.title, needle)
                    || contains_ignoring_case(&row.detail, needle)
            })
            .collect()
    }

    /// What the list says when `visible_rows` left nothing.
    pub fn empty_text(&self) -> &'static str {
        if self.rows.is_empty() {
            NOTHING_WAITING
        } else {
            NO_MATCH
        }
    }

    /// Opens a listed chat with `focus`, which answers whether a window came forward. One that
    /// did not is remembered until a click on it works or it leaves the list.
    pub fn open(&mut self, id: &str, focus: impl FnOnce(&str) -> bool) {
        if !self.rows.iter().any(|row| row.id == id) {
            return;
        }
        self.unavailable_id = if focus(id) { None } else { Some(id.to_owned()) };
    }

    /// The chats the beacon's own menu resets at once: every one whose wait may be reset. Other
    /// waits stay, and the beacon with them.
    pub fn resettable_ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| row.can_reset_beacon)
            .map(|row| row.id.clone())
            .collect()
    }

    /// The title of the reset in the beacon's own menu, and whether it may be chosen.
    pub fn reset_item(&self) -> (&'static str, bool) {
        if self.rows.iter().any(|row| row.can_reset_beacon) {
            (RESET_BEACON_TITLE, true)
        } else {
            (NOTHING_TO_RESET_TITLE, false)
        }
    }

    /// Resets a listed chat's beacon with `reset`, when its wait is one that may be reset.
    pub fn reset_beacon(&self, id: &str, reset: impl FnOnce(&str)) {
        if self
            .rows
            .iter()
            .any(|row| row.id == id && row.can_reset_beacon)
        {
            reset(id);
        }
    }
}
