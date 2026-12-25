//! Git protection's rules as the settings page reads, edits and writes them, with every word
//! of the page and its editors. The Mac page asks through `git_rules_bridge`.
//!
//! The executor reads the same file with a reader of its own (`native/git-protection`,
//! `levels.rs`), which this one must not contradict: the cases in
//! `native/git-protection/tests/fixtures` are read by the executor's tests and by this core's. Reading and writing the file, and asking Git about a branch, are the caller's
//! (ADR-0030).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent_install::{SwiftWriter, swift_pretty};

/// The file's name in the app's folder.
pub const FILE_NAME: &str = "git-branch-types.json";

/// The most a rules file may hold: 1 MiB.
pub const MAX_BYTES: usize = 1024 * 1024;

/// How a Git operation is checked, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckLevel {
    /// No window: the agent's own command goes through.
    None,
    /// One confirmation.
    Click,
    /// Confirmation plus typing the repository name.
    Name,
    /// Always refused; the person runs the command from a terminal.
    Forbid,
}

impl CheckLevel {
    /// Every level, weakest first, as a picker lists them.
    pub const ALL: [Self; 4] = [Self::None, Self::Click, Self::Name, Self::Forbid];

    /// What the page calls it.
    pub fn title(self) -> &'static str {
        match self {
            Self::None => "Allow",
            Self::Click => "Confirm",
            Self::Name => "Confirm + type repository name",
            Self::Forbid => "Block",
        }
    }
}

/// The Git operations the rules choose a check for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operation {
    Push,
    ForcePush,
    Delete,
}

impl Operation {
    /// In the order of the page's segments.
    pub const ALL: [Self; 3] = [Self::Push, Self::ForcePush, Self::Delete];

    /// The check of a branch no rule names.
    pub fn default_level(self) -> CheckLevel {
        match self {
            Self::Push => CheckLevel::None,
            Self::ForcePush => CheckLevel::Name,
            Self::Delete => CheckLevel::Click,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Push => "Push",
            Self::ForcePush => "Force Push",
            Self::Delete => "Delete Remote Branch",
        }
    }

    /// What one of its rules is called.
    pub fn rule_title(self) -> &'static str {
        match self {
            Self::Push => "Push Rule",
            Self::ForcePush => "Force-Push Rule",
            Self::Delete => "Deletion Rule",
        }
    }
}

/// A named group of branches, chosen by glob patterns on the branch name. Unknown fields are
/// ignored, as both other readers ignore them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRule {
    pub name: String,
    pub patterns: Vec<String>,
    pub level: CheckLevel,
}

/// The rules of the three operations, for all repositories or for one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationRules {
    /// Absent when empty: a file version 2 wrote before pushes had rules reads the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    push: Option<Vec<BranchRule>>,
    force_push: Vec<BranchRule>,
    delete: Vec<BranchRule>,
}

impl OperationRules {
    pub fn get(&self, operation: Operation) -> &[BranchRule] {
        match operation {
            Operation::Push => self.push.as_deref().unwrap_or_default(),
            Operation::ForcePush => &self.force_push,
            Operation::Delete => &self.delete,
        }
    }

    pub fn set(&mut self, operation: Operation, rules: Vec<BranchRule>) {
        match operation {
            Operation::Push => self.push = (!rules.is_empty()).then_some(rules),
            Operation::ForcePush => self.force_push = rules,
            Operation::Delete => self.delete = rules,
        }
    }

    pub fn is_empty(&self) -> bool {
        Operation::ALL
            .iter()
            .all(|operation| self.get(*operation).is_empty())
    }
}

/// The two rules every operation has besides the patterns: for a branch no pattern names, and the
/// least check for a protected branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultRule {
    Unmatched,
    Protected,
}

impl DefaultRule {
    pub const ALL: [Self; 2] = [Self::Unmatched, Self::Protected];

    /// The level when nobody changed it.
    pub fn factory_level(self, operation: Operation) -> CheckLevel {
        match self {
            Self::Protected => CheckLevel::Name,
            Self::Unmatched => operation.default_level(),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Unmatched => "Default",
            Self::Protected => "Protected branches",
        }
    }

