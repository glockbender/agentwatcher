//! The Git Protection page, Swift's `GitProtectionPane` with `GitProtectionProfiles` and both
//! editors: the switch, Git protection's hook in every agent profile, the branch rules of each
//! operation and the preview of one branch, plus the switch of ADR-0037 that only Windows has.
//!
//! The rules and every word are the core's (`git_rules`); the file, Git and the profiles are
//! `windows-app`'s. Here are the page's state, its drawing into the `GitProtection` global, and its
//! presses. Git can take seconds, so its answers come back from a thread of their own and are
//! taken only while they still answer the question on the page.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use agent_watch_core::AgentSource;
use agent_watch_core::codex_trust::{
    Purpose as TrustPurpose, TRUST_HINT, TRUST_TITLE, TRUSTED, TrustOffer,
};
use agent_watch_core::git_hook_profile::{
    CODEX_RULES_FILE, CODEX_RULES_FOLDER, GitHookAction, GitHookCommand, GitHookRefusal,
    GitHookState, codex_windows_executor, profile_file_name,
};
use agent_watch_core::git_rules::{
    self, CheckLevel, DefaultRule, DeletionPreview, FILE_NAME, GitRules, Operation, ProfileHook,
    RuleChange, editor_level, editor_levels, saved_rule, typed_patterns,
};
use agent_watch_windows::agent_install::also_used_by;
use agent_watch_windows::bare_path::bare_path;
use agent_watch_windows::git_hook::{
    GitHookError, apply_git_hook_written_as, remove_git_hook_and_leave_the_rule, take_out_git_hook,
};
use agent_watch_windows::{git_preview, git_rules_file};
use slint::{ComponentHandle, SharedString, VecModel};

use crate::codex_trust;
use crate::models::strings;
use crate::ui::{GitDefaultRow, GitProfile, GitProtection, GitRuleRow, SettingsWindow};

/// The executor's file beside the app's own, as the sender's (ADR-0056).
pub const EXECUTOR_FILE: &str = "agent-watch-git.exe";

/// How long the preview waits after a key before it asks Git, as Swift's.
const PREVIEW_PAUSE: Duration = Duration::from_millis(250);

/// A repository a person chose: the folder, for its name and for Git, and the key its rules are
/// written under.
#[derive(Clone, Debug)]
struct Repository {
    folder: PathBuf,
    key: String,
}

impl Repository {
    fn name(&self) -> String {
        self.folder.file_name().map_or_else(
            || self.folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }
}

#[derive(Clone, Debug)]
enum Preview {
    Idle,
    Reading,
    Read(DeletionPreview),
    Failed(String),
}

/// The question over the window, and what its confirmation does.
#[derive(Clone, Copy, Debug)]
enum Asked {
    Disable,
    ProgramInput,
    RemoveHook(usize),
    RemoveRule,
    ProjectRule,
    ChangeDefault,
}

#[derive(Clone, Debug)]
enum Editing {
    Rule {
        index: Option<usize>,
        patterns: String,
        level: CheckLevel,
        error: Option<String>,
    },
    Default {
        rule: DefaultRule,
        current: CheckLevel,
        level: CheckLevel,
        error: Option<String>,
    },
}

/// One profile of one agent, and its hook.
#[derive(Clone, Debug)]
struct Profile {
    source: AgentSource,
    folder: PathBuf,
    hook: ProfileHook,
    error: Option<String>,
    busy: bool,
}

/// Which chooser a folder dialog answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderUse {
    Rules,
    Preview,
}

pub struct GitPage {
    rules_path: Option<PathBuf>,
    /// `None` while the file cannot be read: nothing writes then.
    rules: Option<GitRules>,
    settings_error: Option<String>,
    operation: Operation,
    one_repository: bool,
    rules_repository: Option<Repository>,
    preview_repository: Option<Repository>,
    folder_error: Option<(FolderUse, String)>,
    choosing: bool,
    branch: String,
    preview: Preview,
    /// Counts the preview's questions: an answer to an older one is dropped.
    asking_git: u64,
    profiles: Vec<Profile>,
    executor: String,
    /// Whether a Codex was found that can be asked to trust the hook.
    has_codex: bool,
    asked: Option<Asked>,
    editing: Option<Editing>,
}

impl GitPage {
    /// `support` holds the rules file.
    pub fn new(support: Option<&Path>) -> Self {
        Self {
            rules_path: support.map(|folder| folder.join(FILE_NAME)),
            rules: None,
            settings_error: None,
            operation: Operation::Delete,
            one_repository: false,
            rules_repository: None,
            preview_repository: None,
            folder_error: None,
            choosing: false,
            branch: String::new(),
            preview: Preview::Idle,
            asking_git: 0,
            profiles: Vec::new(),
            executor: executor(),
            has_codex: false,
            asked: None,
            editing: None,
        }
    }

