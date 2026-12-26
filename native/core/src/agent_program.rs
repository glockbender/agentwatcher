//! Which program of an agent the app starts when it has to ask the agent something: the desktop
//! app's own comes first, another one is the alternative, and with more than one on the machine a
//! person may choose (ADR-0074).
//!
//! The shell finds the programs, leaves out what must not be started, and hands a comparison key
//! beside each path — the path with its links resolved, and in one letter case where the system
//! tells no case apart. Two paths with one key are one program.

use std::cmp::Ordering;

use crate::release_version::is_newer;
use crate::wire::AgentSource;

/// What the settings file holds for the desktop app's program, whichever version of it is there.
pub const DESKTOP: &str = "desktop";

/// A program that a desktop app of the agent brought. The apps keep older versions beside the new.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopProgram {
    pub path: String,
    pub key: String,
    pub version: Option<String>,
    /// When the file was last written, in seconds, for programs that name no version.
    pub modified: Option<f64>,
}

/// A program installed for the command line, or a path a person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramPath {
    pub path: String,
    pub key: String,
}

/// One program a person can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub path: String,
    key: String,
    origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Origin {
    /// With its version where that is known.
    DesktopApp(Option<String>),
    CommandLine,
}

impl Program {
    /// What the settings file holds once this one is chosen.
    #[must_use]
    pub fn stored(&self) -> &str {
        match self.origin {
            Origin::DesktopApp(_) => DESKTOP,
            Origin::CommandLine => &self.path,
        }
    }

    #[must_use]
    pub fn title(&self) -> String {
        match &self.origin {
            Origin::CommandLine => self.path.clone(),
            Origin::DesktopApp(None) => "Desktop app".to_owned(),
            Origin::DesktopApp(Some(version)) => format!("Desktop app \u{00b7} {version}"),
        }
    }
}

/// The programs of one agent found on the machine, and which of them is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPrograms {
    /// The desktop app's first, then the others in the order the shell looked them up.
    pub list: Vec<Program>,
    /// The one started. `None` when there is none.
    pub used: Option<Program>,
    /// The choice in the settings file that cannot be started now: it is not on the machine, or
    /// the shell left it out. It is kept: a program that is being updated comes back.
    pub missing: Option<String>,
}

/// One line of the list a person chooses from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramOption {
    pub title: String,
    /// What the settings file holds once it is chosen.
    pub stored: String,
}

impl AgentPrograms {
    /// `desktop` in any order, `others` in the order they are looked up. `chosen` is what the
    /// settings file holds, with the key of the path it names.
    #[must_use]
    pub fn new(
        desktop: &[DesktopProgram],
        others: &[ProgramPath],
        chosen: Option<&ProgramPath>,
    ) -> Self {
        let mut list: Vec<Program> = desktop
            .iter()
            .min_by(|one, two| later_first(one, two))
            .map(|program| Program {
                path: program.path.clone(),
                key: program.key.clone(),
                origin: Origin::DesktopApp(program.version.clone()),
            })
            .into_iter()
            .collect();
        for other in others {
            // A link on the search path to a program of the desktop app is that program.
            let is_known = desktop.iter().any(|program| program.key == other.key)
                || list.iter().any(|program| program.key == other.key);
            if !is_known {
                list.push(Program {
                    path: other.path.clone(),
                    key: other.key.clone(),
                    origin: Origin::CommandLine,
                });
            }
        }
        let found = chosen.and_then(|chosen| {
            // A path that has come to lead into the desktop app is that app's, whichever of the
            // versions it leads to.
            let is_desktop =
                chosen.path == DESKTOP || desktop.iter().any(|program| program.key == chosen.key);
            list.iter().find(|program| match program.origin {
                Origin::DesktopApp(_) => is_desktop,
                Origin::CommandLine => program.key == chosen.key,
            })
        });
        let missing = chosen
            .filter(|_| found.is_none())
            .map(|chosen| chosen.path.clone());
        let used = found.or_else(|| list.first()).cloned();
        Self {
            list,
            used,
            missing,
        }
    }

    /// What a person can choose from, and nothing where there is nothing to choose: one program,
    /// and no choice that went missing.
    ///
    /// A choice that is not there stands first and says so. It is the one selected, or a press on
    /// the program that is started instead would change nothing.
    #[must_use]
    pub fn options(&self) -> Vec<ProgramOption> {
        if self.list.is_empty() || (self.list.len() == 1 && self.missing.is_none()) {
            return Vec::new();
        }
        let missing = self.missing.iter().map(|stored| ProgramOption {
            title: format!("{} \u{2014} not available", shown(stored)),
            stored: stored.clone(),
        });
        let found = self.list.iter().map(|program| ProgramOption {
            title: program.title(),
            stored: program.stored().to_owned(),
        });
        missing.chain(found).collect()
    }

    /// The `stored` of the option that is selected.
    #[must_use]
    pub fn selected(&self) -> Option<&str> {
        self.missing
            .as_deref()
            .or_else(|| self.used.as_ref().map(Program::stored))
    }

    /// What is started in place of the choice that is not there.
    #[must_use]
    pub fn note(&self) -> Option<String> {
        let used = self.used.as_ref()?;
        self.missing.as_ref()?;
        Some(format!(
            "The chosen program is not available now. Agent Watch uses {} until it is back.",
            used.path
        ))
    }
}

/// How the choice that went missing is named.
fn shown(stored: &str) -> &str {
    if stored == DESKTOP {
        "Desktop app"
    } else {
        stored
    }
}

/// The order the desktop app's programs are preferred in: the highest version, then one that names
/// none, by when it was written.
fn later_first(one: &DesktopProgram, two: &DesktopProgram) -> Ordering {
    match (&one.version, &two.version) {
        (Some(_), None) => return Ordering::Less,
        (None, Some(_)) => return Ordering::Greater,
        (Some(first), Some(second)) if is_newer(first, second) => return Ordering::Less,
        (Some(first), Some(second)) if is_newer(second, first) => return Ordering::Greater,
        _ => {}
    }
    let moment = |program: &DesktopProgram| program.modified.unwrap_or(f64::NEG_INFINITY);
    moment(two).total_cmp(&moment(one))
}

pub const CHOICE_TITLE: &str = "Program to start";

/// What the app starts the agent's program for, under the list.
#[must_use]
pub const fn choice_hint(source: AgentSource) -> &'static str {
    match source {
        AgentSource::Claude => {
            "Agent Watch starts it to ask for your plan's limits, without sending a prompt."
        }
        AgentSource::Codex => {
            "Agent Watch starts it for Trust in Codex\u{2026}, without sending a prompt."
        }
    }
}
