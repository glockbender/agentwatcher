//! The rules Git Protection's page edits. The cases about the file read the
//! fixtures the executor reads too (`native/git-protection/tests/fixtures`).

use agent_watch_core::git_rules::{
    BranchRule, CheckLevel, DefaultRule, DeletionPreview, GitRules, Operation, RuleChange,
    RulesError, editor_level, editor_levels, pattern_matches, saved_rule,
};
use serde::Deserialize;
use serde_json::Value;

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../git-protection/tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn rule(name: &str, patterns: &[&str], level: CheckLevel) -> BranchRule {
    BranchRule {
        name: name.into(),
        patterns: patterns.iter().map(|&pattern| pattern.into()).collect(),
        level,
    }
}

fn round_trip(rules: &GitRules) -> GitRules {
    let bytes = rules.bytes().unwrap();
    GitRules::parse(std::str::from_utf8(&bytes).unwrap()).unwrap()
}

fn as_json(rules: &GitRules) -> Value {
    serde_json::from_slice(&rules.bytes().unwrap()).unwrap()
}

#[derive(Deserialize)]
struct PatternCase {
    pattern: String,
    name: String,
    matches: bool,
}

#[test]
fn patterns_follow_the_fixture_the_rust_side_reads() {
    let cases: Vec<PatternCase> = serde_json::from_str(&fixture("branch-patterns.json")).unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        assert_eq!(
            pattern_matches(&case.pattern, &case.name),
            case.matches,
            "{} vs {}",
            case.pattern,
            case.name
        );
    }
}

#[test]
fn the_first_matching_rule_wins() {
    let mut rules = GitRules::default();
    rules.global.set(
        Operation::Delete,
        vec![
            rule("Drafts", &["agent/*"], CheckLevel::None),
            rule("Locked", &["*"], CheckLevel::Forbid),
        ],
    );
    assert_eq!(
        rules.level(Operation::Delete, "agent/x", None, false).1,
        Some("Drafts")
    );
    assert_eq!(
        rules.level(Operation::Delete, "feature/y", None, false).1,
        Some("Locked")
    );
}

#[test]
fn letter_case_can_strengthen_the_level_but_never_weaken_it() {
    let mut rules = GitRules::default();
    rules.set_default_level(
        CheckLevel::None,
        DefaultRule::Unmatched,
        Operation::ForcePush,
    );
    rules.global.set(
        Operation::ForcePush,
        vec![rule("Releases", &["release/*"], CheckLevel::Forbid)],
    );
    let repository = "/work/agent-watch/.git";
    assert!(rules.edit(
        Operation::ForcePush,
        Some(repository),
        None,
        RuleChange::Save(rule("Locked", &["locked"], CheckLevel::Name)),
    ));
    assert_eq!(
        rules.level(Operation::ForcePush, "Release/1", None, false),
        (CheckLevel::Forbid, Some("Releases"))
    );
    assert_eq!(
        rules.level(Operation::ForcePush, "LOCKED", Some(repository), false),
        (CheckLevel::Name, Some("Locked"))
    );
    rules.global.set(
        Operation::Delete,
        vec![
            rule("Open", &["keep"], CheckLevel::None),
            rule("Kept", &["Keep"], CheckLevel::Forbid),
        ],
    );
    assert_eq!(
        rules.level(Operation::Delete, "Keep", None, false),
        (CheckLevel::Forbid, Some("Kept"))
    );
}

/// On a protected branch neither a laxer global rule nor a repository's rule below the protected
/// level lowers it; a repository's stricter rule still raises it.
#[test]
fn a_repository_rule_on_a_protected_branch_counts_only_above_the_protected_level() {
    let repository = "/work/agent-watch/.git";
    let read = |local| {
        let mut rules = GitRules::default();
        rules.set_default_level(CheckLevel::Name, DefaultRule::Protected, Operation::Delete);
        rules.global.set(
            Operation::Delete,
            vec![rule("Open", &["main"], CheckLevel::None)],
        );
        assert!(rules.edit(
            Operation::Delete,
            Some(repository),
            None,
            RuleChange::Save(rule("Ours", &["main"], local)),
        ));
        let unprotected = rules.level(Operation::Delete, "main", Some(repository), false);
        assert_eq!(unprotected, (local, Some("Ours")));
        let (level, name) = rules.level(Operation::Delete, "main", Some(repository), true);
        (level, name.map(str::to_owned))
    };
    assert_eq!(read(CheckLevel::Click), (CheckLevel::Name, None));
    assert_eq!(
        read(CheckLevel::Forbid),
        (CheckLevel::Forbid, Some("Ours".to_owned()))
    );
}