    /// The page opened: the file and every profile read anew.
    pub fn opened(&mut self, profiles: Vec<(AgentSource, PathBuf)>, has_codex: bool) {
        self.load();
        self.has_codex = has_codex;
        self.profiles = profiles
            .into_iter()
            .map(|(source, folder)| Profile {
                source,
                folder,
                hook: ProfileHook::Checking,
                error: None,
                busy: false,
            })
            .collect();
        for index in 0..self.profiles.len() {
            self.apply_hook(index, GitHookAction::Status);
        }
    }

    fn load(&mut self) {
        let Some(path) = &self.rules_path else {
            self.rules = Some(GitRules::default());
            return;
        };
        match git_rules_file::read(path) {
            Ok(rules) => {
                self.rules = Some(rules);
                self.settings_error = None;
            }
            Err(error) => {
                self.rules = None;
                self.settings_error =
                    Some(format!("{}{}", git_rules::COULD_NOT_READ, error.text()));
            }
        }
    }

    fn save(&mut self, updated: GitRules) -> Result<(), String> {
        let path = self
            .rules_path
            .clone()
            .ok_or_else(|| "Agent Watch could not locate its settings folder.".to_owned())?;
        git_rules_file::write(&path, &updated)?;
        self.rules = Some(updated);
        self.settings_error = None;
        Ok(())
    }

    fn change(&mut self, change: impl FnOnce(&mut GitRules)) {
        let Some(mut updated) = self.rules.clone() else {
            return;
        };
        change(&mut updated);
        if let Err(error) = self.save(updated) {
            self.settings_error = Some(format!("{}{error}", git_rules::COULD_NOT_CHANGE));
        }
    }

    fn enabled(&self) -> bool {
        self.rules.as_ref().is_none_or(|rules| rules.enabled)
    }

    fn hook(
        &self,
        action: GitHookAction,
        source: AgentSource,
        folder: &Path,
    ) -> Result<GitHookState, String> {
        apply_hook_of(action, source, folder, &self.executor)
    }

    fn apply_hook(&mut self, index: usize, action: GitHookAction) {
        let Some(profile) = self.profiles.get(index) else {
            return;
        };
        let result = self.hook(action, profile.source, &profile.folder);
        if action != GitHookAction::Status {
            codex_trust::hooks_changed(&profile.folder);
        }
        let Some(profile) = self.profiles.get_mut(index) else {
            return;
        };
        profile.busy = false;
        match result {
            Ok(state) => {
                profile.hook = match state {
                    GitHookState::Registered => ProfileHook::Registered,
                    GitHookState::NeedsRepair => ProfileHook::NeedsRepair,
                    GitHookState::Absent => ProfileHook::Absent,
                };
                profile.error = None;
            }
            Err(error) => {
                if action == GitHookAction::Status {
                    profile.hook = ProfileHook::Unavailable;
                }
                profile.error = Some(error);
            }
        }
    }

    fn enabled_toggled(&mut self, on: bool) {
        if on {
            self.change(|rules| rules.enabled = true);
        } else {
            self.asked = Some(Asked::Disable);
        }
    }

    fn program_toggled(&mut self, on: bool) {
        if on {
            self.asked = Some(Asked::ProgramInput);
        } else {
            self.change(|rules| rules.set_window_accepts_program_input(false));
        }
    }

    fn profile_pressed(&mut self, index: usize) {
        let Some(profile) = self.profiles.get(index) else {
            return;
        };
        match profile.hook {
            ProfileHook::Registered => self.asked = Some(Asked::RemoveHook(index)),
            ProfileHook::NeedsRepair | ProfileHook::Absent => {
                self.apply_hook(index, GitHookAction::Install);
            }
            ProfileHook::Unavailable => self.apply_hook(index, GitHookAction::Status),
            ProfileHook::Checking => {}
        }
    }

    fn active_repository(&self) -> Option<&str> {
        if self.one_repository {
            self.rules_repository.as_ref().map(|repo| repo.key.as_str())
        } else {
            None
        }
    }

    fn current_rules(&self) -> &[git_rules::BranchRule] {
        match (&self.rules, self.one_repository, self.active_repository()) {
            (Some(rules), false, _) => rules.rules(self.operation, None),
            (Some(rules), true, Some(key)) => rules.rules(self.operation, Some(key)),
            _ => &[],
        }
    }

    fn can_add(&self) -> bool {
        self.rules.is_some() && (!self.one_repository || self.rules_repository.is_some())
    }

    fn edit_rule(&mut self, index: Option<usize>) {
        let existing = index.and_then(|index| self.current_rules().get(index));
        self.editing = Some(Editing::Rule {
            index,
            patterns: existing
                .map(|rule| rule.patterns.join(" "))
                .unwrap_or_default(),
            level: editor_level(existing, self.operation, self.one_repository),
            error: None,
        });
    }

    fn edit_default(&mut self, index: usize) {
        let Some(&rule) = DefaultRule::ALL.get(index) else {
            return;
        };
        let current = self.default_level(rule);
        self.editing = Some(Editing::Default {
            rule,
            current,
            level: current,
            error: None,
        });
    }

