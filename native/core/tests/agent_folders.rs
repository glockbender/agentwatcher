//! The folders each agent keeps its files in, and how the two sides of the socket agree on
//! which one an event came from without a path ever crossing it.
//!
//! The cases of `AgentFoldersTests` on the Swift side, under the same names, and after them the
//! cases only this side has. `a_listed_folder_is_found_by_its_label` is here alone: Swift keeps
//! only its half about the default folder, as `testAListedFolderIsNotTheDefault`. The paths are a Mac's, split into components here the way the
//! caller's system would split them, the root first.

use agent_watch_core::agent_folders::{
    self, AgentFolders, Folder, folder_label, folder_of_transcript, reporting_folder,
};
use agent_watch_core::{AgentSource, HookIngressRequest};

/// A path's components, the root first.
fn components(path: &str) -> Vec<&str> {
    std::iter::once("/")
        .chain(path.split('/').filter(|name| !name.is_empty()))
        .collect()
}

/// What the caller's system does before the core sees a folder a person added: a relative
/// path is dropped, and the path is made canonical.
fn listed(path: &str) -> Option<Folder<String>> {
    path.starts_with('/').then(|| {
        let canonical = components(path).get(1..).unwrap().join("/");
        Folder {
            folder: format!("/{canonical}"),
            canonical_path: format!("/{canonical}"),
        }
    })
}

fn folders(extra: &[(AgentSource, &str)]) -> AgentFolders<String> {
    AgentFolders::new(
        listed("/Users/someone/.claude").unwrap(),
        listed("/Users/someone/.codex").unwrap(),
        extra
            .iter()
            .filter_map(|(source, path)| listed(path).map(|folder| (*source, folder))),
    )
}

fn shown(folder: Option<&[&str]>) -> Option<String> {
    folder.map(|names| format!("/{}", names.get(1..).unwrap().join("/")))
}

#[test]
fn each_agent_has_its_default_folder_first() {
    let folders = folders(&[
        (AgentSource::Codex, "/Users/someone/.codex-work"),
        (AgentSource::Codex, "/Users/someone/.codex-personal"),
    ]);

    assert_eq!(
        folders.folders(AgentSource::Codex).collect::<Vec<_>>(),
        [
            "/Users/someone/.codex",
            "/Users/someone/.codex-work",
            "/Users/someone/.codex-personal"
        ]
    );
    assert_eq!(
        folders.folders(AgentSource::Claude).collect::<Vec<_>>(),
        ["/Users/someone/.claude"]
    );
}

/// The same folder twice would mean the same hooks installed twice and two rows arguing about
/// one file; a relative path says nothing about where it is.
#[test]
fn a_folder_is_listed_once_and_only_when_it_is_an_absolute_path() {
    let folders = folders(&[
        (AgentSource::Codex, "/Users/someone/.codex"),
        (AgentSource::Codex, "/Users/someone/.codex-work"),
        (AgentSource::Codex, "/Users/someone/.codex-work/"),
        (AgentSource::Codex, ".codex-relative"),
        (AgentSource::Codex, ""),
    ]);

    assert_eq!(
        folders
            .extra_folders(AgentSource::Codex)
            .collect::<Vec<_>>(),
        ["/Users/someone/.codex-work"]
    );
}

/// Measured on Claude Code 2.1.294 and Codex 0.161.0, in folders named by the variable.
#[test]
fn the_folder_is_read_from_where_each_agent_writes_its_transcript() {
    assert_eq!(
        shown(folder_of_transcript(
            &components("/Users/someone/.claude-work/projects/-Users-someone-app/5f1c2d3e.jsonl"),
            AgentSource::Claude
        )),
        Some("/Users/someone/.claude-work".to_owned())
    );
    assert_eq!(
        shown(folder_of_transcript(
            &components(
                "/Users/someone/.codex-work/sessions/2026/10/09/rollout-2026-10-09T01-10-29-01a1.jsonl"
            ),
            AgentSource::Codex
        )),
        Some("/Users/someone/.codex-work".to_owned())
    );
}

#[test]
fn a_path_of_neither_shape_names_no_folder() {
    assert_eq!(
        folder_of_transcript(
            &components("/Users/someone/notes/today.jsonl"),
            AgentSource::Claude
        ),
        None
    );
    assert_eq!(
        folder_of_transcript(
            &components("/Users/someone/.codex/archived_sessions/rollout.jsonl"),
            AgentSource::Codex
        ),
        None
    );
    assert_eq!(
        folder_of_transcript(
            &components("/projects/app/5f1c2d3e.jsonl"),
            AgentSource::Claude
        ),
        None
    );
}

