//! Which checks the files a commit or a push changes can affect.
use super::git;
use std::collections::BTreeSet;

/// Checks that read the same files, beside those of the documents, which every gate runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    /// The formatting, Clippy and the tests of every Rust package but `git-protection`, whose tests
    /// are `Git`.
    Rust,
    Git,
    Swift,
    Bundle,
}

/// The groups to run, or `None` for every check there is.
pub(super) type Selection = Option<BTreeSet<Group>>;

/// What `task verify` consists of, in the order a gate runs the parts: the quickest first.
#[cfg(not(windows))]
const TASKS: [(Option<Group>, &str); 8] = [
    (None, "lint-documents"),
    (Some(Group::Rust), "lint-rust"),
    (Some(Group::Swift), "lint-swift"),
    (Some(Group::Rust), "test-rust"),
    (Some(Group::Swift), "test-swift"),
    (Some(Group::Git), "test-native-git"),
    (Some(Group::Swift), "build"),
    (Some(Group::Bundle), "build-app"),
];

#[cfg(not(windows))]
pub(super) fn tasks(selection: &Selection) -> Vec<&'static str> {
    let Some(groups) = selection else {
        return vec!["verify"];
    };
    TASKS
        .iter()
        .filter(|(group, _)| group.is_none_or(|group| groups.contains(&group)))
        .map(|(_, task)| *task)
        .collect()
}

/// Files that decide how others are read or built, wherever they lie.
const SETTINGS: [&str; 10] = [
    "Cargo.toml",
    "Cargo.lock",
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    ".gitattributes",
    ".gitignore",
];