    fn default_level(&self, rule: DefaultRule) -> CheckLevel {
        self.rules.as_ref().map_or_else(
            || rule.factory_level(self.operation),
            |rules| rules.default_level(rule, self.operation),
        )
    }

    fn level_chosen(&mut self, index: usize) {
        let one_repository = self.one_repository;
        match &mut self.editing {
            Some(Editing::Rule { level, .. }) => {
                if let Some(&chosen) = editor_levels(one_repository).get(index) {
                    *level = chosen;
                }
            }
            Some(Editing::Default { level, .. }) => {
                if let Some(&chosen) = CheckLevel::ALL.get(index) {
                    *level = chosen;
                }
            }
            None => {}
        }
    }

    /// A change of the rule being edited; the editor closes when it is saved.
    fn edit(&mut self, change: RuleChange) {
        let Some(Editing::Rule { index, .. }) = self.editing.clone() else {
            return;
        };
        let operation = self.operation;
        let key = self.active_repository().map(str::to_owned);
        let Some(mut updated) = self.rules.clone() else {
            return;
        };
        updated.edit(operation, key.as_deref(), index, change);
        match self.save(updated) {
            Ok(()) => self.editing = None,
            Err(error) => {
                if let Some(Editing::Rule { error: shown, .. }) = &mut self.editing {
                    *shown = Some(format!("{}{error}", git_rules::COULD_NOT_SAVE_RULE));
                }
            }
        }
    }

    fn editor_saved(&mut self) {
        match self.editing.clone() {
            Some(Editing::Rule {
                index,
                patterns,
                level,
                ..
            }) => {
                let existing = index
                    .and_then(|index| self.current_rules().get(index))
                    .cloned();
                if let Some(rule) = saved_rule(existing.as_ref(), &patterns, level) {
                    self.edit(RuleChange::Save(rule));
                }
            }
            Some(Editing::Default { current, level, .. }) if level != current => {
                self.asked = Some(Asked::ChangeDefault);
            }
            _ => {}
        }
    }

    fn confirmed(&mut self) -> Option<(PathBuf, String)> {
        let asked = self.asked.take()?;
        match asked {
            Asked::Disable => self.change(|rules| rules.enabled = false),
            Asked::ProgramInput => {
                self.change(|rules| rules.set_window_accepts_program_input(true));
            }
            Asked::RemoveHook(index) => self.apply_hook(index, GitHookAction::Remove),
            Asked::RemoveRule => self.edit(RuleChange::Remove),
            Asked::ChangeDefault => {
                if let Some(Editing::Default { rule, level, .. }) = self.editing.clone() {
                    let operation = self.operation;
                    let mut updated = self.rules.clone()?;
                    updated.set_default_level(level, rule, operation);
                    match self.save(updated) {
                        Ok(()) => self.editing = None,
                        Err(error) => {
                            if let Some(Editing::Default { error: shown, .. }) = &mut self.editing {
                                *shown = Some(format!("{}{error}", git_rules::COULD_NOT_SAVE_RULE));
                            }
                        }
                    }
                }
            }
            Asked::ProjectRule => {
                let repository = self.preview_repository.as_ref()?;
                return Some((repository.folder.clone(), self.branch.clone()));
            }
        }
        None
    }

    /// A question for Git about the branch in the field, when there is one to ask: the
    /// question's number and what to ask.
    fn preview_question(&mut self) -> Option<(u64, PathBuf, String)> {
        self.asking_git += 1;
        let repository = self.preview_repository.as_ref();
        match repository {
            Some(repository) if !self.branch.is_empty() => {
                self.preview = Preview::Reading;
                Some((
                    self.asking_git,
                    repository.folder.clone(),
                    self.branch.clone(),
                ))
            }
            _ => {
                self.preview = Preview::Idle;
                None
            }
        }
    }

    fn preview_answered(&mut self, question: u64, answer: Result<DeletionPreview, String>) {
        if question != self.asking_git {
            return;
        }
        self.preview = match answer {
            Ok(evidence) => Preview::Read(evidence),
            Err(error) => Preview::Failed(error),
        };
    }

    fn folder_chosen(&mut self, purpose: FolderUse, chosen: Result<Repository, String>) {
        self.choosing = false;
        match chosen {
            Ok(repository) => {
                self.folder_error = None;
                if purpose == FolderUse::Rules {
                    self.rules_repository = Some(repository.clone());
                }
                self.preview_repository = Some(repository);
            }
            Err(error) => self.folder_error = Some((purpose, error)),
        }
    }