    /// Its row's title: a repository's rules inherit the default for unmatched branches.
    pub fn row_title(self, one_repository: bool) -> &'static str {
        if self == Self::Unmatched && one_repository {
            "Inherited default"
        } else {
            self.title()
        }
    }

    /// The line under its row's title.
    pub fn hint(self, operation: Operation) -> &'static str {
        match (self, operation) {
            (Self::Unmatched, _) => "Other branches with no matching rule",
            (Self::Protected, Operation::Push) => "main and master",
            (Self::Protected, _) => {
                "main, master, the remote\u{2019}s default branch, and branches protected in Git"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LevelOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    push: Option<CheckLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    force_push: Option<CheckLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delete: Option<CheckLevel>,
}

impl LevelOverrides {
    fn get(self, operation: Operation) -> Option<CheckLevel> {
        match operation {
            Operation::Push => self.push,
            Operation::ForcePush => self.force_push,
            Operation::Delete => self.delete,
        }
    }

    fn set(&mut self, operation: Operation, level: Option<CheckLevel>) {
        match operation {
            Operation::Push => self.push = level,
            Operation::ForcePush => self.force_push = level,
            Operation::Delete => self.delete = level,
        }
    }

    fn is_empty(self) -> bool {
        self.push.is_none() && self.force_push.is_none() && self.delete.is_none()
    }
}

/// The whole file, version 2.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRules {
    version: u32,
    pub enabled: bool,
    pub global: OperationRules,
    /// By the repository's common Git folder, as the executor finds it.
    pub repositories: BTreeMap<String, OperationRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    defaults: Option<LevelOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_branches: Option<LevelOverrides>,
    /// Lets the Windows confirmation window take a program's input (ADR-0037). Only the Windows
    /// page writes it, and only while it is on; a change from the Mac page keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_accepts_program_input: Option<bool>,
}

impl Default for GitRules {
    fn default() -> Self {
        Self {
            version: 2,
            enabled: true,
            global: OperationRules::default(),
            repositories: BTreeMap::new(),
            defaults: None,
            protected_branches: None,
            window_accepts_program_input: None,
        }
    }
}

/// Why a rules file was not read or not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RulesError {
    TooLarge,
    UnknownVersion(i64),
    /// Not JSON, or not the shape of its version.
    Unreadable,
}

impl RulesError {
    /// What the page says after `COULD_NOT_READ`.
    pub fn text(&self) -> String {
        match self {
            Self::TooLarge => "The Git protection rules file is too large (maximum 1 MB).".into(),
            Self::UnknownVersion(version) => format!(
                "The branch rules file has version {version}, which this Agent Watch cannot read."
            ),
            Self::Unreadable => {
                "The data couldn\u{2019}t be read because it isn\u{2019}t in the correct format."
                    .into()
            }
        }
    }
}

#[derive(Deserialize)]
struct Version {
    version: i64,
}

#[derive(Deserialize)]
struct LegacyTable {
    types: Vec<BranchRule>,
}

/// One change of a rule from the rule editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleChange {
    /// In place of the rule edited, or first in the list for a new one.
    Save(BranchRule),
    /// One place earlier.
    MoveEarlier,
    /// One place later.
    MoveLater,
    Remove,
}

/// What Git says about a branch before the remote is asked for its default branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeletionPreview {
    /// `main` or `master`.
    BuiltIn,
    /// The repository's own `mothership.protectedBranch` names it.
    ProjectRule,
    /// A file the repository's configuration includes names it.
    IncludedRule,
    /// Protected only if it is the remote's default branch.
    DependsOnRemote,
}

impl GitRules {
    /// The rules a file's text holds: a version 1 table carries over to both editable operations,
    /// each with a copy of its own.
    ///
    /// # Errors
    ///
    /// When the text is too long, has a version this app does not know, or is not a rules file.
    pub fn parse(text: &str) -> Result<Self, RulesError> {
        if text.len() > MAX_BYTES {
            return Err(RulesError::TooLarge);
        }
        let version = serde_json::from_str::<Version>(text)
            .map_err(|_| RulesError::Unreadable)?
            .version;
        match version {
            1 => {
                let old: LegacyTable =
                    serde_json::from_str(text).map_err(|_| RulesError::Unreadable)?;
                let mut rules = Self::default();
                rules.global.force_push.clone_from(&old.types);
                rules.global.delete = old.types;
                Ok(rules)
            }
            2 => serde_json::from_str(text).map_err(|_| RulesError::Unreadable),
            other => Err(RulesError::UnknownVersion(other)),
        }
    }

