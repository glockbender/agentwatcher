//! Git protection's rules for a shell that asks through the bridge (`git_rules`): what the
//! settings page shows, each change to the file, the preview of a branch, and the page's words.
//!
//! The shell holds the file's bytes between questions and sends them with each. A change answers
//! with the bytes to write, so the file has one writer's form, and a file this app cannot read is
//! an answer with its sentence, not a failure: the page shows it.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::git_rules::{
    self, CheckLevel, DefaultRule, DeletionPreview, GitRules, Operation, ProfileHook, RuleChange,
    RulesError, editor_level, editor_levels, saved_rule, typed_patterns,
};
use crate::wire::AgentSource;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum OperationName {
    Push,
    ForcePush,
    Delete,
}

impl From<OperationName> for Operation {
    fn from(name: OperationName) -> Self {
        match name {
            OperationName::Push => Self::Push,
            OperationName::ForcePush => Self::ForcePush,
            OperationName::Delete => Self::Delete,
        }
    }
}

impl From<Operation> for OperationName {
    fn from(operation: Operation) -> Self {
        match operation {
            Operation::Push => Self::Push,
            Operation::ForcePush => Self::ForcePush,
            Operation::Delete => Self::Delete,
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum DefaultName {
    Unmatched,
    Protected,
}

impl From<DefaultName> for DefaultRule {
    fn from(name: DefaultName) -> Self {
        match name {
            DefaultName::Unmatched => Self::Unmatched,
            DefaultName::Protected => Self::Protected,
        }
    }
}

impl From<DefaultRule> for DefaultName {
    fn from(rule: DefaultRule) -> Self {
        match rule {
            DefaultRule::Unmatched => Self::Unmatched,
            DefaultRule::Protected => Self::Protected,
        }
    }
}

/// What Git told the shell about a branch.
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Evidence {
    BuiltIn,
    ProjectRule,
    IncludedRule,
    DependsOnRemote,
}

impl From<DeletionPreview> for Evidence {
    fn from(preview: DeletionPreview) -> Self {
        match preview {
            DeletionPreview::BuiltIn => Self::BuiltIn,
            DeletionPreview::ProjectRule => Self::ProjectRule,
            DeletionPreview::IncludedRule => Self::IncludedRule,
            DeletionPreview::DependsOnRemote => Self::DependsOnRemote,
        }
    }
}

impl From<Evidence> for DeletionPreview {
    fn from(evidence: Evidence) -> Self {
        match evidence {
            Evidence::BuiltIn => Self::BuiltIn,
            Evidence::ProjectRule => Self::ProjectRule,
            Evidence::IncludedRule => Self::IncludedRule,
            Evidence::DependsOnRemote => Self::DependsOnRemote,
        }
    }
}

/// A question about the file's bytes. `repository` is the key of the one whose rules are meant,
/// `null` for the rules of all.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// The page for one operation. `oneRepository` with no `repository` is the page before a
    /// repository is chosen: it has no rules to show.
    #[serde(rename_all = "camelCase")]
    Page {
        operation: OperationName,
        one_repository: bool,
        repository: Option<String>,
    },
    /// The check a branch would get, and why.
    Preview {
        operation: OperationName,
        branch: String,
        repository: Option<String>,
        evidence: Evidence,
    },
    Change {
        change: Change,
    },
}

/// One change to the file.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Change {
    Enabled {
        on: bool,
    },
    Default {
        rule: DefaultName,
        operation: OperationName,
        level: CheckLevel,
    },
    /// The editor's save: `index` is the rule edited, `null` for a new one, and `patterns` what
    /// its field holds.
    Save {
        operation: OperationName,
        repository: Option<String>,
        index: Option<usize>,
        patterns: String,
        level: CheckLevel,
    },
    Move {
        operation: OperationName,
        repository: Option<String>,
        index: usize,
        earlier: bool,
    },
    Remove {
        operation: OperationName,
        repository: Option<String>,
        index: usize,
    },
}

/// A question about no file.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The rules nobody changed, as the file would hold them: what a missing file says.
    Original,
    /// Everything the page says that does not depend on the rules.
    Words,
    /// A rule's editor as it opens. `level` is the rule's own, `null` for a new rule;
    /// `repository` is the chosen one's name.
    #[serde(rename_all = "camelCase")]
    Editor {
        operation: OperationName,
        one_repository: bool,
        repository: Option<String>,
        level: Option<CheckLevel>,
    },
    /// Whether the editor's field holds a pattern to save.
    HasPatterns { text: String },
    /// A default rule's editor as it opens.
    #[serde(rename_all = "camelCase")]
    DefaultEditor {
        default_rule: DefaultName,
        operation: OperationName,
    },
    /// The question before a default rule changes, and whether the change checks less.
    #[serde(rename_all = "camelCase")]
    DefaultQuestion {
        default_rule: DefaultName,
        operation: OperationName,
        current: CheckLevel,
        level: CheckLevel,
    },
    /// Whether a typed name is worth asking Git about.
    CanNameABranch { typed: String },
    /// What a repository says about a branch, from the values of its protected-branch key: in its
    /// own configuration, and with the files it includes.
    Evidence {
        branch: String,
        own: Vec<String>,
        included: Vec<String>,
    },
    /// Which of those values name the branch, each spelling once.
    ProtectedSpellings { branch: String, values: Vec<String> },
    /// What a profile's row says of its Git hook: `registered`, `needsRepair`, `absent`,
    /// `checking` or `unavailable`.
    Profile { agent: String, hook: String },
}