    fn profile_row(&self, profile: &Profile) -> GitProfile {
        let is_codex = profile.source == AgentSource::Codex;
        let trust = if is_codex && profile.hook == ProfileHook::Registered {
            codex_trust::offer(&profile.folder, TrustPurpose::GitProtection, self.has_codex)
        } else {
            TrustOffer::Unavailable
        };
        let error = profile.error.clone().or_else(|| {
            codex_trust::problem()
                .filter(|(folder, _)| is_codex && *folder == profile.folder)
                .map(|(_, text)| text)
        });
        GitProfile {
            client: profile.source.shown_name().into(),
            path: profile.folder.display().to_string().into(),
            status: profile.hook.status().into(),
            tone: match profile.hook {
                ProfileHook::Registered => 1,
                ProfileHook::NeedsRepair => 2,
                _ => 0,
            },
            button: profile.hook.button().unwrap_or_default().into(),
            busy: profile.busy,
            error: error.unwrap_or_default().into(),
            note: if trust == TrustOffer::Trusted {
                TRUSTED
            } else {
                profile.hook.note(is_codex).unwrap_or_default()
            }
            .into(),
            trust: if matches!(trust, TrustOffer::Ask | TrustOffer::Asking) {
                TRUST_TITLE
            } else {
                ""
            }
            .into(),
            trust_hint: TRUST_HINT.into(),
            can_trust: trust == TrustOffer::Ask,
        }
    }

    /// The page drawn from its state.
    fn draw(&self, page: &GitProtection<'_>) {
        let enabled = self.enabled();
        let readable = self.rules.is_some();
        page.set_switch_title(git_rules::SWITCH_TITLE.into());
        page.set_switch_hint(git_rules::switch_hint(enabled).into());
        // While the question is asked the switch stands where it was.
        page.set_enabled(enabled);
        page.set_readable(readable);
        page.set_settings_error(self.settings_error.clone().unwrap_or_default().into());
        page.set_switch_footnote(git_rules::SWITCH_FOOTNOTE.into());
        page.set_program_title(git_rules::PROGRAM_INPUT_TITLE.into());
        page.set_program_hint(git_rules::PROGRAM_INPUT_HINT.into());
        page.set_program_input(
            self.rules
                .as_ref()
                .is_some_and(GitRules::window_accepts_program_input),
        );
        page.set_profiles_heading(git_rules::PROFILES_HEADING.into());
        let profiles: Vec<GitProfile> = self
            .profiles
            .iter()
            .map(|profile| self.profile_row(profile))
            .collect();
        page.set_profiles(Rc::new(VecModel::from(profiles)).into());
        page.set_rules_heading(git_rules::RULES_HEADING.into());
        page.set_preview_button(git_rules::PREVIEW_BUTTON.into());
        page.set_operations(strings(
            Operation::ALL.iter().map(|operation| operation.title()),
        ));
        page.set_operation(
            Operation::ALL
                .iter()
                .position(|operation| *operation == self.operation)
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(0),
        );
        page.set_scopes(strings([
            git_rules::ALL_REPOSITORIES,
            git_rules::ONE_REPOSITORY,
        ]));
        page.set_scope_label(git_rules::RULE_SCOPE.into());
        page.set_scope(i32::from(self.one_repository));
        page.set_repository_label(git_rules::REPOSITORY.into());
        page.set_rules_repository(folder_button(self.rules_repository.as_ref()).into());
        page.set_rules_folder_error(self.folder_error_for(FolderUse::Rules).into());
        page.set_choosing_folder(self.choosing);
        let defaults: Vec<GitDefaultRow> = DefaultRule::ALL
            .iter()
            .map(|&rule| GitDefaultRow {
                title: rule.row_title(self.one_repository).into(),
                hint: rule.hint(self.operation).into(),
                level: self.default_level(rule).title().into(),
            })
            .collect();
        page.set_defaults(Rc::new(VecModel::from(defaults)).into());
        page.set_defaults_editable(!self.one_repository);
        page.set_edit_text(git_rules::EDIT.into());
        let rules: Vec<GitRuleRow> = self
            .current_rules()
            .iter()
            .map(|rule| GitRuleRow {
                patterns: rule.patterns.join(" ").into(),
                level: rule.level.title().into(),
            })
            .collect();
        page.set_rules(Rc::new(VecModel::from(rules)).into());
        page.set_add_rule(git_rules::add_rule_button(self.operation).into());
        page.set_can_add(self.can_add());
        page.set_rules_footnote(git_rules::rules_footnote(self.one_repository).into());
        self.draw_preview(page, enabled);
        self.draw_question(page);
        self.draw_editor(page);
    }

    fn folder_error_for(&self, purpose: FolderUse) -> String {
        match &self.folder_error {
            Some((shown, error)) if *shown == purpose => error.clone(),
            _ => String::new(),
        }
    }

