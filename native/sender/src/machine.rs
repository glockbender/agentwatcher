//! What this machine says about a session, asked of the system the sender runs on.
//!
//! So far only the folder the agent was started with: which of its folders ran the hook, so
//! the app can tell a folder whose hooks run from one whose hooks were never approved. The
//! agent's process, its client kind, the session's name and branch and the session it was
//! copied from are not ported yet (`docs/rust-core-plan.md`, part 2).

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use agent_watch_core::agent_folders::{
    default_folder_name, folder_label, reporting_folder, variable_name,
};
use agent_watch_core::{AgentSource, JsonValue, SessionFacts};

use crate::Machine;

/// An environment: the value of a variable by its name.
type Environment = Box<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// The machine the sender runs on, with the environment it was started in.
pub struct System {
    home: Option<PathBuf>,
    variable: Environment,
}

impl System {
    /// The process's own home folder and environment.
    pub fn current() -> Self {
        Self::new(home_folder(), |name| std::env::var_os(name))
    }

    /// A machine whose home folder is `home` and whose environment answers `variable`.
    pub fn new(
        home: Option<PathBuf>,
        variable: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static,
    ) -> Self {
        Self {
            home,
            variable: Box::new(variable),
        }
    }

    /// The label of the folder the agent that ran this hook was started with, or `None` when
    /// nothing names one: no transcript of the agent's shape, no absolute variable, no home.
    fn agent_folder_label(&self, source: AgentSource, payload: &JsonValue) -> Option<String> {
        let transcript = payload
            .as_object()
            .and_then(|fields| fields.get("transcript_path"))
            .and_then(JsonValue::as_str)
            .map(components);
        let variable = (self.variable)(variable_name(source))
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| components(&path.to_string_lossy()));
        // Without a home folder there is no default one: an empty path stands in and names none.
        let default = self
            .home
            .as_ref()
            .map(|home| components(&home.join(default_folder_name(source)).to_string_lossy()))
            .unwrap_or_default();
        let folder = reporting_folder(source, transcript.as_deref(), variable.as_deref(), &default);
        if folder.is_empty() {
            return None;
        }
        let folder: PathBuf = folder.iter().collect();
        Some(folder_label(&canonical_path(&folder)))
    }
}

impl Machine for System {
    fn facts(&self, source: AgentSource, payload: &JsonValue) -> Option<SessionFacts> {
        Some(SessionFacts {
            agent_folder_label: self.agent_folder_label(source, payload),
            ..SessionFacts::default()
        })
    }
}

/// The parts of a path, the root first, as `agent_folders` counts them.
fn components(path: &str) -> Vec<String> {
    Path::new(path)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The one spelling of a folder both sides hash: links resolved, and on Windows without the
/// `\\?\` the system puts in front of a resolved path. A folder that does not exist keeps the
/// spelling it was given.
///
/// On macOS the app hashes what Foundation's `resolvingSymlinksInPath` gives, which may differ
/// from the system's resolved path for a folder under `/private`; a probe on a Mac settles it
/// before this sender replaces the Swift one there.
pub fn canonical_path(folder: &Path) -> String {
    let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let spelled = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        if let Some(rest) = spelled.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = spelled.strip_prefix(r"\\?\") {
            return rest.to_owned();
        }
    }
    spelled
}

/// The account's home folder. A debug build takes `AGENT_WATCH_HOME_DIR` first, as the app's
/// debug copy does (AGENTS.md, "Local development").
fn home_folder() -> Option<PathBuf> {
    if cfg!(debug_assertions)
        && let Some(home) = std::env::var_os("AGENT_WATCH_HOME_DIR").filter(|home| !home.is_empty())
    {
        return Some(PathBuf::from(home));
    }
    std::env::home_dir().filter(|home| home.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload as the sender reads one.
    macro_rules! json {
        ($($payload:tt)+) => {
            serde_json::from_value::<JsonValue>(serde_json::json!($($payload)+)).unwrap()
        };
    }

    fn temporary(label: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("agent-watch-sender-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn label_of(folder: &Path) -> String {
        folder_label(&canonical_path(folder))
    }

    #[test]
    fn the_transcript_names_the_folder_first() {
        let root = temporary("transcript");
        let home = root.join("home");
        let named = root.join("named");
        let elsewhere = root.join("elsewhere");
        let transcript = named.join("projects").join("p").join("s.jsonl");
        let system = System::new(Some(home), move |name| {
            (name == "CLAUDE_CONFIG_DIR").then(|| elsewhere.clone().into_os_string())
        });
        let payload = json!({"transcript_path": transcript.to_str().unwrap()});
        assert_eq!(
            system.agent_folder_label(AgentSource::Claude, &payload),
            Some(label_of(&named))
        );

        let codex = named
            .join("sessions")
            .join("2026")
            .join("12")
            .join("08")
            .join("rollout-x.jsonl");
        let payload = json!({"transcript_path": codex.to_str().unwrap()});
        assert_eq!(
            System::new(None, |_| None).agent_folder_label(AgentSource::Codex, &payload),
            Some(label_of(&named))
        );
    }

    #[test]
    fn the_variable_and_then_the_default_folder_stand_in_for_a_transcript() {
        let root = temporary("fallback");
        let home = root.join("home");
        let moved = root.join("moved");
        let other_shape = json!({"transcript_path": root.join("x.jsonl").to_str().unwrap()});
        let with_variable = System::new(Some(home.clone()), {
            let moved = moved.clone();
            move |name| (name == "CODEX_HOME").then(|| moved.clone().into_os_string())
        });
        assert_eq!(
            with_variable.agent_folder_label(AgentSource::Codex, &other_shape),
            Some(label_of(&moved))
        );
        assert_eq!(
            with_variable.agent_folder_label(AgentSource::Claude, &json!({})),
            Some(label_of(&home.join(".claude")))
        );
        // A relative variable says nothing about where it is relative to.
        let relative = System::new(Some(home.clone()), |_| Some("relative".into()));
        assert_eq!(
            relative.agent_folder_label(AgentSource::Codex, &json!({})),
            Some(label_of(&home.join(".codex")))
        );
        assert_eq!(
            System::new(None, |_| None).agent_folder_label(AgentSource::Codex, &json!({})),
            None
        );
    }

    #[test]
    fn a_folder_is_hashed_in_one_spelling() {
        let root = temporary("spelling");
        let folder = root.join("agent");
        std::fs::create_dir_all(&folder).unwrap();
        let roundabout = root.join("agent").join("..").join("agent");
        assert_eq!(canonical_path(&roundabout), canonical_path(&folder));
        assert!(!canonical_path(&folder).starts_with(r"\\?\"));
        let missing = root.join("missing");
        assert_eq!(canonical_path(&missing), missing.to_string_lossy());
    }
}
