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

/// `git diff` and `git log` quote no name when it ends with a zero byte, and without renames a
/// source moved into `docs/` still shows where it was.
fn are_documents(listed: &[u8]) -> bool {
    let mut paths = listed
        .split(|byte| *byte == 0 || *byte == b'\n')
        .filter(|path| !path.is_empty())
        .peekable();
    paths.peek().is_some() && paths.all(|path| std::str::from_utf8(path).is_ok_and(is_document))
}

const NAMES: [&str; 3] = ["--name-only", "--no-renames", "-z"];

/// Anything unusual, such as no change at all or a first commit, is not only documents.
pub(super) fn commit_adds_only_documents() -> bool {
    let listed = git(&[&["diff", "--cached"][..], &NAMES, &["HEAD"]].concat());
    listed.is_ok_and(|listed| are_documents(&listed))
}

/// Whether every pushed branch gains only documents over the commit it `replaced`. That another
/// branch has the rest is not enough: it may have got there past the checks. Only a new branch has
/// nothing better to be compared with. A merge, or a commit unknown here, means more than
/// documents.
pub(super) fn push_adds_only_documents(replaced: &[String]) -> bool {
    replaced.iter().all(|replaced| {
        let known = if replaced.bytes().all(|byte| byte == b'0') {
            "--remotes"
        } else {
            replaced
        };
        let added = ["HEAD", "--not", known];
        git(&[&["rev-list", "--merges"][..], &added].concat()).is_ok_and(|merges| merges.is_empty())
            && git(&[&["log", "--format="][..], &NAMES, &added].concat())
                .is_ok_and(|listed| are_documents(&listed))
    })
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