    /// The file's bytes, as Foundation writes them: keys sorted, indented by two spaces, `/` as it is.
    ///
    /// # Errors
    ///
    /// When they would be more than the file may hold.
    pub fn bytes(&self) -> Result<Vec<u8>, RulesError> {
        let value = serde_json::to_value(self).map_err(|_| RulesError::Unreadable)?;
        let bytes =
            swift_pretty(&value, SwiftWriter::Serialization).ok_or(RulesError::Unreadable)?;
        if bytes.len() > MAX_BYTES {
            return Err(RulesError::TooLarge);
        }
        Ok(bytes)
    }

    /// Whether the Windows confirmation window takes a program's input (ADR-0037).
    pub fn window_accepts_program_input(&self) -> bool {
        self.window_accepts_program_input == Some(true)
    }

    /// Turning it off takes the field out, so the file reads as one nobody changed.
    pub fn set_window_accepts_program_input(&mut self, on: bool) {
        self.window_accepts_program_input = on.then_some(true);
    }

    pub fn default_level(&self, rule: DefaultRule, operation: Operation) -> CheckLevel {
        let levels = match rule {
            DefaultRule::Protected => self.protected_branches,
            DefaultRule::Unmatched => self.defaults,
        };
        levels
            .and_then(|levels| levels.get(operation))
            .unwrap_or_else(|| rule.factory_level(operation))
    }

    /// A level equal to the original one is written as no change at all.
    pub fn set_default_level(
        &mut self,
        level: CheckLevel,
        rule: DefaultRule,
        operation: Operation,
    ) {
        let changed = (level != rule.factory_level(operation)).then_some(level);
        let slot = match rule {
            DefaultRule::Unmatched => &mut self.defaults,
            DefaultRule::Protected => &mut self.protected_branches,
        };
        let mut levels = slot.unwrap_or_default();
        levels.set(operation, changed);
        *slot = (!levels.is_empty()).then_some(levels);
    }

    /// The rules of an operation, for all repositories or for the one whose key is given.
    pub fn rules(&self, operation: Operation, repository: Option<&str>) -> &[BranchRule] {
        match repository {
            None => self.global.get(operation),
            Some(key) => self
                .repositories
                .get(key)
                .map_or(&[], |rules| rules.get(operation)),
        }
    }

    /// Does an editor's change to the rule at `index` (none for a new one). A repository left
    /// with no rules leaves the file. Returns whether anything changed.
    pub fn edit(
        &mut self,
        operation: Operation,
        repository: Option<&str>,
        index: Option<usize>,
        change: RuleChange,
    ) -> bool {
        let mut list = self.rules(operation, repository).to_vec();
        let changed = match (change, index) {
            (RuleChange::Save(rule), Some(index)) => {
                list.get_mut(index).map(|slot| *slot = rule).is_some()
            }
            (RuleChange::Save(rule), None) => {
                list.insert(0, rule);
                true
            }
            (RuleChange::MoveEarlier, Some(index)) if index > 0 && index < list.len() => {
                list.swap(index, index - 1);
                true
            }
            (RuleChange::MoveLater, Some(index)) if index + 1 < list.len() => {
                list.swap(index, index + 1);
                true
            }
            (RuleChange::Remove, Some(index)) if index < list.len() => {
                list.remove(index);
                true
            }
            _ => false,
        };
        if !changed {
            return false;
        }
        match repository {
            None => self.global.set(operation, list),
            Some(key) => {
                let mut scoped = self.repositories.remove(key).unwrap_or_default();
                scoped.set(operation, list);
                if !scoped.is_empty() {
                    self.repositories.insert(key.to_owned(), scoped);
                }
            }
        }
        true
    }

