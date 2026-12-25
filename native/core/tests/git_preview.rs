//! What Git is asked about a branch and what its answers come to (`git_preview`). The answers of a
//! real Git are checked by `GitDeletionPreviewTests` on macOS.

#![allow(clippy::unwrap_used)]

use agent_watch_core::git_preview::{Answer, Problem, Reading, questions};
use agent_watch_core::git_rules::DeletionPreview;

fn answers(statuses: [i32; 4], own: &str, included: &str) -> [Answer; 4] {
    let output = ["/repo\n", "", own, included];
    let mut each = statuses.iter().zip(output).map(|(&status, output)| Answer {
        status,
        output: output.to_owned(),
    });
    std::array::from_fn(|_| each.next().unwrap())
}

#[test]
fn a_name_git_could_never_take_is_not_asked_about() {
    for name in ["", "a\u{85}b", "a\nb"] {
        assert_eq!(questions(name), Err(Problem::InvalidBranch), "{name:?}");
    }
    assert!(
        questions("bad..name").is_ok(),
        "Git itself says no to this one"
    );
}

#[test]
fn the_first_question_that_fails_says_why() {
    let failed = |statuses| Reading::of("release", &answers(statuses, "", "")).unwrap_err();
    assert_eq!(failed([128, 1, 128, 128]), Problem::UnreadableRepository);
    assert_eq!(failed([0, 1, 0, 0]), Problem::InvalidBranch);
    assert_eq!(failed([0, 129, 0, 0]), Problem::UnreadableRepository);
    assert_eq!(failed([0, 0, 3, 0]), Problem::UnreadableRepository);
    assert_eq!(failed([0, 0, 0, 3]), Problem::UnreadableRepository);
    // A key with no value ends with 1.
    let reading = Reading::of("release", &answers([0, 0, 1, 1], "", "")).unwrap();
    assert_eq!(reading.preview, DeletionPreview::DependsOnRemote);
}

#[test]
fn a_change_touches_only_the_branchs_own_rule() {
    let changes = |branch: &str, own: &str, included: &str, protected| {
        Reading::of(branch, &answers([0; 4], own, included))
            .unwrap()
            .changes(branch, protected)
    };
    let added = changes("release", "other\0", "other\0", true);
    assert_eq!(added.len(), 1);
    assert_eq!(
        added[0].arguments,
        [
            "config",
            "--local",
            "--fixed-value",
            "--replace-all",
            "--",
            "mothership.protectedBranch",
            "release",
            "release",
        ]
    );
    assert_eq!(added[0].accepted, [0]);

    let removed = changes("release", "Release\0other\0release\0", "", false);
    let spellings: Vec<&str> = removed
        .iter()
        .map(|change| change.arguments.last().unwrap().as_str())
        .collect();
    assert_eq!(spellings, ["Release", "release"]);
    assert!(removed.iter().all(|change| change.accepted == [0, 5]));

    // A built-in rule, an included one and a rule that stands already change nothing.
    for (branch, own, included, protected) in [
        ("main", "", "", true),
        ("main", "main\0", "", false),
        ("release", "", "release\0", false),
        ("release", "", "release\0", true),
        ("release", "release\0", "release\0", true),
        ("release", "", "", false),
    ] {
        assert!(
            changes(branch, own, included, protected).is_empty(),
            "{branch}"
        );
    }
}
