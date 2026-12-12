//! The waiting chats, against what the Swift app's `WaitingChatsModel` lists and finds:
//! `Fixtures/WaitingChats/list.json`, recorded by `WaitingChatsFixtureTests`.

use std::path::PathBuf;

use agent_watch_core::memory_files::read_session_memory;
use agent_watch_core::project_catalog::{CatalogEntry, GitWorkingCopy};
use agent_watch_core::waiting_chats::WaitingChats;
use serde_json::Value;

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("no {key} in {value}"))
}

#[test]
fn the_list_and_every_search_are_as_in_swift() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Fixtures/WaitingChats/list.json");
    let bytes = std::fs::read(path).expect("the fixture");
    let recording: Value = serde_json::from_slice(&bytes).expect("JSON");
    let sessions = read_session_memory(&bytes).sessions;
    assert_eq!(sessions.len(), 12, "every session the fixture holds reads");

    let mut chats = WaitingChats::default();
    chats.update(&sessions);
    let rows: Vec<Value> = chats
        .rows()
        .iter()
        .map(|row| {
            serde_json::json!({
                "id": row.id, "title": row.title, "detail": row.detail,
                "canResetBeacon": row.can_reset_beacon,
            })
        })
        .collect();
    assert_eq!(Value::Array(rows), recording["rows"]);

    let entries: Vec<CatalogEntry> = recording["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|entry| CatalogEntry {
            session: sessions
                .iter()
                .find(|session| session.id() == text(entry, "id"))
                .expect("the entry's session")
                .clone(),
            copy: (!entry["copy"].is_null()).then(|| GitWorkingCopy {
                common_directory: text(&entry["copy"], "commonDirectory").to_owned(),
                root: text(&entry["copy"], "root").to_owned(),
                project: text(&entry["copy"], "project").to_owned(),
            }),
        })
        .collect();
    for search in recording["searches"].as_array().expect("searches") {
        let needle = text(search, "search");
        let found: Vec<&str> = chats
            .visible_rows(needle, &entries)
            .into_iter()
            .map(|row| row.id.as_str())
            .collect();
        let recorded: Vec<&str> = search["ids"]
            .as_array()
            .expect("ids")
            .iter()
            .map(|id| id.as_str().expect("id"))
            .collect();
        assert_eq!(found, recorded, "{needle:?}");
    }
}
