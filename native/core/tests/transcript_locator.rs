//! Which listed file is a session's transcript.
//!
//! The cases of `TranscriptLocatorTests` on the Swift side, under the same names, and after
//! them the cases only this side has. The file names are copied from real folders: the whole
//! mechanism rests on the claim that an agent names a transcript after the session's own
//! identifier, so a test that invented the names would be checking nothing but itself.
//!
//! The Swift cases make files on disk and let the system list them. Here a tree is a list of
//! paths, and a root's files are those that lie under it — what the caller's walk hands in.

use std::collections::BTreeSet;

use agent_watch_core::agent_folders::{self, AgentFolders, Folder};
use agent_watch_core::transcript_locator::{
    self, CODEX_ARCHIVE_NAME, locate, locate_in_roots, root_containing, session_identifier,
    unique_matches,
};
use agent_watch_core::{AgentSource, label_for_raw_identifier};

const CLAUDE_SESSION: &str = "bfe119e1-b5de-45e1-9035-d58c671803d0";
const CODEX_SESSION: &str = "01a06e14-cea8-78d0-ade0-c95e44fd5e83";

type Path = Vec<String>;

/// A path's components, the root first.
fn path(text: &str) -> Path {
    std::iter::once("/".to_owned())
        .chain(
            text.split('/')
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        )
        .collect()
}

fn under(root: &Path, relative: &str) -> Path {
    root.iter()
        .cloned()
        .chain(relative.split('/').map(str::to_owned))
        .collect()
}

/// Files at these paths under a root of their own, as `makeRoot` makes them.
struct Tree {
    root: Path,
    files: Vec<Path>,
}

impl Tree {
    fn new(name: &str, relative_paths: &[&str]) -> Self {
        let root = path(&format!(
            "/private/var/folders/T/AgentWatchLocatorTests.{name}"
        ));
        let files = relative_paths
            .iter()
            .map(|relative| under(&root, relative))
            .collect();
        Self { root, files }
    }

    /// What a walk of `root` finds: every file under it.
    fn files_under(&self, root: &Path) -> Vec<Path> {
        self.files
            .iter()
            .filter(|file| file.len() > root.len() && file.starts_with(root))
            .cloned()
            .collect()
    }

    fn locate(&self, label: &str, source: AgentSource) -> Option<Path> {
        locate(label, source, &self.root, self.files_under(&self.root))
    }
}

fn name(file: Option<&Path>) -> Option<&str> {
    file.and_then(|file| file.last()).map(String::as_str)
}

#[test]
fn finds_a_claude_transcript_by_the_label_the_app_knows() {
    let tree = Tree::new(
        "a",
        &[
            &format!("-Users-someone-project-a/{CLAUDE_SESSION}.jsonl"),
            "-Users-someone-project-b/8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl",
        ],
    );

    let found = tree.locate(
        &label_for_raw_identifier(CLAUDE_SESSION),
        AgentSource::Claude,
    );

    assert_eq!(
        name(found.as_ref()),
        Some(format!("{CLAUDE_SESSION}.jsonl").as_str())
    );
}

/// Codex puts a timestamp in front of the identifier, and that timestamp contains dashes of its
/// own — which is why the identifier is matched by shape and not by counting them.
#[test]
fn finds_a_codex_rollout_despite_the_timestamp_in_the_name() {
    let tree = Tree::new(
        "b",
        &[
            &format!("2026/09/04/rollout-2026-09-04T23-20-52-{CODEX_SESSION}.jsonl"),
            "2026/09/04/rollout-2026-09-04T23-25-11-01a06ebb-4159-7fe2-a0c9-af0ca9ae7c73.jsonl",
        ],
    );

    let found = tree.locate(&label_for_raw_identifier(CODEX_SESSION), AgentSource::Codex);

    assert_eq!(
        name(found.as_ref()),
        Some(format!("rollout-2026-09-04T23-20-52-{CODEX_SESSION}.jsonl").as_str())
    );
}

/// A subagent writes its own file beside the session's. It is not a session transcript and its
/// name is not a session identifier, so nothing should ever match it.
#[test]
fn a_subagent_transcript_is_not_a_session() {
    let tree = Tree::new(
        "c",
        &["-Users-someone-project-a/agent-a5f2ef847a12e5cd.jsonl"],
    );

    assert_eq!(
        session_identifier("agent-a5f2ef847a12e5cd", AgentSource::Claude),
        None
    );
    assert_eq!(
        tree.locate(
            &label_for_raw_identifier("agent-a5f2ef847a12e5cd"),
            AgentSource::Claude
        ),
        None
    );
}