/// The transcript first, because that is the agent saying where it writes; the variable for a
/// hook that names none; the default folder for an agent started without one.
#[test]
fn the_reporting_folder_prefers_the_transcript_then_the_variable_then_the_default() {
    let transcript = components("/Users/someone/.codex-work/sessions/2026/10/09/rollout-x.jsonl");
    let variable = components("/Users/someone/.codex-personal");
    let codex_default = components("/Users/someone/.codex");
    let claude_default = components("/Users/someone/.claude");

    assert_eq!(
        shown(Some(reporting_folder(
            AgentSource::Codex,
            Some(&transcript),
            Some(&variable),
            &codex_default
        ))),
        Some("/Users/someone/.codex-work".to_owned())
    );
    assert_eq!(
        shown(Some(reporting_folder(
            AgentSource::Codex,
            None,
            Some(&variable),
            &codex_default
        ))),
        Some("/Users/someone/.codex-personal".to_owned())
    );
    // "relative" is not absolute, and the caller passes no variable.
    assert_eq!(
        shown(Some(reporting_folder(
            AgentSource::Claude,
            None,
            None,
            &claude_default
        ))),
        Some("/Users/someone/.claude".to_owned())
    );
}

#[test]
fn a_listed_folder_is_found_by_its_label() {
    let work = "/Users/someone/.codex-work";
    let folders = folders(&[(AgentSource::Codex, work)]);

    assert_eq!(
        folders
            .folder_labelled(&folder_label(work), AgentSource::Codex)
            .map(String::as_str),
        Some(work)
    );
    assert_eq!(
        folders.folder_labelled(&folder_label(work), AgentSource::Claude),
        None
    );
    assert!(folders.is_default("/Users/someone/.codex", AgentSource::Codex));
    assert!(!folders.is_default(work, AgentSource::Codex));
}

/// A sender that predates the field still delivers, and its events count for the default
/// folder.
#[test]
fn a_request_without_the_field_still_decodes() {
    let json = br#"{"schemaVersion":1,"source":"codex","declaredEvent":"Stop","payload":{"session_id":"x"}}"#;

    let request = HookIngressRequest::from_message(json).expect("a request");

    assert_eq!(request.agent_folder_label, None);
}

// Only on this side

/// The variable and the names inside an agent's folder are each agent's own.
#[test]
fn each_agent_is_moved_by_its_own_variable_and_keeps_its_own_names() {
    for (source, folder, variable, root) in [
        (
            AgentSource::Claude,
            ".claude",
            "CLAUDE_CONFIG_DIR",
            "projects",
        ),
        (AgentSource::Codex, ".codex", "CODEX_HOME", "sessions"),
    ] {
        assert_eq!(agent_folders::default_folder_name(source), folder);
        assert_eq!(agent_folders::variable_name(source), variable);
        assert_eq!(agent_folders::transcript_root_name(source), root);
    }
}

/// A folder is listed once for its own agent: the same path may be a folder of each.
#[test]
fn a_folder_is_listed_once_for_each_agent_on_its_own() {
    let folders = folders(&[
        (AgentSource::Claude, "/Users/someone/shared"),
        (AgentSource::Codex, "/Users/someone/shared"),
        (AgentSource::Claude, "/Users/someone/.codex"),
    ]);

    assert_eq!(
        folders
            .extra_folders(AgentSource::Claude)
            .collect::<Vec<_>>(),
        ["/Users/someone/shared", "/Users/someone/.codex"]
    );
    assert_eq!(
        folders
            .extra_folders(AgentSource::Codex)
            .collect::<Vec<_>>(),
        ["/Users/someone/shared"]
    );
    assert_eq!(
        folders
            .default_folder(AgentSource::Codex)
            .map(String::as_str),
        Some("/Users/someone/.codex")
    );
}

/// The depth is counted from the file, so a folder of one component below the root is still
/// a folder, and a path one component short is none.
#[test]
fn a_transcript_names_its_folder_only_at_its_agents_depth() {
    assert_eq!(
        shown(folder_of_transcript(
            &components("/work/projects/app/session.jsonl"),
            AgentSource::Claude
        )),
        Some("/work".to_owned())
    );
    assert_eq!(
        folder_of_transcript(
            &components("/work/projects/session.jsonl"),
            AgentSource::Claude
        ),
        None
    );
    assert_eq!(
        folder_of_transcript(
            &components("/work/sessions/2026/10/rollout.jsonl"),
            AgentSource::Codex
        ),
        None
    );
    assert_eq!(
        folder_of_transcript(
            &components("/work/projects/app/session.jsonl"),
            AgentSource::Codex
        ),
        None,
        "Claude's layout is not Codex's"
    );
}