/// `{"problem": sentence}` for bytes that are not a rules file; otherwise the page, the preview,
/// or `{"document": text}` with the file to write. A change to a rule that is not there any more
/// gives the file back as it was, in this writer's form.
pub(crate) fn read(reading: Reading, bytes: &[u8]) -> Option<Value> {
    let parsed = std::str::from_utf8(bytes)
        .map_err(|_| {
            if bytes.len() > git_rules::MAX_BYTES {
                RulesError::TooLarge
            } else {
                RulesError::Unreadable
            }
        })
        .and_then(GitRules::parse);
    let mut rules = match parsed {
        Ok(rules) => rules,
        Err(error) => return Some(problem(&error)),
    };
    Some(match reading {
        Reading::Page {
            operation,
            one_repository,
            repository,
        } => page(
            &rules,
            operation.into(),
            one_repository,
            repository.as_deref(),
        ),
        Reading::Preview {
            operation,
            branch,
            repository,
            evidence,
        } => {
            let (level, reason) = rules.preview(
                operation.into(),
                &branch,
                repository.as_deref(),
                evidence.into(),
            );
            json!({ "title": level.title(), "reason": reason })
        }
        Reading::Change { change } => {
            apply(&mut rules, change)?;
            document(&rules)?
        }
    })
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Original => document(&GitRules::default())?,
        Rule::Words => words(),
        Rule::Editor {
            operation,
            one_repository,
            repository,
            level,
        } => {
            let operation = Operation::from(operation);
            json!({
                "title": git_rules::editor_title(operation, level.is_some()),
                "place": git_rules::editor_place(repository.as_deref(), operation),
                "levels": levels(editor_levels(one_repository)),
                "level": level.unwrap_or_else(|| editor_level(None, operation, one_repository)),
                "save": if level.is_some() { git_rules::SAVE_RULE } else { git_rules::ADD_RULE },
            })
        }
        Rule::HasPatterns { text } => json!(!typed_patterns(&text).is_empty()),
        Rule::DefaultEditor {
            default_rule,
            operation,
        } => {
            let (rule, operation) = (DefaultRule::from(default_rule), Operation::from(operation));
            json!({
                "title": git_rules::default_editor_title(rule),
                "place": git_rules::editor_place(None, operation),
                "levels": levels(&CheckLevel::ALL),
                "original": rule.factory_level(operation),
            })
        }
        Rule::DefaultQuestion {
            default_rule,
            operation,
            current,
            level,
        } => {
            let operation = Operation::from(operation);
            json!({
                "question": git_rules::default_change_question(default_rule.into(), operation),
                "message": git_rules::default_change_message(current, level, operation),
                "weakens": level < current,
            })
        }
        Rule::CanNameABranch { typed } => json!(git_rules::can_name_a_branch(&typed)),
        Rule::Evidence {
            branch,
            own,
            included,
        } => json!(Evidence::from(DeletionPreview::of(
            &branch, &own, &included
        ))),
        Rule::ProtectedSpellings { branch, values } => {
            json!(git_rules::protected_spellings(&branch, &values))
        }
        Rule::Profile { agent, hook } => {
            let source = AgentSource::named(&agent)?;
            let hook = match hook.as_str() {
                "registered" => ProfileHook::Registered,
                "needsRepair" => ProfileHook::NeedsRepair,
                "absent" => ProfileHook::Absent,
                "checking" => ProfileHook::Checking,
                "unavailable" => ProfileHook::Unavailable,
                _ => return None,
            };
            json!({
                "client": source.shown_name(),
                "status": hook.status(),
                "button": hook.button(),
                "note": hook.note(source == AgentSource::Codex),
                "removeMessage": git_rules::remove_hook_message(source.shown_name()),
            })
        }
    })
}