    /// The level for `branch`, read both as written and with letter case ignored, whichever is
    /// stronger — as the executor reads it (`BranchRules::selected`) — and the rule it comes
    /// from, if one does.
    pub fn level(
        &self,
        operation: Operation,
        branch: &str,
        repository: Option<&str>,
        protected: bool,
    ) -> (CheckLevel, Option<&str>) {
        let exact = self.level_read(operation, branch, repository, protected, false);
        let folded = self.level_read(operation, branch, repository, protected, true);
        if folded.0 > exact.0 { folded } else { exact }
    }

    fn level_read(
        &self,
        operation: Operation,
        branch: &str,
        repository: Option<&str>,
        protected: bool,
        folded: bool,
    ) -> (CheckLevel, Option<&str>) {
        let lowered = branch.to_lowercase();
        let matching = |rules: &'_ [BranchRule]| -> Option<usize> {
            rules.iter().position(|rule| {
                rule.patterns.iter().any(|pattern| {
                    if folded {
                        pattern_matches(&pattern.to_lowercase(), &lowered)
                    } else {
                        pattern_matches(pattern, branch)
                    }
                })
            })
        };
        let global_rules = self.global.get(operation);
        let global = matching(global_rules).and_then(|index| global_rules.get(index));
        let fallback = self.default_level(
            if protected {
                DefaultRule::Protected
            } else {
                DefaultRule::Unmatched
            },
            operation,
        );
        let level = global.map_or(fallback, |rule| rule.level);
        // A repository's rule counts only where it is stricter than what applies anyway.
        let floor = if protected {
            level.max(fallback)
        } else {
            level
        };
        if let Some(key) = repository
            && let Some(local_rules) = self.repositories.get(key)
        {
            let local_rules = local_rules.get(operation);
            if let Some(local) = matching(local_rules).and_then(|index| local_rules.get(index))
                && local.level > floor
            {
                return (local.level, Some(local.name.as_str()));
            }
        }
        if protected && level < fallback {
            return (fallback, None);
        }
        (level, global.map(|rule| rule.name.as_str()))
    }

    /// What the preview says for a branch Git told about: the level and why.
    pub fn preview(
        &self,
        operation: Operation,
        branch: &str,
        repository: Option<&str>,
        evidence: DeletionPreview,
    ) -> (CheckLevel, String) {
        let protected = evidence == DeletionPreview::BuiltIn
            || (operation != Operation::Push && evidence != DeletionPreview::DependsOnRemote);
        let (level, source) = self.level(operation, branch, repository, protected);
        let mut reason = match source {
            Some(name) => format!("Matches rule \u{201c}{name}\u{201d}."),
            None if protected => "Uses the Protected branches rule.".to_owned(),
            None => format!("Uses the default for {}.", operation.title()),
        };
        if operation != Operation::Push && evidence == DeletionPreview::DependsOnRemote {
            let remote = self.level(operation, branch, repository, true).0;
            if remote != level {
                reason = format!(
                    "{reason} If this is the remote\u{2019}s default branch: {}.",
                    remote.title()
                );
            }
        }
        (level, reason)
    }
}

/// How long the page waits after a key before it asks Git about the branch typed so far.
pub const PREVIEW_PAUSE: Duration = Duration::from_millis(250);

/// The configuration key in which a repository names the branches it protects.
pub const PROTECTED_BRANCH_KEY: &str = "mothership.protectedBranch";

/// Whether a typed name is worth asking Git about: Git itself checks the rest of its form.
pub fn can_name_a_branch(typed: &str) -> bool {
    !typed.is_empty() && !typed.chars().any(char::is_control)
}

