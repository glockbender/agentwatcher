//! The Projects & Recent window over the bridge (`catalogVisible`, `watchDestination`): the
//! chats a scope, a filter and a search leave, and the page an `agentwatch://` link names.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::project_catalog::{self, CatalogFilter, CatalogScope, WatchDestination};
use crate::time::Moment;
use crate::waiting_bridge::{Entry, catalog_entries};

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

/// The identifiers of the chats listed, in order, or `None` for a filter this version does not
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
            .map(|entry| Value::String(entry.id().to_owned()))
            .collect(),
    ))
}

/// `{"destination": name}`, with `null` when the link names no page for this kind of copy.
pub(crate) fn destination(link: &str, development: bool) -> Value {
    json!({ "destination": WatchDestination::from_link(link, development).map(WatchDestination::name) })
}