    fn draw_preview(&self, page: &GitProtection<'_>, enabled: bool) {
        page.set_preview_heading(git_rules::PREVIEW_HEADING.into());
        page.set_preview_repository(folder_button(self.preview_repository.as_ref()).into());
        page.set_preview_folder_error(self.folder_error_for(FolderUse::Preview).into());
        page.set_branch_label(git_rules::BRANCH.into());
        page.set_branch_prompt(git_rules::BRANCH_PROMPT.into());
        page.set_branch(self.branch.as_str().into());
        page.set_preview_prompt(git_rules::preview_prompt(self.operation).into());
        let (title, text, error, reading, button) = if !enabled {
            (
                git_rules::PROTECTION_OFF.to_owned(),
                git_rules::PROTECTION_OFF_HINT.to_owned(),
                String::new(),
                false,
                "",
            )
        } else if let Some((FolderUse::Preview, error)) = &self.folder_error {
            (String::new(), String::new(), error.clone(), false, "")
        } else {
            match &self.preview {
                Preview::Idle => (String::new(), String::new(), String::new(), false, ""),
                Preview::Reading => (String::new(), String::new(), String::new(), true, ""),
                Preview::Failed(error) => (String::new(), String::new(), error.clone(), false, ""),
                Preview::Read(evidence) => {
                    let rules = self.rules.clone().unwrap_or_default();
                    let key = self
                        .preview_repository
                        .as_ref()
                        .map(|repo| repo.key.as_str());
                    let (level, reason) =
                        rules.preview(self.operation, &self.branch, key, *evidence);
                    let button = if self.operation != Operation::Push
                        && *evidence == DeletionPreview::ProjectRule
                    {
                        git_rules::REMOVE_PROJECT_RULE
                    } else {
                        ""
                    };
                    (
                        level.title().to_owned(),
                        reason,
                        String::new(),
                        false,
                        button,
                    )
                }
            }
        };
        page.set_preview_title(title.into());
        page.set_preview_text(text.into());
        page.set_preview_error(error.into());
        page.set_reading(reading);
        page.set_project_rule_button(button.into());
    }

    fn draw_question(&self, page: &GitProtection<'_>) {
        page.set_asking(self.asked.is_some());
        let Some(asked) = self.asked else {
            return;
        };
        let (title, message, confirm) = match asked {
            Asked::Disable => (
                git_rules::DISABLE_QUESTION.to_owned(),
                git_rules::DISABLE_MESSAGE.to_owned(),
                git_rules::DISABLE_BUTTON,
            ),
            Asked::ProgramInput => (
                git_rules::PROGRAM_INPUT_QUESTION.to_owned(),
                git_rules::PROGRAM_INPUT_MESSAGE.to_owned(),
                git_rules::PROGRAM_INPUT_BUTTON,
            ),
            Asked::RemoveHook(index) => (
                git_rules::REMOVE_HOOK_QUESTION.to_owned(),
                git_rules::remove_hook_message(
                    self.profiles
                        .get(index)
                        .map_or("", |profile| profile.source.shown_name()),
                ),
                git_rules::REMOVE_HOOK,
            ),
            Asked::RemoveRule => (
                git_rules::REMOVE_RULE_QUESTION.to_owned(),
                String::new(),
                git_rules::REMOVE_RULE,
            ),
            Asked::ProjectRule => (
                git_rules::PROJECT_RULE_QUESTION.to_owned(),
                git_rules::PROJECT_RULE_MESSAGE.to_owned(),
                git_rules::REMOVE_RULE,
            ),
            Asked::ChangeDefault => match &self.editing {
                Some(Editing::Default {
                    rule,
                    current,
                    level,
                    ..
                }) => (
                    git_rules::default_change_question(*rule, self.operation),
                    git_rules::default_change_message(*current, *level, self.operation),
                    git_rules::CHANGE_RULE,
                ),
                _ => (String::new(), String::new(), git_rules::CHANGE_RULE),
            },
        };
        page.set_question_title(title.into());
        page.set_question_message(message.into());
        page.set_question_confirm(confirm.into());
        page.set_question_cancel(git_rules::CANCEL.into());
    }