/// The values of `PROTECTED_BRANCH_KEY` that name `branch`, each spelling once. Letter case aside,
/// as the executor compares (`protected_branch` in `native/git-protection/src/git.rs`): a server on
/// a file system that ignores case takes `Main` for `main`.
pub fn protected_spellings(branch: &str, values: &[String]) -> Vec<String> {
    let mut found: Vec<String> = values
        .iter()
        .filter(|value| is_same_branch(value, branch))
        .cloned()
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

fn is_same_branch(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

impl DeletionPreview {
    /// What a repository says about `branch`: `own` holds the values of `PROTECTED_BRANCH_KEY` in
    /// its own configuration, `included` those with the files it includes.
    pub fn of(branch: &str, own: &[String], included: &[String]) -> Self {
        if is_same_branch(branch, "main") || is_same_branch(branch, "master") {
            Self::BuiltIn
        } else if own.iter().any(|value| is_same_branch(value, branch)) {
            Self::ProjectRule
        } else if included.iter().any(|value| is_same_branch(value, branch)) {
            Self::IncludedRule
        } else {
            Self::DependsOnRemote
        }
    }
}

/// `*` matches any run of characters, `/` included, so `release/*` covers `release/2026/q1`;
/// `?` matches one character; everything else matches itself. Compared by `char`.
pub fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while let Some(&letter) = name.get(n) {
        match pattern.get(p) {
            Some(&wanted) if wanted == '?' || wanted == letter => {
                p += 1;
                n += 1;
            }
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            _ => match star {
                Some((star_p, star_n)) => {
                    p = star_p + 1;
                    n = star_n + 1;
                    star = Some((star_p, star_n + 1));
                }
                None => return false,
            },
        }
    }
    pattern.iter().skip(p).all(|&letter| letter == '*')
}

/// The patterns typed into the editor's field: separated by white space.
pub fn typed_patterns(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// The rule the editor saves. A rule whose name was its patterns is renamed with them; a name of
/// its own stays. `None` with no pattern typed.
pub fn saved_rule(
    existing: Option<&BranchRule>,
    patterns_text: &str,
    level: CheckLevel,
) -> Option<BranchRule> {
    let patterns = typed_patterns(patterns_text);
    if patterns.is_empty() {
        return None;
    }
    let joined = patterns.join(" ");
    let name = match existing {
        Some(rule) if rule.name != rule.patterns.join(" ") => rule.name.clone(),
        _ => joined,
    };
    Some(BranchRule {
        name,
        patterns,
        level,
    })
}

/// The levels a rule may ask for: a repository's rule can only make a check stricter, so it
/// offers no `Allow`.
pub fn editor_levels(one_repository: bool) -> &'static [CheckLevel] {
    if one_repository {
        &[CheckLevel::Click, CheckLevel::Name, CheckLevel::Forbid]
    } else {
        &CheckLevel::ALL
    }
}

/// The level the editor opens with.
pub fn editor_level(
    existing: Option<&BranchRule>,
    operation: Operation,
    one_repository: bool,
) -> CheckLevel {
    match existing {
        Some(rule) => rule.level,
        None if one_repository => CheckLevel::Name,
        None => operation.default_level(),
    }
}

/// The rule editor's title.
pub fn editor_title(operation: Operation, editing: bool) -> String {
    format!(
        "{} {}",
        if editing { "Edit" } else { "Add" },
        operation.rule_title()
    )
}

/// The title of a default rule's editor.
pub fn default_editor_title(rule: DefaultRule) -> String {
    format!("Edit {}", rule.title())
}

/// The line under an editor's title: where the rule applies.
pub fn editor_place(repository_name: Option<&str>, operation: Operation) -> String {
    format!(
        "{} \u{b7} {}",
        repository_name.unwrap_or("All repositories"),
        operation.title()
    )
}

/// The question before a default rule changes.
pub fn default_change_question(rule: DefaultRule, operation: Operation) -> String {
    format!("Change {} for {}?", rule.title(), operation.title())
}

/// What the question says the change means.
pub fn default_change_message(
    current: CheckLevel,
    level: CheckLevel,
    operation: Operation,
) -> String {
    let consequence = if level < current {
        match operation {
            Operation::Push => "Agents may send changes to shared branches with fewer checks.",
            Operation::ForcePush => "Agents may overwrite shared branch history with fewer checks.",
            Operation::Delete => "Agents may delete remote branches with fewer checks.",
        }
    } else {
        "Future matching commands may require an extra confirmation or be blocked."
    };
    format!(
        "This changes Git Protection for all repositories and connected agent profiles. {} \u{2192} {}. {consequence}",
        current.title(),
        level.title()
    )
}

/// The footnote under the branch rules.
pub fn rules_footnote(one_repository: bool) -> &'static str {
    if one_repository {
        "The first matching repository rule can make the global check stricter. Linked working copies use the same rules."
    } else {
        "The first matching pattern applies. Its check can strengthen the Protected branches rule."
    }
}

