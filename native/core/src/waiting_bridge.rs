//! The waiting chats over the bridge (`waitingRows`, `waitingSearch`): the sessions go over as
//! the app keeps them, and the list and what a search leaves come back.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::memory_files::SessionRecord;
use crate::project_catalog::{CatalogEntry, GitWorkingCopy};
use crate::session::SessionSnapshot;
use crate::waiting_chats::WaitingChats;

/// A chat in the window's catalog: the session, and its working copy when the window found one.
#[derive(Deserialize)]
pub(crate) struct Entry {
    session: Value,
    #[serde(default)]
    copy: Option<Copy>,
}

/// Paths as the shell wrote them (`project_catalog::GitWorkingCopy`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Copy {
    common_directory: String,
    root: String,
    project: String,
}

impl Entry {
    /// The entry as the catalog keeps it, or `None` when its session cannot be read.
    pub(crate) fn catalog_entry(self) -> Option<CatalogEntry> {
        Some(CatalogEntry {
            session: SessionRecord::deserialize(&self.session).ok()?.snapshot()?,
            copy: self.copy.map(|copy| GitWorkingCopy {
                common_directory: copy.common_directory,
                root: copy.root,
                project: copy.project,
            }),
        })
    }
}

/// The catalog's entries, or `None` when any of them cannot be read.
pub(crate) fn catalog_entries(entries: Vec<Entry>) -> Option<Vec<CatalogEntry>> {
    entries.into_iter().map(Entry::catalog_entry).collect()
}

/// The sessions, or `None` when any of them cannot be read: a list short of one chat would be
/// a wrong answer, not a smaller one.
fn sessions(records: &[Value]) -> Option<Vec<SessionSnapshot>> {
    records
        .iter()
        .map(|record| SessionRecord::deserialize(record).ok()?.snapshot())
        .collect()
}

fn listed(records: &[Value]) -> Option<WaitingChats> {
    let mut chats = WaitingChats::default();
    chats.update(&sessions(records)?);
    Some(chats)
}

/// Each waiting chat in order: `{id, title, detail, canResetBeacon}`.
pub(crate) fn rows(records: &[Value]) -> Option<Value> {
    let chats = listed(records)?;
    Some(Value::Array(
        chats
            .rows()
            .iter()
            .map(|row| {
                json!({
                    "id": row.id, "title": row.title, "detail": row.detail,
                    "canResetBeacon": row.can_reset_beacon,
                })
            })
            .collect(),
    ))
}

/// The identifiers of the chats `search` leaves, in the list's order.
pub(crate) fn search(records: &[Value], search: &str, entries: Vec<Entry>) -> Option<Value> {
    let chats = listed(records)?;
    let entries = catalog_entries(entries)?;
    Some(Value::Array(
        chats
            .visible_rows(search, &entries)
            .into_iter()
            .map(|row| Value::String(row.id.clone()))
            .collect(),
    ))
}