fn problem(error: &RulesError) -> Value {
    json!({ "problem": error.text() })
}

fn document(rules: &GitRules) -> Option<Value> {
    Some(match rules.bytes() {
        Ok(bytes) => json!({ "document": String::from_utf8(bytes).ok()? }),
        Err(error) => problem(&error),
    })
}

fn levels(offered: &[CheckLevel]) -> Value {
    json!(
        offered
            .iter()
            .map(|level| json!({ "level": level, "title": level.title() }))
            .collect::<Vec<_>>()
    )
}

fn page(
    rules: &GitRules,
    operation: Operation,
    one_repository: bool,
    repository: Option<&str>,
) -> Value {
    let shown = if one_repository {
        repository.map_or(&[][..], |key| rules.rules(operation, Some(key)))
    } else {
        rules.rules(operation, None)
    };
    json!({
        "enabled": rules.enabled,
        "switchHint": git_rules::switch_hint(rules.enabled),
        "footnote": git_rules::rules_footnote(one_repository),
        "canAddRule": !one_repository || repository.is_some(),
        "defaults": DefaultRule::ALL.iter().map(|rule| {
            let level = rules.default_level(*rule, operation);
            json!({
                "rule": DefaultName::from(*rule),
                "title": rule.title(),
                "rowTitle": rule.row_title(one_repository),
                "hint": rule.hint(operation),
                "level": level,
                "levelTitle": level.title(),
            })
        }).collect::<Vec<_>>(),
        "rules": shown.iter().enumerate().map(|(index, rule)| json!({
            "patterns": rule.patterns.join(" "),
            "level": rule.level,
            "levelTitle": rule.level.title(),
            "canMoveEarlier": index > 0,
            "canMoveLater": index + 1 < shown.len(),
        })).collect::<Vec<_>>(),
    })
}

/// `None` for a save with no pattern in the field: the editor does not offer it.
fn apply(rules: &mut GitRules, change: Change) -> Option<()> {
    match change {
        Change::Enabled { on } => rules.enabled = on,
        Change::Default {
            rule,
            operation,
            level,
        } => rules.set_default_level(level, rule.into(), operation.into()),
        Change::Save {
            operation,
            repository,
            index,
            patterns,
            level,
        } => {
            let operation = Operation::from(operation);
            let repository = repository.as_deref();
            let existing =
                index.and_then(|index| rules.rules(operation, repository).get(index).cloned());
            let saved = saved_rule(existing.as_ref(), &patterns, level)?;
            rules.edit(operation, repository, index, RuleChange::Save(saved));
        }
        Change::Move {
            operation,
            repository,
            index,
            earlier,
        } => {
            let change = if earlier {
                RuleChange::MoveEarlier
            } else {
                RuleChange::MoveLater
            };
            rules.edit(operation.into(), repository.as_deref(), Some(index), change);
        }
        Change::Remove {
            operation,
            repository,
            index,
        } => {
            rules.edit(
                operation.into(),
                repository.as_deref(),
                Some(index),
                RuleChange::Remove,
            );
        }
    }
    Some(())
}