    fn draw_editor(&self, page: &GitProtection<'_>) {
        page.set_editing(self.editing.is_some());
        page.set_pattern_label(git_rules::PATTERN_LABEL.into());
        page.set_pattern_prompt(git_rules::PATTERN_PROMPT.into());
        page.set_action_label(git_rules::ACTION_LABEL.into());
        page.set_move_earlier(git_rules::MOVE_EARLIER.into());
        page.set_move_later(git_rules::MOVE_LATER.into());
        page.set_remove_rule(git_rules::REMOVE_RULE_ASK.into());
        page.set_original_text(git_rules::ORIGINAL_DEFAULT.into());
        page.set_cancel_text(git_rules::CANCEL.into());
        let repository_name = if self.one_repository {
            self.rules_repository.as_ref().map(Repository::name)
        } else {
            None
        };
        match &self.editing {
            Some(Editing::Rule {
                index,
                patterns,
                level,
                error,
            }) => {
                let levels = editor_levels(self.one_repository);
                let count = self.current_rules().len();
                page.set_editing_rule(true);
                page.set_editor_title(
                    git_rules::editor_title(self.operation, index.is_some()).into(),
                );
                page.set_editor_place(
                    git_rules::editor_place(repository_name.as_deref(), self.operation).into(),
                );
                page.set_editor_patterns(patterns.as_str().into());
                page.set_editor_levels(strings(levels.iter().map(|level| level.title())));
                page.set_editor_level(index_of(levels, *level));
                page.set_editor_note(git_rules::PATTERN_NOTE.into());
                page.set_editor_error(error.clone().unwrap_or_default().into());
                page.set_editor_existing(index.is_some());
                page.set_can_move_earlier(index.is_some_and(|index| index > 0));
                page.set_can_move_later(index.is_some_and(|index| index + 1 < count));
                page.set_save_text(
                    if index.is_some() {
                        git_rules::SAVE_RULE
                    } else {
                        git_rules::ADD_RULE
                    }
                    .into(),
                );
                page.set_can_save(!typed_patterns(patterns).is_empty());
            }
            Some(Editing::Default {
                rule,
                current,
                level,
                error,
            }) => {
                page.set_editing_rule(false);
                page.set_editor_title(format!("Edit {}", rule.title()).into());
                page.set_editor_place(git_rules::editor_place(None, self.operation).into());
                page.set_editor_levels(strings(CheckLevel::ALL.iter().map(|level| level.title())));
                page.set_editor_level(index_of(&CheckLevel::ALL, *level));
                page.set_editor_note(SharedString::new());
                page.set_editor_error(error.clone().unwrap_or_default().into());
                page.set_editor_existing(false);
                page.set_can_use_original(*level != rule.factory_level(self.operation));
                page.set_save_text(git_rules::SAVE_DEFAULT.into());
                page.set_can_save(level != current);
            }
            None => {}
        }
    }
}

/// The executor beside the app's own file, named so that Codex can call it plainly (`bare_path`).
/// The hook, Codex's rule and the question of trust all take the path from here, because Codex
/// matches them letter for letter.
pub fn executor() -> String {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join(EXECUTOR_FILE)));
    beside
        .map_or_else(|| PathBuf::from(EXECUTOR_FILE), |path| bare_path(&path))
        .to_string_lossy()
        .into_owned()
}

fn apply_hook_of(
    action: GitHookAction,
    source: AgentSource,
    folder: &Path,
    executor: &str,
) -> Result<GitHookState, String> {
    apply_git_hook_written_as(
        action,
        source,
        folder,
        GitHookCommand::WindowsExecutor(executor),
        |command| is_our_command(command, executor),
    )
    .map_err(|error| error.text())
}

/// Takes Git protection's hook, and Codex's rule with it, out of a folder that leaves the list;
/// one without it is left as it is. What `others`, the agent's other folders, use too stays.
/// Answers with a line for the log when the file was left alone.
///
/// # Errors
///
/// What to tell the person, when the hook stays or may stay.
pub fn forget_hook(
    source: AgentSource,
    folder: &Path,
    others: &[PathBuf],
) -> Result<Option<String>, String> {
    let profile = |of: &Path| of.join(profile_file_name(source));
    if let Some(other) = also_used_by(folder, others, profile) {
        return Ok(Some(crate::tooling::left_for(&profile(folder), other)));
    }
    let rule = |of: &Path| of.join(CODEX_RULES_FOLDER).join(CODEX_RULES_FILE);
    let executor = executor();
    let command = GitHookCommand::WindowsExecutor(&executor);
    let is_ours = |command: &str| is_our_command(command, &executor);
    let removed = if also_used_by(folder, others, rule).is_some() {
        remove_git_hook_and_leave_the_rule(source, folder, command, is_ours)
    } else {
        apply_git_hook_written_as(GitHookAction::Remove, source, folder, command, is_ours)
    };
    match removed {
        Ok(_) => Ok(None),
        // A file nobody can parse would otherwise keep a folder listed for good, hook or no hook.
        Err(GitHookError::Refused(GitHookRefusal::Invalid, path)) if !names_the_executor(&path) => {
            Ok(Some(crate::tooling::left_unread(&path)))
        }
        Err(error) => Err(error.text()),
    }
}

/// Whether a file that does not parse may still hold our hook: its bytes name the executor, or it
/// cannot be opened to look.
fn names_the_executor(path: &Path) -> bool {
    std::fs::read(path).map_or(true, |bytes| {
        bytes
            .windows(EXECUTOR_FILE.len())
            .any(|part| part.eq_ignore_ascii_case(EXECUTOR_FILE.as_bytes()))
    })
}

/// Takes them out of every profile, from a group somebody changed too: the uninstaller's call,
/// since the executor they name is about to go.
pub fn take_out_every_hook(profiles: Vec<(AgentSource, PathBuf)>) {
    let executor = executor();
    for (source, folder) in profiles {
        let _ = take_out_git_hook(source, &folder, &executor, |command| {
            is_our_command(command, &executor)
        });
    }
}

/// Whether a command found in a profile is Git protection's own: this copy's executor, one from
/// a copy that moved, or Codex's call of either.
fn is_our_command(command: &str, executor: &str) -> bool {
    let named = |path: &str| {
        Path::new(path).is_absolute()
            && Path::new(path)
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(EXECUTOR_FILE))
    };
    command == executor
        || named(command)
        || codex_windows_executor(command).is_some_and(|path| named(&path))
}

