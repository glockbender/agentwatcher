//! Branch types from Agent Watch settings and the check level each one asks for.
//!
//! The app writes the table; this side only reads it. Branch defaults are configurable,
//! including the minimum for protected branches. Tags use their own confirmation.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How a Git operation is checked, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// No window: the agent's own `git push` goes through.
    None,
    /// One confirmation.
    Click,
    /// Confirmation plus typing the repository name.
    Name,
    /// Always refused; the person runs the command from a terminal.
    Forbid,
}

const TABLE_FILE: &str = "git-branch-types.json";

fn settings_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some((folder, configuration)) =
        option_env!("AGENT_WATCH_BUNDLE").and_then(|value| value.split_once('/'))
    {
        // A profile can use a different HOME. A packaged helper follows the same account
        // Application Support folder as the app, even when the app is closed: the account's
        // home, or an absolute `CFFIXED_USER_HOME`, which Foundation gives the app in its place
        // (the sender's `app_folder::foundation_home`, measured on macOS 27.2).
        let support = if let Some(path) = (configuration == "debug")
            .then(|| std::env::var_os("AGENT_WATCH_SUPPORT_DIR").filter(|value| !value.is_empty()))
            .flatten()
        {
            PathBuf::from(path)
        } else {
            let fixed = std::env::var_os("CFFIXED_USER_HOME")
                .map(PathBuf::from)
                .filter(|home| home.is_absolute());
            let home = match fixed {
                Some(home) => home,
                None => {
                    nix::unistd::User::from_uid(nix::unistd::getuid())
                        .ok()??
                        .dir
                }
            };
            home.join("Library/Application Support")
        };
        return Some(support.join(folder).join(TABLE_FILE));
    }

    // The same split as on macOS: a packaged helper asks the system for the account's folder,
    // and only a debug build reads the scratch folder from the environment.
    #[cfg(windows)]
    if let Some((folder, configuration)) =
        option_env!("AGENT_WATCH_BUNDLE").and_then(|value| value.split_once('/'))
    {
        let support = if let Some(path) = (configuration == "debug")
            .then(|| std::env::var_os("AGENT_WATCH_SUPPORT_DIR").filter(|value| !value.is_empty()))
            .flatten()
        {
            PathBuf::from(path)
        } else {
            crate::system::account_data_folder()?
        };
        return Some(support.join(folder).join(TABLE_FILE));
    }

    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join("Library/Application Support/AgentWatch")
                .join(TABLE_FILE)
        })
}
const MAX_TABLE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Push,
    ForcePush,
    Delete,
}

impl Operation {
    fn default_level(self) -> Level {
        match self {
            Self::Push => Level::None,
            Self::ForcePush => Level::Name,
            Self::Delete => Level::Click,
        }
    }
}

// Unknown fields are ignored, as the app's decoder ignores them, so both sides read one
// file the same way.
#[derive(Clone, Debug, Deserialize)]
pub struct BranchType {
    pub name: String,
    pub patterns: Vec<String>,
    pub level: Level,
}