/// The price of looking instead of being told. A renamed transcript or a moved root finds
/// nothing — which the caller reports as a fault, rather than showing stale work as live.
#[test]
fn nothing_matching_is_not_silently_the_wrong_file() {
    let tree = Tree::new(
        "d",
        &[&format!("-Users-someone-project-a/{CLAUDE_SESSION}.jsonl")],
    );

    assert_eq!(
        tree.locate(
            &label_for_raw_identifier("00000000-0000-0000-0000-000000000000"),
            AgentSource::Claude
        ),
        None
    );
}

/// The caller joins these names onto the home folder.
#[test]
fn the_default_roots_are_the_ones_the_agents_use() {
    let root = |source| {
        format!(
            "/Users/someone/{}/{}",
            agent_folders::default_folder_name(source),
            agent_folders::transcript_root_name(source)
        )
    };

    assert_eq!(root(AgentSource::Claude), "/Users/someone/.claude/projects");
    assert_eq!(root(AgentSource::Codex), "/Users/someone/.codex/sessions");
}

/// A Codex started with `CODEX_HOME` writes into its own folder's `sessions`, and the default
/// folder has nothing for it. The search goes on to the next root.
#[test]
fn a_transcript_in_a_listed_folder_is_found_after_the_default_one() {
    let default = Tree::new(
        "default",
        &["2026/10/09/rollout-2026-10-09T01-00-00-8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl"],
    );
    let listed = Tree::new(
        "listed",
        &[&format!(
            "2026/10/09/rollout-2026-10-09T01-10-29-{CODEX_SESSION}.jsonl"
        )],
    );
    let roots = [default.root.clone(), listed.root.clone()];

    let found = locate_in_roots(
        &label_for_raw_identifier(CODEX_SESSION),
        AgentSource::Codex,
        [&default, &listed].map(|tree| (tree.root.clone(), tree.files_under(&tree.root))),
    );

    assert_eq!(
        name(found.as_ref()),
        Some(format!("rollout-2026-10-09T01-10-29-{CODEX_SESSION}.jsonl").as_str())
    );
    assert_eq!(
        found.and_then(|file| root_containing(&file, AgentSource::Codex, &roots)),
        Some(1),
        "the thread index is read beside the root the transcript came from"
    );
}

#[test]
fn a_nested_profile_is_visible_only_when_its_own_root_is_allowed() {
    let home = Tree::new(
        "home",
        &[
            &format!(".codex/sessions/child/sessions/2026/10/09/rollout-{CODEX_SESSION}.jsonl"),
            &format!(".codex/sessions/child/archived_sessions/rollout-{CODEX_SESSION}.jsonl"),
        ],
    );
    let outer = under(&home.root, ".codex/sessions");
    let inner = under(&outer, "child/sessions");
    let label = label_for_raw_identifier(CODEX_SESSION);
    let labels = BTreeSet::from([label.clone()]);
    let walk = |roots: &[&Path]| {
        roots
            .iter()
            .map(|root| ((*root).clone(), home.files_under(root)))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        locate(&label, AgentSource::Codex, &outer, home.files_under(&outer)),
        None
    );
    assert!(unique_matches(&labels, AgentSource::Codex, walk(&[&outer])).is_empty());
    let found = locate_in_roots(&label, AgentSource::Codex, walk(&[&outer, &inner]))
        .expect("the inner profile's transcript");
    assert_eq!(
        root_containing(&found, AgentSource::Codex, &[outer.clone(), inner.clone()]),
        Some(1)
    );
    assert!(
        unique_matches(&labels, AgentSource::Codex, walk(&[&outer, &inner])).contains_key(&label)
    );

    // Codex keeps the archive beside the sessions folder.
    let archive = {
        let mut beside = inner.clone();
        beside.pop();
        beside.push(CODEX_ARCHIVE_NAME.to_owned());
        beside
    };
    let archived = locate(
        &label,
        AgentSource::Codex,
        &archive,
        home.files_under(&archive),
    )
    .expect("the archived transcript");
    assert_eq!(
        root_containing(
            &archived,
            AgentSource::Codex,
            &[outer.clone(), archive.clone()]
        ),
        Some(1)
    );
    assert_eq!(
        root_containing(&archived, AgentSource::Codex, &[outer]),
        None
    );
}