fn folder_button(repository: Option<&Repository>) -> String {
    repository.map_or_else(|| git_rules::CHOOSE_FOLDER.to_owned(), Repository::name)
}

fn index_of(levels: &[CheckLevel], level: CheckLevel) -> i32 {
    levels
        .iter()
        .position(|shown| *shown == level)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(0)
}

/// A change of the page's state, then the page drawn again.
pub fn with_page(change: impl FnOnce(&mut GitPage)) {
    crate::APP.with(|app| {
        let mut app = app.borrow_mut();
        let Some(app) = app.as_mut() else {
            return;
        };
        change(&mut app.git_protection);
        if let Some(window) = &app.settings_window {
            app.git_protection.draw(&window.global::<GitProtection>());
        }
    });
}

/// The page opened from the sidebar: the file and the profiles read anew.
pub fn opened() {
    let profiles = crate::APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        Some((
            app.tooling.agent_profiles(app.settings.values()),
            codex_trust::codex_program(app.tooling.home()).is_some(),
        ))
    });
    if let Some((profiles, has_codex)) = profiles {
        codex_trust::page_opened();
        with_page(|page| page.opened(profiles, has_codex));
    }
}

/// Asks Git about the branch in the field after a pause, on a thread of its own.
fn ask_git_later() {
    let mut question = None;
    with_page(|page| question = page.preview_question());
    let Some((number, folder, branch)) = question else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(PREVIEW_PAUSE);
        let answer = git_preview::read(&folder, &branch);
        let _ = slint::invoke_from_event_loop(move || {
            with_page(|page| page.preview_answered(number, answer));
        });
    });
}

/// `Remove Repository's Existing Rule…` confirmed: Git changes the repository's configuration on a
/// thread of its own.
fn remove_project_rule(folder: PathBuf, branch: String) {
    let mut number = 0;
    with_page(|page| {
        page.asking_git += 1;
        number = page.asking_git;
        page.preview = Preview::Reading;
    });
    std::thread::spawn(move || {
        let answer = git_preview::set_project_rule(&folder, &branch, false);
        let _ = slint::invoke_from_event_loop(move || {
            with_page(|page| page.preview_answered(number, answer));
        });
    });
}

/// Windows' folder browser, then Git's key for the folder, both off the event loop.
fn choose_folder(purpose: FolderUse) {
    let owner = crate::settings_pages::settings_owner();
    with_page(|page| page.choosing = true);
    std::thread::spawn(move || {
        let chosen = agent_watch_windows::choose_folder(owner.unwrap_or(0), git_rules::REPOSITORY);
        let answer = chosen.map(|folder| {
            git_preview::repository_key(&folder).map(|key| Repository { folder, key })
        });
        let _ = slint::invoke_from_event_loop(move || {
            with_page(|page| match answer {
                Some(answer) => page.folder_chosen(purpose, answer),
                None => page.choosing = false,
            });
            ask_git_later();
        });
    });
}