fn words() -> Value {
    let mut words = json!({
        "fileName": git_rules::FILE_NAME,
        "maxBytes": git_rules::MAX_BYTES,
        "protectedBranchKey": git_rules::PROTECTED_BRANCH_KEY,
        "operations": Operation::ALL.iter().map(|operation| json!({
            "operation": OperationName::from(*operation),
            "title": operation.title(),
            "addRule": git_rules::add_rule_button(*operation),
            "previewPrompt": git_rules::preview_prompt(*operation),
        })).collect::<Vec<_>>(),
        "texts": page_texts(),
    });
    if let (Some(Value::Object(texts)), Value::Object(editor)) =
        (words.get_mut("texts"), editor_texts())
    {
        texts.extend(editor);
    }
    words
}

fn page_texts() -> Value {
    json!({
        "switchTitle": git_rules::SWITCH_TITLE,
        "switchFootnote": git_rules::SWITCH_FOOTNOTE,
        "disableQuestion": git_rules::DISABLE_QUESTION,
        "disableMessage": git_rules::DISABLE_MESSAGE,
        "disableButton": git_rules::DISABLE_BUTTON,
        "profilesHeading": git_rules::PROFILES_HEADING,
        "rulesHeading": git_rules::RULES_HEADING,
        "previewButton": git_rules::PREVIEW_BUTTON,
        "ruleScope": git_rules::RULE_SCOPE,
        "allRepositories": git_rules::ALL_REPOSITORIES,
        "oneRepository": git_rules::ONE_REPOSITORY,
        "repository": git_rules::REPOSITORY,
        "chooseFolder": git_rules::CHOOSE_FOLDER,
        "previewHeading": git_rules::PREVIEW_HEADING,
        "branch": git_rules::BRANCH,
        "branchPrompt": git_rules::BRANCH_PROMPT,
        "protectionOff": git_rules::PROTECTION_OFF,
        "protectionOffHint": git_rules::PROTECTION_OFF_HINT,
        "removeProjectRule": git_rules::REMOVE_PROJECT_RULE,
        "projectRuleQuestion": git_rules::PROJECT_RULE_QUESTION,
        "projectRuleMessage": git_rules::PROJECT_RULE_MESSAGE,
        "couldNotRead": git_rules::COULD_NOT_READ,
        "couldNotChange": git_rules::COULD_NOT_CHANGE,
        "notARepository": git_rules::NOT_A_REPOSITORY,
        "invalidBranch": git_rules::INVALID_BRANCH,
        "unreadableRepository": git_rules::UNREADABLE_REPOSITORY,
        "projectRuleNotSaved": git_rules::PROJECT_RULE_NOT_SAVED,
        "removeHookQuestion": git_rules::REMOVE_HOOK_QUESTION,
        "removeHook": git_rules::REMOVE_HOOK,
    })
}

