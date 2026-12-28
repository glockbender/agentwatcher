//! Whether a commit or a push changes only documents no test reads.
use super::git;

/// Documents that only the document checks read. `CHANGELOG.md` is not one of them: the Windows
/// app is built with it. Neither are the pictures and the skills, whose folder holds scripts.
fn is_document(path: &str) -> bool {
    match path {
        "AGENTS.md" | "CLAUDE.md" | "README.md" | "TROUBLESHOOTING.md" => true,
        _ => path.starts_with("docs/") && path.ends_with(".md"),
    }
}

/// Git quotes no name when it ends with a zero byte, and without renames a source moved into
/// `docs/` still shows where it was.
fn are_documents(listed: &[u8]) -> bool {
    let mut paths = listed
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .peekable();
    paths.peek().is_some() && paths.all(|path| std::str::from_utf8(path).is_ok_and(is_document))
}

/// Whether what `compared` names differ in documents and in nothing else. No difference at all, or
/// a commit unknown here, is anything but that.
fn differ_only_in_documents(compared: &[&str]) -> bool {
    let names = ["diff", "--name-only", "--no-renames", "-z"];
    git(&[&names, compared].concat()).is_ok_and(|listed| are_documents(&listed))
}

pub(super) fn commit_changes_only_documents() -> bool {
    differ_only_in_documents(&["--cached", "HEAD"])
}

/// Whether what every pushed branch holds differs only in documents from files that have passed the
/// checks: those the branch had on the remote, or, for a new branch, those it grew from.
///
/// The files are compared, not the commits added: a forced push can also take a commit away.
pub(super) fn push_changes_only_documents(replaced: &[String]) -> bool {
    replaced.iter().all(|replaced| {
        if replaced.bytes().any(|byte| byte != b'0') {
            differ_only_in_documents(&[replaced, "HEAD"])
        } else {
            CHECKED_BRANCHES.iter().any(|branch| {
                grew_from(branch).is_some_and(|start| differ_only_in_documents(&[&start, "HEAD"]))
            })
        }
    })
}

/// The branches that work is merged into: what came there has passed the checks before its merge,
/// which no other branch on the remote can promise. The full run on what a merge made of it comes
/// with the next change to more than documents, and at a release.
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
    use super::are_documents;

    #[test]
    fn documents_are_told_from_what_a_test_or_a_build_reads() {
        for documents in [
            "docs/paid-checks.md\0",
            "docs/adr/0073-one-window-with-tabs.md\0README.md\0",
            "AGENTS.md\0CLAUDE.md\0TROUBLESHOOTING.md\0",
            "docs/\u{438}.md\0",
        ] {
            assert!(are_documents(documents.as_bytes()), "{documents:?}");
        }
        for others in [
            "",
            "CHANGELOG.md\0",
            "docs/paid-checks.md\0Taskfile.yml\0",
            "docs/images/widget.png\0",
            ".claude/skills/release/SKILL.md\0",
            "native/core/README.md\0",
            "docs.md\0",
        ] {
            assert!(!are_documents(others.as_bytes()), "{others:?}");
        }
    }
}