fn index(value: i32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

pub fn wire(window: &SettingsWindow) {
    let page = window.global::<GitProtection>();
    page.on_enabled_toggled(|on| with_page(|page| page.enabled_toggled(on)));
    page.on_program_toggled(|on| with_page(|page| page.program_toggled(on)));
    page.on_profile_pressed(|at| with_page(|page| page.profile_pressed(index(at))));
    page.on_trust_pressed(|at| {
        let mut folder = None;
        with_page(|page| {
            folder = page
                .profiles
                .get(index(at))
                .map(|profile| profile.folder.clone());
        });
        if let Some(folder) = folder {
            codex_trust::pressed(folder, TrustPurpose::GitProtection);
        }
    });
    page.on_operation_chosen(|at| {
        with_page(|page| {
            if let Some(&operation) = Operation::ALL.get(index(at)) {
                page.operation = operation;
            }
        });
    });
    page.on_scope_chosen(|at| with_page(|page| page.one_repository = at == 1));
    page.on_choose_rules_folder(|| choose_folder(FolderUse::Rules));
    page.on_choose_preview_folder(|| choose_folder(FolderUse::Preview));
    page.on_edit_default(|at| with_page(|page| page.edit_default(index(at))));
    page.on_edit_rule(|at| with_page(|page| page.edit_rule(Some(index(at)))));
    page.on_add_rule_pressed(|| with_page(|page| page.edit_rule(None)));
    page.on_branch_edited(|text| {
        with_page(|page| page.branch = text.to_string());
        ask_git_later();
    });
    page.on_project_rule_pressed(|| with_page(|page| page.asked = Some(Asked::ProjectRule)));
    page.on_question_confirmed(|| {
        let mut project_rule = None;
        with_page(|page| project_rule = page.confirmed());
        if let Some((folder, branch)) = project_rule {
            remove_project_rule(folder, branch);
        }
    });
    page.on_question_cancelled(|| with_page(|page| page.asked = None));
    page.on_patterns_edited(|text| {
        with_page(|page| {
            if let Some(Editing::Rule { patterns, .. }) = &mut page.editing {
                *patterns = text.to_string();
            }
        });
    });
    page.on_level_chosen(|at| with_page(|page| page.level_chosen(index(at))));
    page.on_editor_saved(|| with_page(GitPage::editor_saved));
    page.on_editor_cancelled(|| with_page(|page| page.editing = None));
    page.on_editor_moved(|offset| {
        with_page(|page| {
            page.edit(if offset < 0 {
                RuleChange::MoveEarlier
            } else {
                RuleChange::MoveLater
            });
        });
    });
    page.on_editor_remove(|| with_page(|page| page.asked = Some(Asked::RemoveRule)));
    page.on_editor_original(|| {
        with_page(|page| {
            let operation = page.operation;
            if let Some(Editing::Default { rule, level, .. }) = &mut page.editing {
                *level = rule.factory_level(operation);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_command_is_ours_from_this_copy_or_another_one() {
        let executor = r"C:\Users\a\AppData\Local\AgentWatch\current\agent-watch-git.exe";
        assert!(is_our_command(executor, executor));
        assert!(is_our_command(
            r"D:\Other\current\Agent-Watch-Git.exe",
            executor
        ));
        assert!(is_our_command(
            &format!("& '{executor}' hook --host codex"),
            executor
        ));
        assert!(!is_our_command("agent-watch-git.exe", executor));
        assert!(!is_our_command(r"C:\tools\git-guard.exe", executor));
        assert!(!is_our_command("echo agent-watch-git.exe", executor));
    }

    /// The uninstaller's pass: a profile it never wrote into stays byte for byte, a missing one
    /// is not made, and the hook it wrote goes with Codex's rule.
    #[test]
    fn the_uninstaller_takes_out_only_its_own_hook() {
        let root = std::env::temp_dir().join(format!(
            "aw-git-uninstall-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        let untouched = root.join(".claude");
        let ours = root.join(".codex");
        let missing = root.join("never");
        std::fs::create_dir_all(&untouched).unwrap();
        let foreign = "{\n\t\"model\": \"x\",  \"hooks\": {\"PreToolUse\": [{\"matcher\": \"Bash\", \
                       \"hooks\": [{\"type\": \"command\", \"command\": \"C:\\\\tools\\\\other.exe\"}]}]}}\n";
        std::fs::write(untouched.join("settings.json"), foreign).unwrap();
        let mut page = GitPage::new(None);
        page.executor = r"C:\Users\a\AppData\Local\AgentWatch\current\agent-watch-git.exe".into();
        page.hook(GitHookAction::Install, AgentSource::Codex, &ours)
            .unwrap();
        let installed = std::fs::read_to_string(ours.join("hooks.json")).unwrap();
        assert!(installed.contains("agent-watch-git.exe"));
        assert!(ours.join("rules").join("agent-watch-git.rules").exists());
        take_out_every_hook(vec![
            (AgentSource::Claude, untouched.clone()),
            (AgentSource::Codex, ours.clone()),
            (AgentSource::Claude, missing.clone()),
        ]);
        assert_eq!(
            std::fs::read_to_string(untouched.join("settings.json")).unwrap(),
            foreign
        );
        assert!(
            !std::fs::read_to_string(ours.join("hooks.json"))
                .unwrap()
                .contains("agent-watch-git.exe")
        );
        assert!(!ours.join("rules").join("agent-watch-git.rules").exists());
        assert!(!missing.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two Codex folders share their rules through a junction: the forgotten one loses its hook,
    /// and the rule the other one's hook needs stays.
    #[test]
    fn a_rule_another_codex_folder_uses_stays_when_one_is_forgotten() {
        let root = std::env::temp_dir().join(format!("aw-git-rule-{}", std::process::id()));
        let (kept, work) = (root.join("kept"), root.join("work"));
        std::fs::create_dir_all(&work).unwrap();
        let mut page = GitPage::new(None);
        page.executor = r"C:\Users\a\AppData\Local\AgentWatch\current\agent-watch-git.exe".into();
        page.hook(GitHookAction::Install, AgentSource::Codex, &kept)
            .unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([work.join("rules"), kept.join("rules")])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        page.hook(GitHookAction::Install, AgentSource::Codex, &work)
            .unwrap();
        let rule = kept.join("rules").join("agent-watch-git.rules");
        let hook_in = |folder: &Path| {
            std::fs::read_to_string(folder.join("hooks.json"))
                .unwrap()
                .contains("agent-watch-git.exe")
        };

        let others = [kept.clone()];
        assert_eq!(forget_hook(AgentSource::Codex, &work, &others), Ok(None));
        assert!(!hook_in(&work));
        assert!(hook_in(&kept) && rule.exists());

        assert_eq!(forget_hook(AgentSource::Codex, &kept, &[]), Ok(None));
        assert!(!hook_in(&kept) && !rule.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