/// What the preview says before it has a repository and a branch.
pub fn preview_prompt(operation: Operation) -> String {
    format!(
        "Choose a repository and enter a branch name to preview {}.",
        operation.title()
    )
}

/// The switch's line under its title.
pub fn switch_hint(enabled: bool) -> &'static str {
    if enabled {
        "Checks Git commands from connected agent profiles."
    } else {
        "Protection is off for all profiles. Hooks and rules are saved."
    }
}

pub const SWITCH_TITLE: &str = "Protect Git commands";
pub const SWITCH_FOOTNOTE: &str = "Agent Watch reads the text of each Git command, and some ways of writing one escape it. To make sure no agent pushes to main, also protect the branch on GitHub or GitLab.";
pub const DISABLE_QUESTION: &str = "Turn off Git Protection?";
pub const DISABLE_MESSAGE: &str = "Agent Watch will stop checking Git commands in all connected profiles. Agents can push to protected branches, rewrite history, or delete remote branches without an Agent Watch confirmation. Your hooks and rules are saved.";
pub const DISABLE_BUTTON: &str = "Turn Off Protection";
pub const PROFILES_HEADING: &str = "Agent profiles";
pub const RULES_HEADING: &str = "Branch rules";
pub const PREVIEW_BUTTON: &str = "Preview a Branch";
pub const RULE_SCOPE: &str = "Rule scope";
pub const ALL_REPOSITORIES: &str = "All repositories";
pub const ONE_REPOSITORY: &str = "One repository\u{2026}";
pub const REPOSITORY: &str = "Repository";
pub const CHOOSE_FOLDER: &str = "Choose Folder\u{2026}";
pub const PREVIEW_HEADING: &str = "Preview a branch";
pub const BRANCH: &str = "Branch";
pub const BRANCH_PROMPT: &str = "release/2026.11";
pub const PROTECTION_OFF: &str = "Protection is off";
pub const PROTECTION_OFF_HINT: &str = "Agent Watch skips this check while Git Protection is off.";
pub const REMOVE_PROJECT_RULE: &str = "Remove Repository\u{2019}s Existing Rule\u{2026}";
pub const PROJECT_RULE_QUESTION: &str =
    "Remove this repository\u{2019}s existing protection for this branch?";
pub const PROJECT_RULE_MESSAGE: &str =
    "Other rules and the remote\u{2019}s default branch can still require a check.";
pub const REMOVE_RULE: &str = "Remove Rule";
pub const PATTERN_LABEL: &str = "Branch pattern";
pub const PATTERN_PROMPT: &str = "release/*";
pub const ACTION_LABEL: &str = "Agent action";
pub const PATTERN_NOTE: &str =
    "Use * for any characters, including /. Separate multiple patterns with spaces.";
pub const MOVE_EARLIER: &str = "Move Earlier";
pub const MOVE_LATER: &str = "Move Later";
pub const REMOVE_RULE_ASK: &str = "Remove Rule\u{2026}";
pub const REMOVE_RULE_QUESTION: &str = "Remove this branch rule?";
pub const ADD_RULE: &str = "Add Rule";
pub const SAVE_RULE: &str = "Save Rule";
pub const SAVE_DEFAULT: &str = "Save Rule\u{2026}";
pub const ORIGINAL_DEFAULT: &str = "Use Original Default";
pub const CHANGE_RULE: &str = "Change Rule";
pub const EDIT: &str = "Edit\u{2026}";
pub const CANCEL: &str = "Cancel";
pub const COULD_NOT_SAVE_RULE: &str = "Could not save the rule. ";
pub const COULD_NOT_READ: &str = "Could not read Git protection rules. Built-in checks apply. ";
pub const COULD_NOT_CHANGE: &str = "Could not change Git Protection. ";
pub const NOT_A_REPOSITORY: &str = "Choose a folder in a Git repository.";
pub const INVALID_BRANCH: &str = "Enter a valid branch name, such as release.";
pub const UNREADABLE_REPOSITORY: &str =
    "Could not read this repository\u{2019}s Git configuration. Choose a Git working folder.";