#[test]
fn levels_are_ordered_weakest_first() {
    let mut levels = CheckLevel::ALL;
    levels.sort();
    assert_eq!(levels, CheckLevel::ALL);
    assert_eq!(CheckLevel::None.max(CheckLevel::Name), CheckLevel::Name);
}

#[test]
fn broken_and_unknown_version_files_are_rejected() {
    assert_eq!(GitRules::parse("{"), Err(RulesError::Unreadable));
    assert_eq!(
        GitRules::parse(r#"{"version":3,"types":[]}"#),
        Err(RulesError::UnknownVersion(3))
    );
    assert_eq!(
        RulesError::UnknownVersion(3).text(),
        "The branch rules file has version 3, which this Agent Watch cannot read."
    );
    let large = format!(r#"{{"version":2,"pad":"{}"}}"#, "x".repeat(1024 * 1024));
    assert_eq!(GitRules::parse(&large), Err(RulesError::TooLarge));
}

#[test]
fn v1_rules_carry_over_to_both_operations_and_can_be_edited_independently() {
    let mut config = GitRules::parse(&fixture("branch-types.json")).unwrap();
    assert!(config.enabled);
    assert_eq!(
        config.rules(Operation::ForcePush, None),
        config.rules(Operation::Delete, None)
    );
    assert_eq!(
        config.level(Operation::ForcePush, "tmp/x", None, false).0,
        CheckLevel::None
    );
    config.enabled = false;
    let mut edited = config.rules(Operation::Delete, None)[2].clone();
    edited.level = CheckLevel::Forbid;
    assert!(config.edit(Operation::Delete, None, Some(2), RuleChange::Save(edited)));
    let reopened = round_trip(&config);
    assert_eq!(reopened, config);
    assert_eq!(
        reopened.level(Operation::ForcePush, "tmp/x", None, false).0,
        CheckLevel::None
    );
    assert_eq!(
        reopened.level(Operation::Delete, "tmp/x", None, false).0,
        CheckLevel::Forbid
    );
}

#[test]
fn operation_and_repository_checks_agree_with_the_native_fixture() {
    let text = fixture("branch-rules-v2.json");
    let config = GitRules::parse(&text).unwrap();
    assert!(config.enabled);
    let repo = Some("/work/agent-watch/.git");
    let level =
        |operation, branch, repository| config.level(operation, branch, repository, false).0;
    assert_eq!(
        level(Operation::ForcePush, "release/1", repo),
        CheckLevel::Forbid
    );
    assert_eq!(
        level(Operation::Delete, "release/1", repo),
        CheckLevel::Name
    );
    assert_eq!(
        level(Operation::ForcePush, "agent/kept", repo),
        CheckLevel::Name
    );
    assert_eq!(
        level(Operation::Delete, "agent/kept", repo),
        CheckLevel::Forbid
    );
    assert_eq!(
        level(Operation::Delete, "agent/kept", None),
        CheckLevel::None
    );
    assert_eq!(level(Operation::Push, "release/1", repo), CheckLevel::None);
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(as_json(&config), expected);
}

#[test]
fn edited_defaults_round_trip_and_only_change_their_own_operations() {
    let mut config = GitRules::default();
    config.set_default_level(CheckLevel::Click, DefaultRule::Unmatched, Operation::Push);
    config.set_default_level(
        CheckLevel::Forbid,
        DefaultRule::Unmatched,
        Operation::ForcePush,
    );
    config.set_default_level(CheckLevel::Name, DefaultRule::Unmatched, Operation::Delete);
    config.set_default_level(CheckLevel::None, DefaultRule::Protected, Operation::Push);
    config.set_default_level(
        CheckLevel::Click,
        DefaultRule::Protected,
        Operation::ForcePush,
    );
    config.set_default_level(
        CheckLevel::Forbid,
        DefaultRule::Protected,
        Operation::Delete,
    );
    config.global.set(
        Operation::Push,
        vec![rule("Sandbox", &["sandbox/*"], CheckLevel::None)],
    );
    let expected: Value = serde_json::from_str(&fixture("branch-rules-defaults.json")).unwrap();
    assert_eq!(as_json(&config), expected);

    config = round_trip(&config);
    let protected = |config: &GitRules, operation| config.level(operation, "main", None, true).0;
    assert_eq!(protected(&config, Operation::Push), CheckLevel::None);
    assert_eq!(protected(&config, Operation::ForcePush), CheckLevel::Click);
    assert_eq!(protected(&config, Operation::Delete), CheckLevel::Forbid);
    assert_eq!(
        config
            .level(Operation::ForcePush, "feature/x", None, false)
            .0,
        CheckLevel::Forbid
    );
    assert_eq!(
        config.level(Operation::Push, "sandbox/x", None, false).0,
        CheckLevel::None
    );

    config.set_default_level(CheckLevel::Name, DefaultRule::Protected, Operation::Push);
    config = round_trip(&config);
    assert_eq!(protected(&config, Operation::Push), CheckLevel::Name);
    assert_eq!(
        config.level(Operation::Push, "feature/x", None, false).0,
        CheckLevel::Click
    );
    assert_eq!(protected(&config, Operation::Delete), CheckLevel::Forbid);
}

/// Rust only: a default set back to its original level leaves no trace, so a file nobody changed
/// reads as one, as Foundation writes it.
#[test]
fn a_default_set_back_to_the_original_leaves_the_file_as_new() {
    let mut config = GitRules::default();
    config.set_default_level(
        CheckLevel::Forbid,
        DefaultRule::Protected,
        Operation::Delete,
    );
    config.set_default_level(CheckLevel::Name, DefaultRule::Protected, Operation::Delete);
    assert_eq!(config, GitRules::default());
    assert_eq!(
        String::from_utf8(config.bytes().unwrap()).unwrap(),
        "{\n  \"enabled\" : true,\n  \"global\" : {\n    \"delete\" : [\n\n    ],\n    \"forcePush\" : [\n\n    ]\n  },\n  \"repositories\" : {\n\n  },\n  \"version\" : 2\n}"
    );
}

/// Rust only (ADR-0037): the Windows switch is kept through a reading and a writing, and turning
/// it off takes the field out.
#[test]
fn the_windows_program_input_switch_survives_a_save() {
    let mut config = GitRules::parse(&fixture("branch-rules-v2.json")).unwrap();
    assert!(!config.window_accepts_program_input());
    config.set_window_accepts_program_input(true);
    let reopened = round_trip(&config);
    assert!(reopened.window_accepts_program_input());
    assert_eq!(
        as_json(&reopened)["windowAcceptsProgramInput"],
        Value::Bool(true)
    );
    config.set_window_accepts_program_input(false);
    assert!(as_json(&config).get("windowAcceptsProgramInput").is_none());
}

/// The first rule that matches decides, so a slip of one place changes which branch is protected
/// and says nothing.
#[test]
fn the_editor_adds_first_moves_and_removes_and_an_empty_repository_leaves() {
    let mut config = GitRules::default();
    let repo = Some("C:\\work\\repo\\.git");
    for name in ["one", "two", "three"] {
        config.edit(
            Operation::Delete,
            repo,
            None,
            RuleChange::Save(rule(name, &[name], CheckLevel::Name)),
        );
    }
    let names = |config: &GitRules| -> Vec<String> {
        config
            .rules(Operation::Delete, repo)
            .iter()
            .map(|rule| rule.name.clone())
            .collect()
    };
    assert_eq!(names(&config), ["three", "two", "one"]);
    assert!(!config.edit(Operation::Delete, repo, Some(0), RuleChange::MoveEarlier));
    assert!(config.edit(Operation::Delete, repo, Some(0), RuleChange::MoveLater));
    assert_eq!(names(&config), ["two", "three", "one"]);
    assert!(!config.edit(Operation::Delete, repo, Some(2), RuleChange::MoveLater));
    assert!(config.edit(Operation::Delete, repo, Some(2), RuleChange::MoveEarlier));
    assert_eq!(names(&config), ["two", "one", "three"]);
    let four = RuleChange::Save(rule("four", &["four"], CheckLevel::Name));
    assert!(config.edit(Operation::Delete, repo, Some(1), four));
    assert_eq!(names(&config), ["two", "four", "three"]);
    assert!(
        !config.edit(Operation::Delete, repo, Some(3), RuleChange::Remove),
        "gone in the meantime"
    );
    for _ in 0..3 {
        assert!(config.edit(Operation::Delete, repo, Some(0), RuleChange::Remove));
    }
    assert!(config.repositories.is_empty());
    assert!(!config.edit(Operation::Delete, repo, Some(0), RuleChange::Remove));
}

#[test]
fn an_edit_stays_with_its_operation_and_its_place() {
    let mut rules = GitRules::default();
    let repo = Some("/work/repo/.git");
    let save = |name: &str| RuleChange::Save(rule(name, &[name], CheckLevel::Name));
    rules.edit(Operation::Push, None, None, save("everywhere"));
    rules.edit(Operation::ForcePush, repo, None, save("here"));

    let names = |operation, repository| -> Vec<&str> {
        rules
            .rules(operation, repository)
            .iter()
            .map(|rule| rule.name.as_str())
            .collect()
    };
    assert_eq!(names(Operation::Push, None), ["everywhere"]);
    assert_eq!(names(Operation::ForcePush, repo), ["here"]);
    for (operation, repository) in [
        (Operation::ForcePush, None),
        (Operation::Push, repo),
        (Operation::Delete, repo),
    ] {
        assert!(names(operation, repository).is_empty());
    }
}

/// The names the editor gives.
#[test]
fn a_rule_named_by_its_patterns_is_renamed_with_them() {
    assert_eq!(saved_rule(None, "  ", CheckLevel::Click), None);
    let new = saved_rule(None, "release/*  hotfix/*", CheckLevel::Click).unwrap();
    assert_eq!(
        new,
        rule(
            "release/* hotfix/*",
            &["release/*", "hotfix/*"],
            CheckLevel::Click
        )
    );
    let renamed = saved_rule(Some(&new), "release/*", CheckLevel::Name).unwrap();
    assert_eq!(renamed.name, "release/*");
    let named = rule("Releases", &["release/*"], CheckLevel::Name);
    assert_eq!(
        saved_rule(Some(&named), "release/* rc/*", CheckLevel::Forbid)
            .unwrap()
            .name,
        "Releases"
    );
    assert_eq!(
        editor_levels(true),
        [CheckLevel::Click, CheckLevel::Name, CheckLevel::Forbid]
    );
    assert_eq!(editor_levels(false), CheckLevel::ALL);
    assert_eq!(
        editor_level(None, Operation::Delete, false),
        CheckLevel::Click
    );
    assert_eq!(
        editor_level(None, Operation::Delete, true),
        CheckLevel::Name
    );
    assert_eq!(
        editor_level(Some(&named), Operation::Push, true),
        CheckLevel::Name
    );
}

/// The preview's words.
#[test]
fn the_preview_says_which_rule_decides_and_what_the_remote_could_change() {
    let mut config = GitRules::default();
    config.global.set(
        Operation::Delete,
        vec![rule("Drafts", &["agent/*"], CheckLevel::None)],
    );
    assert_eq!(
        config.preview(Operation::Delete, "agent/x", None, DeletionPreview::DependsOnRemote),
        (
            CheckLevel::None,
            "Matches rule \u{201c}Drafts\u{201d}. If this is the remote\u{2019}s default branch: Confirm + type repository name."
                .to_owned()
        )
    );
    assert_eq!(
        config.preview(Operation::Delete, "main", None, DeletionPreview::BuiltIn),
        (
            CheckLevel::Name,
            "Uses the Protected branches rule.".to_owned()
        )
    );
    assert_eq!(
        config.preview(
            Operation::Push,
            "feature/x",
            None,
            DeletionPreview::ProjectRule
        ),
        (CheckLevel::None, "Uses the default for Push.".to_owned())
    );
    assert_eq!(
        config.preview(
            Operation::Delete,
            "feature/x",
            None,
            DeletionPreview::IncludedRule
        ),
        (
            CheckLevel::Name,
            "Uses the Protected branches rule.".to_owned()
        )
    );
}