fn editor_texts() -> Value {
    json!({
        "removeRule": git_rules::REMOVE_RULE,
        "patternLabel": git_rules::PATTERN_LABEL,
        "patternPrompt": git_rules::PATTERN_PROMPT,
        "actionLabel": git_rules::ACTION_LABEL,
        "patternNote": git_rules::PATTERN_NOTE,
        "moveEarlier": git_rules::MOVE_EARLIER,
        "moveLater": git_rules::MOVE_LATER,
        "removeRuleAsk": git_rules::REMOVE_RULE_ASK,
        "removeRuleQuestion": git_rules::REMOVE_RULE_QUESTION,
        "saveDefault": git_rules::SAVE_DEFAULT,
        "originalDefault": git_rules::ORIGINAL_DEFAULT,
        "changeRule": git_rules::CHANGE_RULE,
        "edit": git_rules::EDIT,
        "cancel": git_rules::CANCEL,
        "couldNotSaveRule": git_rules::COULD_NOT_SAVE_RULE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::{query, query_about};

    fn result(answer: Option<Vec<u8>>) -> Option<Value> {
        serde_json::from_slice::<Value>(&answer?)
            .ok()?
            .get("result")
            .cloned()
    }

    fn ask(rule: &Value) -> Option<Value> {
        result(query(
            json!({ "op": "gitRulesRule", "rule": rule })
                .to_string()
                .as_bytes(),
        ))
    }

    fn about(file: &str, reading: &Value) -> Option<Value> {
        result(query_about(
            json!({ "op": "gitRules", "reading": reading })
                .to_string()
                .as_bytes(),
            file.as_bytes(),
        ))
    }

    fn original() -> String {
        ask(&json!({ "rule": "original" })).unwrap()["document"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn changed(file: &str, change: &Value) -> String {
        about(file, &json!({ "kind": "change", "change": change })).unwrap()["document"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_rule_is_added_first_and_shown_with_the_places_it_can_move_to() {
        let mut file = original();
        for patterns in ["release/*", "tmp/* agent/*"] {
            file = changed(
                &file,
                &json!({ "kind": "save", "operation": "delete", "repository": null, "index": null,
                    "patterns": patterns, "level": "click" }),
            );
        }
        let page = about(
            &file,
            &json!({ "kind": "page", "operation": "delete", "oneRepository": false, "repository": null }),
        )
        .unwrap();
        assert_eq!(page["enabled"], true);
        assert_eq!(page["canAddRule"], true);
        assert_eq!(
            page["rules"],
            json!([
                { "patterns": "tmp/* agent/*", "level": "click", "levelTitle": "Confirm",
                  "canMoveEarlier": false, "canMoveLater": true },
                { "patterns": "release/*", "level": "click", "levelTitle": "Confirm",
                  "canMoveEarlier": true, "canMoveLater": false },
            ])
        );
        assert_eq!(page["defaults"][1]["rule"], "protected");
        assert_eq!(
            about(
                &file,
                &json!({ "kind": "preview", "operation": "delete", "branch": "agent/x",
                "repository": null, "evidence": "includedRule" })
            )
            .unwrap(),
            json!({ "title": "Confirm + type repository name",
                "reason": "Uses the Protected branches rule." })
        );
    }

    #[test]
    fn a_page_with_no_repository_chosen_offers_no_rule() {
        let page = about(
            &original(),
            &json!({ "kind": "page", "operation": "push", "oneRepository": true, "repository": null }),
        )
        .unwrap();
        assert_eq!(page["canAddRule"], false);
        assert_eq!(page["rules"], json!([]));
        assert_eq!(page["defaults"][0]["rowTitle"], "Inherited default");
    }

    #[test]
    fn a_file_the_app_cannot_read_is_answered_with_its_sentence_and_never_changed() {
        let change = json!({ "kind": "change", "change": { "kind": "enabled", "on": false } });
        for file in ["{", "", r#"{"version":3,"types":[]}"#] {
            let answer = about(file, &change).unwrap();
            assert!(answer["problem"].is_string(), "{file}");
            assert!(answer.get("document").is_none(), "{file}");
        }
        let answer = result(query_about(
            json!({ "op": "gitRules", "reading": change })
                .to_string()
                .as_bytes(),
            &[0xFF, 0xFE],
        ))
        .unwrap();
        assert!(answer["problem"].is_string());
    }

    /// The Mac page has no switch for it, and must not turn it off for the person (ADR-0037).
    #[test]
    fn a_change_keeps_the_switch_only_the_windows_page_has() {
        let mut rules = GitRules::default();
        rules.set_window_accepts_program_input(true);
        let file = String::from_utf8(rules.bytes().unwrap()).unwrap();
        let after = changed(&file, &json!({ "kind": "enabled", "on": false }));
        let after = GitRules::parse(&after).unwrap();
        assert!(!after.enabled);
        assert!(after.window_accepts_program_input());
    }

    #[test]
    fn a_change_to_a_rule_that_is_gone_changes_nothing() {
        let file = original();
        for change in [
            json!({ "kind": "remove", "operation": "push", "repository": null, "index": 0 }),
            json!({ "kind": "move", "operation": "push", "repository": "/r", "index": 2, "earlier": true }),
            json!({ "kind": "save", "operation": "push", "repository": null, "index": 1,
                "patterns": "x", "level": "none" }),
        ] {
            assert_eq!(changed(&file, &change), file);
        }
    }

    #[test]
    fn the_editors_open_with_the_level_the_rule_has_or_would_get() {
        let editor = |one_repository: bool, level: Option<&str>| {
            ask(&json!({ "rule": "editor", "operation": "delete",
                "oneRepository": one_repository, "repository": null, "level": level }))
            .unwrap()
        };
        assert_eq!(editor(false, None)["level"], "click");
        assert_eq!(editor(false, None)["save"], "Add Rule");
        assert_eq!(editor(true, None)["level"], "name");
        assert_eq!(editor(true, None)["levels"].as_array().unwrap().len(), 3);
        assert_eq!(editor(false, Some("forbid"))["level"], "forbid");
        assert_eq!(editor(false, Some("forbid"))["title"], "Edit Deletion Rule");
        let default = ask(
            &json!({ "rule": "defaultEditor", "defaultRule": "protected",
            "operation": "push" }),
        )
        .unwrap();
        assert_eq!(default["original"], "name");
        assert_eq!(default["title"], "Edit Protected branches");
        let question = ask(
            &json!({ "rule": "defaultQuestion", "defaultRule": "protected",
            "operation": "push", "current": "name", "level": "none" }),
        )
        .unwrap();
        assert_eq!(question["weakens"], true);
        assert_eq!(
            ask(&json!({ "rule": "hasPatterns", "text": " \n" })),
            Some(json!(false))
        );
    }

    #[test]
    fn a_branch_is_named_whatever_its_letter_case() {
        let evidence = |branch: &str, own: &[&str], included: &[&str]| {
            ask(&json!({ "rule": "evidence", "branch": branch, "own": own, "included": included }))
                .unwrap()
        };
        assert_eq!(evidence("MASTER", &[], &[]), "builtIn");
        assert_eq!(
            evidence("release", &["Release"], &["Release"]),
            "projectRule"
        );
        assert_eq!(evidence("release", &[], &["RELEASE"]), "includedRule");
        assert_eq!(
            evidence("release/next", &["release"], &[]),
            "dependsOnRemote"
        );
        assert_eq!(
            ask(&json!({ "rule": "protectedSpellings", "branch": "release",
                "values": ["Release", "other", "release", "Release"] })),
            Some(json!(["Release", "release"]))
        );
        for (typed, can) in [("", false), ("a\u{85}b", false), ("bad..name", true)] {
            assert_eq!(
                ask(&json!({ "rule": "canNameABranch", "typed": typed })),
                Some(json!(can))
            );
        }
    }

    #[test]
    fn a_profiles_row_is_told_apart_by_its_agent() {
        let row = |agent: &str, hook: &str| {
            ask(&json!({ "rule": "profile", "agent": agent, "hook": hook }))
        };
        assert_eq!(
            row("claude", "registered").unwrap()["client"],
            "Claude Code"
        );
        assert_ne!(
            row("claude", "registered").unwrap()["note"],
            row("codex", "registered").unwrap()["note"]
        );
        assert_eq!(row("codex", "checking").unwrap()["button"], Value::Null);
        assert_eq!(row("codex", "elsewhere"), None);
        assert_eq!(row("nobody", "absent"), None);
    }
}