pub const PROJECT_RULE_NOT_SAVED: &str =
    "Git could not save this project rule. Check write access and retry.";

/// The add button of the shown operation.
pub fn add_rule_button(operation: Operation) -> String {
    format!("Add {}\u{2026}", operation.rule_title())
}

/// A profile's Git hook, as its row says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileHook {
    Registered,
    NeedsRepair,
    Absent,
    /// Being read for the first time.
    Checking,
    /// Its reading failed.
    Unavailable,
}

impl ProfileHook {
    pub fn status(self) -> &'static str {
        match self {
            Self::Registered => "Installed",
            Self::NeedsRepair => "Needs repair",
            Self::Absent => "Not installed",
            Self::Checking => "Checking\u{2026}",
            Self::Unavailable => "Status unavailable",
        }
    }

    /// The row's button, if it has one.
    pub fn button(self) -> Option<&'static str> {
        match self {
            Self::Registered => Some("Remove\u{2026}"),
            Self::NeedsRepair => Some("Repair\u{2026}"),
            Self::Absent => Some("Install\u{2026}"),
            Self::Unavailable => Some("Retry"),
            Self::Checking => None,
        }
    }

    /// How the row's mark is coloured.
    pub const fn tone(self) -> HookTone {
        match self {
            Self::Registered => HookTone::Good,
            Self::NeedsRepair => HookTone::Warning,
            Self::Absent | Self::Checking | Self::Unavailable => HookTone::Plain,
        }
    }

    /// What the row's button does.
    pub const fn press(self) -> HookPress {
        match self {
            Self::Registered => HookPress::AskToRemove,
            Self::NeedsRepair | Self::Absent => HookPress::Install,
            Self::Unavailable => HookPress::ReadAgain,
            Self::Checking => HookPress::Nothing,
        }
    }

    /// Whether the row says anything of Codex's trust in the hook: only of a hook that is there.
    pub fn speaks_of_trust(self, codex: bool) -> bool {
        codex && self == Self::Registered
    }

    /// The line under the row, for the agent the profile is of.
    pub fn note(self, codex: bool) -> Option<&'static str> {
        match self {
            Self::Registered if codex => Some(
                "In Codex, review hook trust in Settings \u{2192} Hooks or /hooks, then open a new chat.",
            ),
            Self::Registered => Some("Open a new Claude Code chat to load the installed hook."),
            Self::NeedsRepair => {
                Some("Agent Watch found an outdated or customized Git hook in this profile.")
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTone {
    Good,
    Warning,
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookPress {
    /// The removal is asked about first.
    AskToRemove,
    Install,
    ReadAgain,
    Nothing,
}

/// The Windows switch of ADR-0037, which the Mac page does not have: it lets voice control and
/// remote-input tools confirm, and with them any program of the account.
pub const PROGRAM_INPUT_TITLE: &str = "Accept confirmations typed by other programs";
pub const PROGRAM_INPUT_HINT: &str = "For voice control and remote-input tools. Off, the confirmation window takes only the keyboard and mouse.";
pub const PROGRAM_INPUT_QUESTION: &str = "Accept confirmations typed by other programs?";
pub const PROGRAM_INPUT_MESSAGE: &str = "Any program running under your account could then confirm a Git command for an agent, as an unprotected window would. Turn this on only for a tool you need to answer the window.";
pub const PROGRAM_INPUT_BUTTON: &str = "Accept Program Input";

pub const REMOVE_HOOK_QUESTION: &str = "Remove Git hook?";
pub const REMOVE_HOOK: &str = "Remove Hook";

/// What the question before a hook's removal says.
pub fn remove_hook_message(client: &str) -> String {
    format!(
        "Commands from this {client} profile will stop going through Agent Watch\u{2019}s Git checks."
    )
}