#[derive(Deserialize)]
struct LegacyTable {
    types: Vec<BranchType>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OperationRules {
    push: Option<Vec<BranchType>>,
    force_push: Vec<BranchType>,
    delete: Vec<BranchType>,
}

impl OperationRules {
    fn for_operation(&self, operation: Operation) -> &[BranchType] {
        match operation {
            Operation::Push => self.push.as_deref().unwrap_or_default(),
            Operation::ForcePush => &self.force_push,
            Operation::Delete => &self.delete,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LevelOverrides {
    push: Option<Level>,
    force_push: Option<Level>,
    delete: Option<Level>,
}

impl LevelOverrides {
    fn get(&self, operation: Operation) -> Option<Level> {
        match operation {
            Operation::Push => self.push,
            Operation::ForcePush => self.force_push,
            Operation::Delete => self.delete,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchTypes {
    enabled: bool,
    global: OperationRules,
    repositories: HashMap<String, OperationRules>,
    defaults: Option<LevelOverrides>,
    protected_branches: Option<LevelOverrides>,
    /// Lets the Windows confirmation window take input a program made (ADR-0037). Absent, null
    /// or false keeps the window to input from a device (ADR-0035); other systems ignore it.
    window_accepts_program_input: Option<bool>,
}

impl Default for BranchTypes {
    fn default() -> Self {
        Self {
            enabled: true,
            global: OperationRules::default(),
            repositories: HashMap::new(),
            defaults: None,
            protected_branches: None,
            window_accepts_program_input: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct BranchRules<'a> {
    global: &'a [BranchType],
    local: &'a [BranchType],
    default: Level,
    protected: Level,
    has_default_override: bool,
}

impl<'a> BranchRules<'a> {
    pub fn has_none_or_forbid(self) -> bool {
        matches!(self.default, Level::None | Level::Forbid)
            || matches!(self.protected, Level::None | Level::Forbid)
            || self
                .global
                .iter()
                .chain(self.local)
                .any(|rule| matches!(rule.level, Level::None | Level::Forbid))
    }

    pub fn customized(self) -> bool {
        self.has_default_override
            || self.protected != Level::Name
            || !self.global.is_empty()
            || !self.local.is_empty()
    }

    /// The level for `branch`, read both as written and with letter case ignored, whichever is
    /// stronger. A repository on a disk that ignores case stores `Main` in the file of `main`, so
    /// a rule for `main` must hold for `Main` too; neither reading may weaken the other.
    pub fn selected(self, branch: &str, protected: bool) -> (Level, Option<&'a BranchType>) {
        let exact = self.selected_by(branch, protected, false);
        let folded = self.selected_by(branch, protected, true);
        if folded.0 > exact.0 { folded } else { exact }
    }

    fn selected_by(
        self,
        branch: &str,
        protected: bool,
        fold: bool,
    ) -> (Level, Option<&'a BranchType>) {
        let matching = |rules: &'a [BranchType]| {
            rules.iter().find(|rule| {
                rule.patterns.iter().any(|pattern| {
                    if fold {
                        pattern_matches(&pattern.to_lowercase(), &branch.to_lowercase())
                    } else {
                        pattern_matches(pattern, branch)
                    }
                })
            })
        };
        let global = matching(self.global);
        let fallback = if protected {
            self.protected
        } else {
            self.default
        };
        let level = global.map_or(fallback, |rule| rule.level);
        let effective = if protected {
            level.max(fallback)
        } else {
            level
        };
        if let Some(local) = matching(self.local)
            && local.level > effective
        {
            return (local.level, Some(local));
        }
        (effective, global.filter(|_| effective == level))
    }

    pub fn depends_on_protection(self, branch: &str) -> bool {
        self.selected(branch, false).0 != self.selected(branch, true).0
    }
}

impl BranchTypes {
    pub fn load() -> Self {
        settings_path().map_or_else(Self::default, |path| Self::load_from(&path))
    }

    /// A missing or unreadable file means the original settings: no types and the original
    /// default and protected levels, which the settings page shows for such a file.
    pub fn load_from(path: &Path) -> Self {
        let Ok(file) = std::fs::File::open(path) else {
            return Self::default();
        };
        let mut text = String::new();
        if std::io::Read::read_to_string(
            &mut std::io::Read::take(file, MAX_TABLE_BYTES + 1),
            &mut text,
        )
        .is_err()
            || text.len() as u64 > MAX_TABLE_BYTES
        {
            return Self::default();
        }
        Self::parse(&text).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }

        match serde_json::from_str::<Version>(text).ok()?.version {
            1 => {
                let old: LegacyTable = serde_json::from_str(text).ok()?;
                Some(Self {
                    global: OperationRules {
                        force_push: old.types.clone(),
                        delete: old.types,
                        ..OperationRules::default()
                    },
                    ..Self::default()
                })
            }
            2 => serde_json::from_str(text).ok(),
            _ => None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Whether the person turned on program input for the Windows confirmation window
    /// (ADR-0037).
    pub fn window_accepts_program_input(&self) -> bool {
        self.window_accepts_program_input == Some(true)
    }

    pub fn has_repository_rules(&self) -> bool {
        !self.repositories.is_empty()
    }

    pub fn has_push_rules(&self) -> bool {
        self.rules(Operation::Push, None).customized()
            || self
                .repositories
                .values()
                .any(|rules| !rules.for_operation(Operation::Push).is_empty())
    }

    /// The rules written for this repository: under its exact path, or else under the first key,
    /// in key order, that the system reads as the same folder.
    fn repository(&self, path: &str) -> Option<&OperationRules> {
        if let Some(rules) = self.repositories.get(path) {
            return Some(rules);
        }
        let wanted = crate::system::repository_key(path);
        let mut keys: Vec<&String> = self.repositories.keys().collect();
        keys.sort();
        keys.into_iter()
            .find(|key| crate::system::repository_key(key) == wanted)
            .and_then(|key| self.repositories.get(key))
    }

    pub fn rules(&self, operation: Operation, repository: Option<&str>) -> BranchRules<'_> {
        let default = self
            .defaults
            .as_ref()
            .and_then(|levels| levels.get(operation));
        BranchRules {
            global: self.global.for_operation(operation),
            local: repository
                .and_then(|path| self.repository(path))
                .map_or(&[], |rules| rules.for_operation(operation)),
            default: default.unwrap_or(operation.default_level()),
            protected: self
                .protected_branches
                .as_ref()
                .and_then(|levels| levels.get(operation))
                .unwrap_or(Level::Name),
            has_default_override: default.is_some(),
        }
    }
}

/// `*` matches any run of characters, `/` included, so `release/*` covers `release/2026/q1`.
/// `?` matches one character. Everything else matches itself.
pub fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
fn chosen(
    types: &BranchTypes,
    branch: &str,
    delete: bool,
    repo: Option<&str>,
) -> (Level, Option<String>) {
    let operation = if delete {
        Operation::Delete
    } else {
        Operation::ForcePush
    };
    let (level, rule) = types.rules(operation, repo).selected(branch, false);
    (level, rule.map(|rule| rule.name.clone()))
}

pub const COMMON_DIRECTORY_ARGS: &[&str] = &["rev-parse", "--git-common-dir"];

pub fn canonical_directory(folder: &Path, path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err("Git did not return the repository’s common directory.".into());
    }
    let resolved = crate::system::canonical(&folder.join(path))
        .map_err(|_| "Git could not resolve the repository’s common directory.")?;
    resolved
        .into_os_string()
        .into_string()
        .map_err(|_| "The repository's directory is not valid UTF-8.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn table(types: &str) -> BranchTypes {
        BranchTypes::parse(&format!(r#"{{"version":1,"types":{types}}}"#)).unwrap()
    }

    #[test]
    fn patterns_follow_the_shared_fixture() {
        // The Swift side reads the same file, so the two matchers cannot drift apart.
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/fixtures/branch-patterns.json")).unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let pattern = case["pattern"].as_str().unwrap();
            let name = case["name"].as_str().unwrap();
            assert_eq!(
                pattern_matches(pattern, name),
                case["matches"].as_bool().unwrap(),
                "{pattern} vs {name}"
            );
        }
    }

    #[test]
    fn the_table_the_app_writes_is_read() {
        // The Swift tests encode a table and compare it with the same file.
        let types =
            BranchTypes::parse(include_str!("../tests/fixtures/branch-types.json")).unwrap();
        assert_eq!(
            chosen(&types, "fix/typo", true, None),
            (Level::Click, Some("Features".into()))
        );
        assert_eq!(chosen(&types, "hotfix/1", false, None).0, Level::Name);
        assert_eq!(chosen(&types, "tmp/x", false, None).0, Level::None);
        assert_eq!(chosen(&types, "archive/2025", true, None).0, Level::Forbid);
    }

    #[test]
    fn operations_are_independent_and_repositories_can_only_strengthen_them() {
        let types =
            BranchTypes::parse(include_str!("../tests/fixtures/branch-rules-v2.json")).unwrap();
        let repo = Some("/work/agent-watch/.git");
        assert!(types.enabled());
        assert_eq!(chosen(&types, "release/1", false, repo).0, Level::Forbid);
        assert_eq!(chosen(&types, "release/1", true, repo).0, Level::Name);
        assert_eq!(chosen(&types, "agent/kept", false, repo).0, Level::Name);
        assert_eq!(chosen(&types, "agent/kept", true, repo).0, Level::Forbid);
        assert_eq!(chosen(&types, "agent/kept", true, None).0, Level::None);
    }

    /// Windows reads one folder under several spellings, and the rule written for it must hold
    /// under any of them; elsewhere the key is the exact path.
    #[test]
    fn a_repository_rule_is_found_under_the_spelling_the_system_reads() {
        let table = |key: &str| {
            BranchTypes::parse(&format!(
                r#"{{"version":2,"enabled":true,"global":{{"forcePush":[],"delete":[]}},
                    "repositories":{{{}:{{"forcePush":[{{"name":"Kept","patterns":["x"],"level":"forbid"}}],"delete":[]}}}}}}"#,
                serde_json::to_string(key).unwrap()
            ))
            .unwrap()
        };
        let level = |types: &BranchTypes, repo: &str| {
            types
                .rules(Operation::ForcePush, Some(repo))
                .selected("x", false)
                .0
        };
        let exact = table("/work/repo/.git");
        assert_eq!(level(&exact, "/work/repo/.git"), Level::Forbid);
        assert_eq!(level(&exact, "/work/other/.git"), Level::Name);
        let spelled = table(r"c:/Work/Repo/.git/");
        let found = if cfg!(windows) {
            Level::Forbid
        } else {
            Level::Name
        };
        assert_eq!(level(&spelled, r"C:\work\repo\.git"), found);
        assert_eq!(level(&spelled, r"\\?\C:\WORK\REPO\.git"), found);
        assert_eq!(level(&spelled, r"C:\work\repo2\.git"), Level::Name);
    }

    #[cfg(windows)]
    #[test]
    fn the_account_folder_is_the_roaming_application_data() {
        let folder = crate::system::account_data_folder().unwrap();
        assert!(folder.is_absolute(), "{}", folder.display());
        assert!(folder.ends_with(r"AppData\Roaming"), "{}", folder.display());
    }

    #[test]
    fn the_first_matching_type_wins() {
        let types = table(
            r#"[{"name":"Drafts","patterns":["agent/*"],"level":"none"},
                {"name":"Everything","patterns":["*"],"level":"forbid"},
                {"name":"Late","patterns":["agent/x"],"level":"name"}]"#,
        );
        assert_eq!(
            types
                .rules(Operation::Delete, None)
                .selected("agent/x", false)
                .1
                .unwrap()
                .name,
            "Drafts"
        );
        assert_eq!(
            types
                .rules(Operation::Delete, None)
                .selected("feature/y", false)
                .1
                .unwrap()
                .name,
            "Everything"
        );
        assert_eq!(
            chosen(&types, "agent/x", true, None),
            (Level::None, Some("Drafts".into()))
        );
    }

    #[test]
    fn letter_case_can_only_raise_a_level() {
        let types = table(
            r#"[{"name":"Drafts","patterns":["agent/*"],"level":"none"},
                {"name":"Releases","patterns":["release/*"],"level":"forbid"},
                {"name":"Everything","patterns":["*"],"level":"click"}]"#,
        );
        // Read as written, `Release/1` is Everything; with case ignored it is Releases.
        assert_eq!(
            chosen(&types, "Release/1", true, None),
            (Level::Forbid, Some("Releases".into()))
        );
        // `Agent/x` ignoring case would be Drafts, which is weaker: the written reading stays.
        assert_eq!(
            chosen(&types, "Agent/x", true, None),
            (Level::Click, Some("Everything".into()))
        );
        assert_eq!(
            chosen(&types, "agent/x", true, None),
            (Level::None, Some("Drafts".into()))
        );
    }

    #[test]
    fn every_level_is_read_and_ordered() {
        let types = table(
            r#"[{"name":"A","patterns":["a"],"level":"none"},
                {"name":"B","patterns":["b"],"level":"click"},
                {"name":"C","patterns":["c"],"level":"name"},
                {"name":"D","patterns":["d"],"level":"forbid"}]"#,
        );
        let levels: Vec<_> = ["a", "b", "c", "d"]
            .iter()
            .map(|branch| chosen(&types, branch, false, None).0)
            .collect();
        assert_eq!(
            levels,
            [Level::None, Level::Click, Level::Name, Level::Forbid]
        );
        assert!(Level::None < Level::Click && Level::Click < Level::Name);
        assert!(Level::Name < Level::Forbid);
    }

    #[test]
    fn a_branch_without_a_type_keeps_todays_behaviour() {
        for types in [BranchTypes::default(), table("[]")] {
            assert_eq!(
                chosen(&types, "feature/x", true, None),
                (Level::Click, None)
            );
            assert_eq!(
                chosen(&types, "feature/x", false, None),
                (Level::Name, None)
            );
        }
    }

    #[test]
    fn the_floor_never_goes_below_name() {
        let types = table(
            r#"[{"name":"Allow","patterns":["main"],"level":"none"},
            {"name":"Block","patterns":["master"],"level":"forbid"}]"#,
        );
        let rules = types.rules(Operation::ForcePush, None);
        assert_eq!(rules.selected("main", true).0, Level::Name);
        assert_eq!(rules.selected("master", true).0, Level::Forbid);
        assert_eq!(rules.selected("main", false).0, Level::None);
    }

    /// Only an explicit `true` opens the Windows window to program input; the rules stay as
    /// they are either way, and a version 1 file has no such field.
    #[test]
    fn program_input_for_the_window_is_on_only_when_written_true() {
        let table = |extra: &str| {
            BranchTypes::parse(&format!(
                r#"{{"version":2,"enabled":true,"global":{{"forcePush":[],"delete":[]}},
                    "repositories":{{}}{extra}}}"#
            ))
            .unwrap()
        };
        for (extra, open) in [
            (r#","windowAcceptsProgramInput":true"#, true),
            (r#","windowAcceptsProgramInput":false"#, false),
            (r#","windowAcceptsProgramInput":null"#, false),
            ("", false),
        ] {
            let types = table(extra);
            assert_eq!(types.window_accepts_program_input(), open, "{extra}");
            assert!(types.enabled(), "{extra}");
            assert_eq!(chosen(&types, "x", false, None).0, Level::Name, "{extra}");
        }
        assert!(!BranchTypes::default().window_accepts_program_input());
        let legacy =
            BranchTypes::parse(r#"{"version":1,"types":[],"windowAcceptsProgramInput":true}"#)
                .unwrap();
        assert!(!legacy.window_accepts_program_input());
        // A value that is not a boolean makes the file unreadable, as any wrong field does:
        // built-in checks, and the window closed to programs.
        assert!(
            BranchTypes::parse(
                r#"{"version":2,"enabled":true,"global":{"forcePush":[],"delete":[]},
                    "repositories":{},"windowAcceptsProgramInput":"yes"}"#
            )
            .is_none()
        );
    }

    #[test]
    fn an_unreadable_table_means_no_types() {
        for text in [
            "",
            "{",
            r#"{"version":2,"types":[]}"#,
            r#"{"version":1,"types":[{"name":"A","patterns":["*"],"level":"never"}]}"#,
            r#"{"version":1,"types":[{"name":"A","level":"none"}]}"#,
        ] {
            assert!(BranchTypes::parse(text).is_none(), "{text}");
        }
        // A field this version does not know is ignored, as the app ignores it.
        let newer = BranchTypes::parse(
            r#"{"version":1,"types":[{"name":"A","patterns":["a"],"level":"none","colour":"red"}]}"#,
        );
        assert_eq!(
            newer
                .unwrap()
                .rules(Operation::Delete, None)
                .selected("a", false)
                .0,
            Level::None
        );
        let missing = BranchTypes::load_from(Path::new("/nonexistent/agent-watch/types.json"));
        assert!(
            missing
                .rules(Operation::Delete, None)
                .selected("anything", false)
                .1
                .is_none()
        );
    }
}
