//! The Projects & Recent window, against what the Swift app lists and opens:
//! `Fixtures/Catalog/catalog.json`, recorded by `CatalogFixtureTests`.

use agent_watch_core::memory_files::read_session_memory;
use agent_watch_core::project_catalog::{
    self, CatalogEntry, CatalogFilter, CatalogScope, GitWorkingCopy, MissedChat, WatchDestination,
    missed,
};
use agent_watch_core::time::Moment;
use agent_watch_core::{AgentSource, SessionSnapshot};
use serde_json::Value;

/// Seconds from 1970 to 2001, where Swift's dates count from.
const REFERENCE_DATE: f64 = 978_307_200.0;

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("no {key} in {value}"))
}

fn ids(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("ids")
        .iter()
        .map(|id| id.as_str().expect("id"))
        .collect()
}

#[test]
fn every_list_and_link_is_as_in_swift() {
    let path = crate::support::fixture("Catalog/catalog.json");
    let bytes = std::fs::read(path).expect("the fixture");
    let recording: Value = serde_json::from_slice(&bytes).expect("JSON");
    let sessions = read_session_memory(&bytes).sessions;
    assert_eq!(sessions.len(), 38, "every session the fixture holds reads");
    let now = Moment::from_unix_milliseconds(
        (recording["now"].as_f64().expect("now") + REFERENCE_DATE) * 1000.0,
    )
    .expect("a moment");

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
    for case in recording["visible"].as_array().expect("visible") {
        let scope = match text(&case["scope"], "kind") {
            "recent" => CatalogScope::Recent,
            "project" => CatalogScope::Project(text(&case["scope"], "commonDirectory").to_owned()),
            "unknown" => CatalogScope::Unknown,
            "profiles" => CatalogScope::Profiles,
            other => panic!("a scope this test does not know: {other}"),
        };
        let filter = CatalogFilter::named(text(case, "filter")).expect("a filter");
        let search = text(case, "search");
        let found: Vec<&str> = project_catalog::visible(&entries, &scope, filter, search, now)
            .into_iter()
            .map(CatalogEntry::id)
            .collect();
        assert_eq!(found, ids(&case["ids"]), "{scope:?} {filter:?} {search:?}");
    }

    let candidates: Vec<&str> = project_catalog::candidates(&sessions)
        .into_iter()
        .map(SessionSnapshot::id)
        .collect();
    assert_eq!(candidates, ids(&recording["candidates"]));
    let profiles: Vec<&str> = project_catalog::profile_sessions(&sessions)
        .into_iter()
        .map(SessionSnapshot::id)
        .collect();
    assert_eq!(profiles, ids(&recording["profileSessions"]));

    for case in recording["destinations"].as_array().expect("destinations") {
        let link = text(case, "link");
        let development = case["development"].as_bool().expect("development");
        assert_eq!(
            WatchDestination::from_link(link, development).map(WatchDestination::name),
            case["destination"].as_str(),
            "{link} {development}"
        );
    }
}

/// Only the Mac app asks this one so far, so it is not in the recording.
#[test]
fn a_chat_that_came_back_under_another_process_is_asked_about_again() {
    let chat = |process_id| {
        let mut chat = SessionSnapshot::new(
            "claude:a",
            AgentSource::Claude,
            0,
            crate::support::moment(0),
        );
        chat.agent_process_id = Some(process_id);
        chat
    };
    assert_eq!(missed(&chat(7), Some(&chat(8)), true), MissedChat::AskAgain);
    for reread in [false, true] {
        let gone = MissedChat::Gone { reread };
        assert_eq!(missed(&chat(7), Some(&chat(7)), reread), gone);
        assert_eq!(missed(&chat(7), None, reread), gone);
    }
}