/// The caller joins the transcript folder's name onto each of an agent's folders.
#[test]
fn each_folder_keeps_its_transcripts_where_its_agent_writes_them() {
    let folder = |path: &str| Folder {
        folder: path.to_owned(),
        canonical_path: path.to_owned(),
    };
    let folders = AgentFolders::new(
        folder("/Users/someone/.claude"),
        folder("/Users/someone/.codex"),
        [(AgentSource::Codex, folder("/Users/someone/.codex-work"))],
    );
    let roots = |source| {
        folders
            .folders(source)
            .map(|folder| format!("{folder}/{}", agent_folders::transcript_root_name(source)))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        roots(AgentSource::Codex),
        [
            "/Users/someone/.codex/sessions",
            "/Users/someone/.codex-work/sessions"
        ]
    );
    assert_eq!(
        roots(AgentSource::Claude),
        ["/Users/someone/.claude/projects"]
    );
}

// Only on this side

/// A label found under two roots names no single profile, and neither file is returned; a
/// label found once is.
#[test]
fn a_session_found_twice_is_found_nowhere() {
    let first = Tree::new(
        "first",
        &[
            &format!("p/{CLAUDE_SESSION}.jsonl"),
            "p/8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl",
        ],
    );
    let second = Tree::new("second", &[&format!("q/{CLAUDE_SESSION}.jsonl")]);
    let twice = label_for_raw_identifier(CLAUDE_SESSION);
    let once = label_for_raw_identifier("8e341560-0990-4ff5-89d9-02ad3ae9e315");

    let found = unique_matches(
        &BTreeSet::from([twice.clone(), once.clone()]),
        AgentSource::Claude,
        [&first, &second].map(|tree| (tree.root.clone(), tree.files_under(&tree.root))),
    );

    assert!(!found.contains_key(&twice));
    assert_eq!(
        name(found.get(&once)),
        Some("8e341560-0990-4ff5-89d9-02ad3ae9e315.jsonl")
    );
}

/// No label asked for is no walk at all: the roots' files are never asked for.
#[test]
fn asking_for_no_session_lists_no_root() {
    let roots = std::iter::once_with(|| -> (Path, Vec<Path>) {
        panic!("a root was walked");
    });
    assert!(unique_matches(&BTreeSet::new(), AgentSource::Claude, roots).is_empty());
}

/// The identifier's shape: five groups of hexadecimal digits, 8-4-4-4-12, in either case; for
/// Codex the last 36 characters of the name, for Claude the whole name; and only a `.jsonl`
/// file.
#[test]
fn only_an_identifier_shaped_name_is_a_transcript() {
    for (stem, source, expected) in [
        (CLAUDE_SESSION, AgentSource::Claude, Some(CLAUDE_SESSION)),
        (
            "BFE119E1-B5DE-45E1-9035-D58C671803D0",
            AgentSource::Claude,
            Some("BFE119E1-B5DE-45E1-9035-D58C671803D0"),
        ),
        (
            "bfe119e1-b5de-45e1-9035-d58c671803d",
            AgentSource::Claude,
            None,
        ),
        (
            "bfe119e1-b5de-45e1-9035-d58c671803d0a",
            AgentSource::Claude,
            None,
        ),
        (
            "bfe119e1-b5de-45e1-9035d-58c671803d0",
            AgentSource::Claude,
            None,
        ),
        (
            "bfe119e1-b5de-45e1-9035-d58c671803g0",
            AgentSource::Claude,
            None,
        ),
        ("bfe119e1-b5de-45e1-9035", AgentSource::Claude, None),
        (
            "bfe119e1-b5de-45e1-9035-d58c671803d0-0",
            AgentSource::Claude,
            None,
        ),
        (
            "bfe119e1b5de-45e1-9035-d58c-671803d0",
            AgentSource::Claude,
            None,
        ),
        (CODEX_SESSION, AgentSource::Codex, Some(CODEX_SESSION)),
        (
            "rollout-x-01a06e14-cea8-78d0-ade0-c95e44fd5e83",
            AgentSource::Codex,
            Some(CODEX_SESSION),
        ),
        (
            "rollout-x-01a06e14-cea8-78d0-ade0-c95e44fd5e8",
            AgentSource::Codex,
            None,
        ),
        ("short", AgentSource::Codex, None),
        (
            "rollout-x-01a06e14-cea8-78d0-ade0-c95e44fd5e83",
            AgentSource::Claude,
            None,
        ),
    ] {
        assert_eq!(session_identifier(stem, source), expected, "{stem}");
    }
    assert_eq!(
        transcript_locator::transcript_label(
            &format!("{CLAUDE_SESSION}.json"),
            AgentSource::Claude
        ),
        None
    );
    assert_eq!(
        transcript_locator::transcript_label(CLAUDE_SESSION, AgentSource::Claude),
        None
    );
    assert_eq!(
        transcript_locator::transcript_label(
            &format!("{CLAUDE_SESSION}.jsonl"),
            AgentSource::Claude
        ),
        Some(label_for_raw_identifier(CLAUDE_SESSION))
    );
}

