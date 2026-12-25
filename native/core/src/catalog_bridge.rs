//! The Projects & Recent window over the bridge (`catalogVisible`, `catalogRule`,
//! `watchDestination`): the chats a scope, a filter and a search leave, what a change of the
//! sessions means to the window, its words, and the page an `agentwatch://` link names.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::project_catalog::{
    self, CatalogChoice, CatalogFilter, CatalogScope, GitWorkingCopy, MissedChat, WatchDestination,
};
use crate::session::SessionSnapshot;
use crate::time::Moment;
use crate::usage_profiles;
use crate::waiting_beacon;
use crate::waiting_bridge::{Copy, Entry, catalog_entries, sessions};
use crate::waiting_chats;

/// The part of the sidebar chosen, as the shell names it.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Scope {
    Recent,
    #[serde(rename_all = "camelCase")]
    Project {
        common_directory: String,
    },
    Unknown,
    Profiles,
}

impl From<Scope> for CatalogScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::Recent => Self::Recent,
            Scope::Project { common_directory } => Self::Project(common_directory),
            Scope::Unknown => Self::Unknown,
            Scope::Profiles => Self::Profiles,
        }
    }
}

/// Everything about the window that is not one list of chats.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The words of the window, of the waiting chats' list and of the beacon.
    Words,
    /// What the window keeps of `sessions` after listing `previous`, answered as `{candidates,
    /// profileSessions, reread}`, the first two as identifiers.
    #[serde(rename_all = "camelCase")]
    Update {
        previous: Vec<Value>,
        sessions: Vec<Value>,
        source_changed: bool,
        refresh: bool,
    },
    /// Whether the window shows the waiting chats' own list rather than its catalog. `scope` is
    /// `null` while the sidebar has nothing selected.
    ShowsWaitingChats {
        scope: Option<Scope>,
        filter: String,
    },
    /// What a click on `clicked`, no longer found on disk, comes to: `askAgain`, `gone` or
    /// `goneAndReread`. `now` is the chat as the window has it by then, `null` when it has none.
    #[serde(rename_all = "camelCase")]
    Missed {
        clicked: Value,
        now: Option<Value>,
        read_may_be_older: bool,
    },
    /// The sidebar for the listed chats' working copies, `null` for a chat of none: `{projects,
    /// hasUnknown}`, a project by its shared Git folder.
    Sidebar { copies: Vec<Option<Copy>> },
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => words(),
        Rule::Update {
            previous,
            sessions: now,
            source_changed,
            refresh,
        } => {
            let (previous, now) = (sessions(&previous)?, sessions(&now)?);
            let candidates = project_catalog::candidates(&now);
            let previous: Vec<&SessionSnapshot> = previous.iter().collect();
            json!({
                "candidates": ids(&candidates),
                "profileSessions": ids(&project_catalog::profile_sessions(&now)),
                "reread": project_catalog::wants_reread(
                    &previous, &candidates, source_changed, refresh),
            })
        }
        Rule::ShowsWaitingChats { scope, filter } => json!(
            CatalogChoice {
                scope: scope.map(Into::into),
                filter: CatalogFilter::named(&filter)?,
                ..CatalogChoice::default()
            }
            .shows_waiting_chats()
        ),
        Rule::Missed {
            clicked,
            now,
            read_may_be_older,
        } => {
            let clicked = sessions(&[clicked])?;
            let now = sessions(&now.into_iter().collect::<Vec<_>>())?;
            json!(
                match project_catalog::missed(clicked.first()?, now.first(), read_may_be_older) {
                    MissedChat::AskAgain => "askAgain",
                    MissedChat::Gone { reread: false } => "gone",
                    MissedChat::Gone { reread: true } => "goneAndReread",
                }
            )
        }
        Rule::Sidebar { copies } => {
            let has_unknown = copies.iter().any(Option::is_none);
            let copies: Vec<GitWorkingCopy> =
                copies.into_iter().flatten().map(Into::into).collect();
            let projects: Vec<&str> = project_catalog::projects_of(&copies)
                .into_iter()
                .map(|copy| copy.common_directory.as_str())
                .collect();
            json!({ "projects": projects, "hasUnknown": has_unknown })
        }
    })
}

fn ids(sessions: &[&SessionSnapshot]) -> Vec<String> {
    sessions
        .iter()
        .map(|session| session.id().to_owned())
        .collect()
}

fn words() -> Value {
    json!({
        "windowTitle": project_catalog::WINDOW_TITLE,
        "recent": project_catalog::RECENT,
        "usageProfiles": project_catalog::USAGE_PROFILES,
        "projects": project_catalog::PROJECTS,
        "unknownProject": project_catalog::UNKNOWN_PROJECT,
        "searchPrompt": project_catalog::SEARCH_PROMPT,
        "refresh": usage_profiles::REFRESH,
        "reading": project_catalog::READING,
        "note": project_catalog::note(),
        "chatGone": project_catalog::CHAT_GONE,
        "noMatch": waiting_chats::NO_MATCH,
        "nothingWaiting": waiting_chats::NOTHING_WAITING,
        "unavailable": waiting_chats::UNAVAILABLE,
        "resetBeacon": waiting_chats::RESET_BEACON_TITLE,
        "nothingToReset": waiting_chats::NOTHING_TO_RESET_TITLE,
        "beaconSettings": waiting_beacon::SETTINGS_ITEM,
    })
}

/// The chats listed, in order, each as `{id, title, detail}`, or `None` for a filter this version does not
/// name or an entry it cannot read.
pub(crate) fn visible(
    entries: Vec<Entry>,
    scope: Scope,
    filter: &str,
    search: &str,
    now: Moment,
) -> Option<Value> {
    let filter = CatalogFilter::named(filter)?;
    let entries = catalog_entries(entries)?;
    Some(Value::Array(
        project_catalog::visible(&entries, &scope.into(), filter, search, now)
            .into_iter()
            .map(|entry| {
                json!({
                    "id": entry.id(),
                    "title": project_catalog::title(&entry.session),
                    "detail": project_catalog::detail(entry),
                })
            })
            .collect(),
    ))
}

/// `{"destination": name}`, with `null` when the link names no page for this kind of copy.
pub(crate) fn destination(link: &str, development: bool) -> Value {
    json!({ "destination": WatchDestination::from_link(link, development).map(WatchDestination::name) })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "catalogRule", "rule": rule });
        let answer = crate::engine_bridge::query(question.to_string().as_bytes()).expect("a rule");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn only_recent_filtered_to_the_waiting_is_their_own_list() {
        for (scope, filter, shown) in [
            (Value::Null, "Waiting for you", true),
            (json!({ "kind": "recent" }), "Waiting for you", true),
            (json!({ "kind": "recent" }), "All", false),
            (json!({ "kind": "unknown" }), "Waiting for you", false),
        ] {
            let rule = json!({ "rule": "showsWaitingChats", "scope": scope, "filter": filter });
            assert_eq!(ask(&rule), json!(shown), "{rule}");
        }
    }
}