/// The groups whose result `path` can change. A file this does not know changes them all, and so
/// does what the gates themselves are made of.
///
/// Before you narrow a rule, look for what reads the file: `include_str!`, a test that opens it, a
/// test that walks its folder.
fn affected_by(path: &str) -> Selection {
    use Group::{Bundle, Git, Rust, Swift};
    let groups = |groups: &[Group]| Some(groups.iter().copied().collect());
    // Only the document checks read these.
    if matches!(
        path,
        "AGENTS.md" | "CLAUDE.md" | "README.md" | "TROUBLESHOOTING.md"
    ) || path.starts_with("docs/") && path.ends_with(".md")
    {
        return groups(&[]);
    }
    // Windows has no `task` to run in parts, and the Windows app is built with the changelog.
    if cfg!(windows) || SETTINGS.contains(&path.rsplit('/').next().unwrap_or(path)) {
        return None;
    }
    if path == "CHANGELOG.md" || path.starts_with("docs/images/") {
        return groups(&[]);
    }
    let within = |folders: &[&str]| {
        folders.iter().any(|folder| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
    };
    if path == "scripts/devtool"
        || path == "native/devtool/src/gates.rs"
        || within(&["native/devtool/src/gates"])
    {
        return None;
    }
    // The tests of `windows-app` read every script of `native`, `scripts` and `.claude`; those of
    // `devtool` read the workflows and the list of clips.
    if within(&[".github/workflows", ".claude/skills", "scripts"]) {
        return groups(&[Rust]);
    }
    // On a Mac nothing is built from these but their own tests.
    if within(&[
        "native/windows-app",
        "native/windows-shell",
        "native/git-protection-e2e",
    ]) {
        return groups(&[Rust]);
    }
    // The Swift tasks build the core through this tool's command.
    if matches!(
        path,
        "native/devtool/src/main.rs" | "native/devtool/src/packaging.rs"
    ) {
        return groups(&[Rust, Swift, Bundle]);
    }
    // It packs the app.
    if within(&["native/devtool/src", "native/devtool/tests"]) {
        return groups(&[Rust, Bundle]);
    }
    // The tests of `core` read its fixtures.
    if within(&["native/git-protection"]) {
        return groups(&[Rust, Git, Bundle]);
    }
    if within(&[
        "native/core",
        "native/core-ffi",
        "native/lookup",
        "native/sender",
    ]) {
        return groups(&[Rust, Swift, Bundle]);
    }
    if within(&["Fixtures"]) {
        return groups(&[Rust, Swift]);
    }
    // A library for the tests is an ordinary target, which the release build compiles too.
    if within(&["Sources", "WidgetExtension", "Tests/AgentWatchTestSupport"]) {
        return groups(&[Swift, Bundle]);
    }
    if within(&["Tests"]) {
        return groups(&[Swift]);
    }
    if within(&["Resources/GitProtection"]) {
        return groups(&[Git, Bundle]);
    }
    if within(&["Resources"]) {
        return groups(&[Bundle]);
    }
    None
}

/// Git quotes no name when it ends with a zero byte.
fn affected_by_all(listed: &[u8]) -> Selection {
    let mut paths = listed
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .peekable();
    paths.peek()?;
    paths.try_fold(BTreeSet::new(), |mut groups, path| {
        groups.extend(affected_by(std::str::from_utf8(path).ok()?)?);
        Some(groups)
    })
}

/// The checks that what `compared` names can answer differently. No difference at all, or a commit
/// unknown here, asks for every one. Without renames a moved file still shows where it was.
fn affected_between(compared: &[&str]) -> Selection {
    let names = ["diff", "--name-only", "--no-renames", "-z"];
    affected_by_all(&git(&[&names, compared].concat()).ok()?)
}

/// `tree` is what the commit will hold. Where it is not known, nothing is left out.
pub(super) fn of_commit(tree: Option<&str>) -> Selection {
    affected_between(&["HEAD", tree?])
}

/// What every pushed branch needs beside the files that have passed the checks: those of the
/// commit of a checked branch it grew from. What the branch has on the remote may have come from
/// Windows, where no gate runs Swift, or past a gate; it is enough only where nothing but
/// documents is added to it.
///
/// The files are compared, not the commits added: a forced push can also take a commit away.
pub(super) fn of_push(replaced: &[String]) -> Selection {
    replaced
        .iter()
        .try_fold(BTreeSet::new(), |mut groups, replaced| {
            let on_the_remote = replaced.bytes().any(|byte| byte != b'0');
            if !on_the_remote
                || affected_between(&[replaced, "HEAD"]).is_none_or(|added| !added.is_empty())
            {
                groups.extend(
                    CHECKED_BRANCHES
                        .iter()
                        .filter_map(|branch| affected_between(&[&grew_from(branch)?, "HEAD"]))
                        .min_by_key(BTreeSet::len)?,
                );
            }
            Some(groups)
        })
}

/// Whether `HEAD` is a commit of a checked branch. A push of what is committed on it compares with
/// this very commit, so it would only run the parts of the commit again.
pub(super) fn head_is_checked() -> bool {
    super::head().is_ok_and(|head| {
        CHECKED_BRANCHES
            .iter()
            .any(|branch| grew_from(branch).is_some_and(|start| start == head))
    })
}

/// The branches that work is merged into: what came there has passed the checks before its merge,
/// which no other branch on the remote can promise. What a merge made of it runs through a group of
/// checks at the next change that needs this group, and through all of them at a release.
const CHECKED_BRANCHES: [&str; 2] = [
    "refs/remotes/origin/main",
    "refs/remotes/origin/claude/rust-rows-and-transcripts",
];

/// The commit of `branch` that `HEAD` grew from. A commit that came into `branch` inside a merge does
/// not count: it may be work that was not finished yet.
fn grew_from(branch: &str) -> Option<String> {
    let start = String::from_utf8(git(&["merge-base", "HEAD", branch]).ok()?).ok()?;
    let own = String::from_utf8(git(&["rev-list", "--first-parent", branch]).ok()?).ok()?;
    let start = start.trim();
    own.lines()
        .any(|commit| commit == start)
        .then(|| start.to_owned())
}

#[cfg(test)]
mod tests {
    use super::affected_by_all;

    #[test]
    fn documents_are_told_from_what_a_test_or_a_build_reads() {
        for documents in [
            "docs/paid-checks.md\0",
            "docs/adr/0073-one-window-with-tabs.md\0README.md\0",
            "AGENTS.md\0CLAUDE.md\0TROUBLESHOOTING.md\0",
            "docs/\u{438}.md\0",
        ] {
            let groups = affected_by_all(documents.as_bytes());
            assert!(
                groups.is_some_and(|groups| groups.is_empty()),
                "{documents:?}"
            );
        }
        for others in [
            "",
            "docs/paid-checks.md\0Taskfile.yml\0",
            ".claude/skills/release/SKILL.md\0",
            "native/core/README.md\0",
            "docs.md\0",
        ] {
            let groups = affected_by_all(others.as_bytes());
            assert!(groups.is_none_or(|groups| !groups.is_empty()), "{others:?}");
        }
    }

    /// Windows knows documents and everything, and runs only the checks of documents for whatever
    /// is not `None`.
    #[cfg(windows)]
    #[test]
    fn what_is_no_document_runs_everything_on_windows() {
        for path in [
            "CHANGELOG.md",
            "docs/images/widget.png",
            "Sources/AgentWatchCore/AgentSession.swift",
            "native/core/src/lib.rs",
        ] {
            assert_eq!(affected_by_all(path.as_bytes()), None, "{path}");
        }
    }

    /// Each row is a file and who reads it, the readers one would not expect above all.
    #[cfg(not(windows))]
    #[test]
    fn a_file_runs_the_checks_of_everything_that_reads_it() {
        use super::Group::{self, Bundle, Git, Rust, Swift};
        let rows: [(&str, &[Group]); 26] = [
            ("CHANGELOG.md", &[]),
            ("docs/images/clip-menu.avif", &[]),
            // `devtool`'s tests compare the workflow with the Windows gate.
            (".github/workflows/verify.yml", &[Rust]),
            // `devtool`'s tests look for the files this list names.
            (".claude/skills/readme-media/scripts/clips.txt", &[Rust]),
            // `windows-app`'s tests read every script.
            ("scripts/probe-release.sh", &[Rust]),
            ("native/windows-shell/sandbox-check.ps1", &[Rust]),
            // and the list of paid scenarios.
            ("native/windows-shell/paid/scenarios.json", &[Rust]),
            ("native/windows-app/src/lib.rs", &[Rust]),
            ("native/git-protection-e2e/src/lib.rs", &[Rust]),
            ("native/devtool/src/packaging/bundle.rs", &[Rust, Bundle]),
            // The Swift tasks start its `core-ffi`.
            ("native/devtool/src/packaging.rs", &[Rust, Swift, Bundle]),
            ("native/devtool/src/main.rs", &[Rust, Swift, Bundle]),
            // The tests of `core` read these too.
            (
                "native/git-protection/tests/fixtures/branch-types.json",
                &[Rust, Git, Bundle],
            ),
            ("native/core/src/lib.rs", &[Rust, Swift, Bundle]),
            ("native/core-ffi/src/lib.rs", &[Rust, Swift, Bundle]),
            ("native/lookup/src/lib.rs", &[Rust, Swift, Bundle]),
            // The Swift tests start the sender.
            ("native/sender/src/main.rs", &[Rust, Swift, Bundle]),
            // The core is built with it.
            ("Fixtures/Themes/written-standard.json", &[Rust, Swift]),
            ("Fixtures/Recorded/expected.json", &[Rust, Swift]),
            ("Sources/AgentWatchApp/main.swift", &[Swift, Bundle]),
            ("WidgetExtension/AgentWatchWidget.swift", &[Swift, Bundle]),
            (
                "Tests/AgentWatchTestSupport/FixtureFile.swift",
                &[Swift, Bundle],
            ),
            ("Tests/AgentWatchAppTests/MenuFixtureTests.swift", &[Swift]),
            // Git protection's tests run it.
            ("Resources/GitProtection/hooks/git-guard.sh", &[Git, Bundle]),
            ("Resources/Info.plist", &[Bundle]),
            (
                "Resources/Info.plist\0docs/widget.md\0Tests/AgentWatchAppTests/A.swift",
                &[Swift, Bundle],
            ),
        ];
        for (files, groups) in rows {
            let expected = Some(groups.iter().copied().collect());
            assert_eq!(affected_by_all(files.as_bytes()), expected, "{files}");
        }
        for everything in [
            "Taskfile.yml",
            "Package.swift",
            "Package.resolved",
            ".swift-format",
            ".gitattributes",
            "Fixtures/.gitattributes",
            ".githooks/pre-commit",
            "scripts/devtool",
            "native/devtool/src/gates.rs",
            "native/devtool/src/gates/changes.rs",
            "native/devtool/Cargo.toml",
            "native/core/Cargo.lock",
            "native/core/clippy.toml",
            "native/new/src/lib.rs",
            "SourcesOfSomething/a.swift",
            "a new file",
            "docs/widget.md\0a new file",
        ] {
            assert_eq!(affected_by_all(everything.as_bytes()), None, "{everything}");
        }
    }

    /// A check added to `task verify` alone would never run in a gate that runs its parts.
    #[cfg(not(windows))]
    #[test]
    fn the_parts_of_a_gate_are_the_whole_of_task_verify() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let taskfile = std::fs::read_to_string(root.join("Taskfile.yml")).unwrap();
        // The commands of a task, without its comments.
        let commands = |task: &str| -> Vec<String> {
            taskfile
                .lines()
                .skip_while(|line| *line != format!("  {task}:"))
                .skip(1)
                .take_while(|line| line.is_empty() || line.starts_with("   "))
                .filter_map(|line| line.strip_prefix("      - "))
                .map(str::to_owned)
                .collect()
        };
        let parts: Vec<&str> = super::TASKS.iter().map(|(_, task)| *task).collect();
        let mut found = Vec::new();
        let mut open = vec!["task: verify".to_owned()];
        while let Some(command) = open.pop() {
            let task = command
                .strip_prefix("task: ")
                .unwrap_or_else(|| panic!("no gate runs in parts: {command}"));
            if parts.contains(&task) {
                found.push(task.to_owned());
            } else {
                let inside = commands(task);
                assert!(!inside.is_empty(), "{task} is not in Taskfile.yml");
                open.extend(inside);
            }
        }
        found.sort();
        let mut expected = parts.clone();
        expected.sort_unstable();
        assert_eq!(found, expected);
    }
}