/// The closest `projects` folder above a file in no agent's layout names its root, and a root
/// further up does not own it; a file in no layout at all belongs to the longest root above it.
#[test]
fn a_file_outside_its_agents_layout_belongs_to_the_closest_root() {
    let file = path(&format!(
        "/work/projects/old/projects/{CLAUDE_SESSION}.jsonl"
    ));
    let near = path("/work/projects/old/projects");
    let far = path("/work/projects");
    assert_eq!(
        root_containing(&file, AgentSource::Claude, &[far.clone(), near.clone()]),
        Some(1)
    );
    assert_eq!(
        root_containing(&file, AgentSource::Claude, std::slice::from_ref(&far)),
        None
    );

    let loose = path(&format!("/scratch/a/b/{CLAUDE_SESSION}.jsonl"));
    let roots = [
        path("/scratch"),
        path("/scratch/a"),
        path("/"),
        path("/elsewhere"),
    ];
    assert_eq!(
        root_containing(&loose, AgentSource::Claude, &roots),
        Some(1)
    );
    assert_eq!(
        root_containing(&loose, AgentSource::Claude, &[path("/")]),
        None,
        "the system's root owns nothing"
    );
    assert_eq!(
        root_containing(
            &loose,
            AgentSource::Claude,
            &[path("/scratch/a"), path("/scratch/a")]
        ),
        Some(0),
        "the first of equals"
    );
    assert_eq!(
        root_containing(
            &loose,
            AgentSource::Claude,
            &[path(&format!("/scratch/a/b/{CLAUDE_SESSION}.jsonl"))]
        ),
        None,
        "a file is not its own root"
    );
}

/// A Claude transcript in a folder named `archived_sessions` is not an archived Codex thread.
#[test]
fn only_codex_keeps_an_archive() {
    let file = path(&format!(
        "/scratch/archived_sessions/{CLAUDE_SESSION}.jsonl"
    ));
    let roots = [path("/elsewhere"), path("/scratch")];
    assert_eq!(
        root_containing(&file, AgentSource::Claude, &roots),
        Some(1),
        "the longest root above it"
    );
    assert_eq!(
        root_containing(&file, AgentSource::Codex, &roots),
        None,
        "an archive belongs only to itself"
    );
}

/// A file in its agent's own layout belongs to that layout's root or to none: neither a deeper
/// `projects` folder nor a root that only shares the layout's folder claims it.
#[test]
fn a_file_in_its_agents_layout_belongs_only_to_that_layouts_root() {
    let file = path(&format!("/a/projects/projects/{CLAUDE_SESSION}.jsonl"));
    assert_eq!(
        root_containing(&file, AgentSource::Claude, &[path("/a/projects")]),
        Some(0)
    );
    assert_eq!(
        root_containing(&file, AgentSource::Claude, &[path("/a/projects/projects")]),
        None
    );
    assert_eq!(
        root_containing(&file, AgentSource::Claude, &[path("/a/other")]),
        None
    );
}

/// The first root that has the session answers, and the roots after it are never walked.
#[test]
fn the_first_root_with_the_session_answers() {
    let default = Tree::new("one", &[&format!("p/{CLAUDE_SESSION}.jsonl")]);
    let listed = std::iter::once_with(|| -> (Path, Vec<Path>) {
        panic!("a root after the answer was walked");
    });

    let found = locate_in_roots(
        &label_for_raw_identifier(CLAUDE_SESSION),
        AgentSource::Claude,
        std::iter::once((default.root.clone(), default.files_under(&default.root))).chain(listed),
    );

    assert_eq!(found, default.files.first().cloned());
}
