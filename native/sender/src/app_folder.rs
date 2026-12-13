//! The macOS app's own folder, where a hook finds its socket, and the home a development build
//! keeps for the agents it installs into: the rules of `AgentWatchPaths` in Swift, which the app
//! reads its folders by. A mismatch says nothing — hooks are fail-open, so the widget only sits
//! empty — which is why each rule here names the Swift one it follows.

use std::path::{Path, PathBuf};

const FOLDER: &str = "AgentWatch";
const DEVELOPMENT_FOLDER: &str = "AgentWatch Dev";

/// Which build of the app this sender ships in: whether it reads the debug variables and whether
/// it is a development build's. Swift learns both from how it was compiled and from the bundle
/// around it; this sender is told when it is built, as `AgentWatchGit` is: `devtool` sets
/// `AGENT_WATCH_SENDER_BUNDLE` to `<the app's folder>/<configuration>`, `AgentWatch Dev/debug`
/// for instance, so a debug bundle reads the debug variables whatever profile built the sender.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Build {
    /// Reads `AGENT_WATCH_SUPPORT_DIR` and `AGENT_WATCH_HOME_DIR`, as the app's debug build does.
    pub debug: bool,
    /// Belongs to `AgentWatch Dev`, with its own folder and home.
    pub development: bool,
}

impl Build {
    /// What the build said; a sender built without it (by hand, or in a test) is a production
    /// one, debug when its profile is.
    pub fn current() -> Self {
        Self::from(
            option_env!("AGENT_WATCH_SENDER_BUNDLE"),
            cfg!(debug_assertions),
        )
    }

    fn from(bundle: Option<&str>, debug_profile: bool) -> Self {
        match bundle.and_then(|value| value.split_once('/')) {
            Some((folder, configuration)) => Self {
                debug: configuration == "debug",
                development: folder == DEVELOPMENT_FOLDER,
            },
            None => Self {
                debug: debug_profile,
                development: false,
            },
        }
    }

    fn folder(self) -> &'static str {
        if self.development {
            DEVELOPMENT_FOLDER
        } else {
            FOLDER
        }
    }
}

/// The home Foundation gives the app. Measured on macOS 27.2, an absolute `CFFIXED_USER_HOME`,
/// tidied from its spelling, stands in for the account's home there, and another value of it is
/// read in ways of Foundation's own — the working folder, or a crash for `~` — that this sender
/// does not follow.
pub fn foundation_home(
    variable: impl Fn(&str) -> Option<String>,
    account_home: Option<PathBuf>,
) -> Option<PathBuf> {
    variable("CFFIXED_USER_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| crate::machine::tidied(&home))
        .or(account_home)
}

/// The home Foundation gives the app on this machine: `foundation_home` over the account's.
pub fn machine_home(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    foundation_home(variable, agent_watch_lookup::account_home())
}

/// The app's folder: `AgentWatch` (or `AgentWatch Dev`) in Application Support under the
/// account's home, as `AgentWatchPaths.supportDirectory`. A debug build takes a non-empty
/// `AGENT_WATCH_SUPPORT_DIR` in place of Application Support — the folder that holds the app's,
/// not the app's itself — as the app's debug build does; any other build ignores it.
pub fn support_folder(
    variable: impl Fn(&str) -> Option<String>,
    build: Build,
    account_home: Option<&Path>,
) -> Option<PathBuf> {
    let enclosing = build
        .debug
        .then(|| variable("AGENT_WATCH_SUPPORT_DIR").filter(|value| !value.is_empty()))
        .flatten()
        .map(PathBuf::from)
        .or_else(|| account_home.map(|home| home.join("Library/Application Support")))?;
    Some(enclosing.join(build.folder()))
}

/// Where the app listens: `agent-watch.sock` in its folder (`AgentWatchPaths.socketURL`).
pub fn socket(support_folder: &Path) -> PathBuf {
    support_folder.join("agent-watch.sock")
}

/// The home whose agents a hook reports on, as `AgentWatchPaths.homeDirectory`: in a debug
/// build, a non-empty `AGENT_WATCH_HOME_DIR`; in a development build, `Home` in the app's folder;
/// else the account's home, whatever `HOME` says.
pub fn home(
    variable: impl Fn(&str) -> Option<String>,
    build: Build,
    account_home: Option<&Path>,
) -> Option<PathBuf> {
    if build.debug
        && let Some(home) = variable("AGENT_WATCH_HOME_DIR").filter(|value| !value.is_empty())
    {
        return Some(PathBuf::from(home));
    }
    if build.development {
        return Some(support_folder(variable, build, account_home)?.join("Home"));
    }
    account_home.map(Path::to_path_buf)
}

// The rules are macOS's, and so are the paths the cases spell: on Windows a path without a drive
// is not absolute and `join` puts `\` in.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn environment(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    const HOME: &str = "/Users/someone";
    const RELEASE: Build = Build {
        debug: false,
        development: false,
    };
    const DEBUG: Build = Build {
        debug: true,
        development: false,
    };
    const DEVELOPMENT: Build = Build {
        debug: false,
        development: true,
    };
    const DEBUG_DEVELOPMENT: Build = Build {
        debug: true,
        development: true,
    };

    #[test]
    fn the_build_is_read_from_what_devtool_set_and_else_from_the_profile() {
        assert_eq!(
            Build::from(Some("AgentWatch Dev/debug"), false),
            DEBUG_DEVELOPMENT
        );
        assert_eq!(
            Build::from(Some("AgentWatch Dev/release"), true),
            DEVELOPMENT
        );
        assert_eq!(Build::from(Some("AgentWatch/debug"), false), DEBUG);
        assert_eq!(Build::from(Some("AgentWatch/release"), true), RELEASE);
        assert_eq!(Build::from(None, true), DEBUG);
        assert_eq!(Build::from(None, false), RELEASE);
        assert_eq!(Build::from(Some("nonsense"), false), RELEASE);
    }

    #[test]
    fn the_socket_is_in_the_apps_folder_under_the_accounts_home() {
        let home = Path::new(HOME);
        let folder = |build| support_folder(environment(&[]), build, Some(home)).unwrap();
        assert_eq!(
            socket(&folder(RELEASE)),
            Path::new("/Users/someone/Library/Application Support/AgentWatch/agent-watch.sock")
        );
        assert_eq!(
            folder(DEVELOPMENT),
            Path::new("/Users/someone/Library/Application Support/AgentWatch Dev")
        );
        assert_eq!(support_folder(environment(&[]), RELEASE, None), None);
    }

    #[test]
    fn only_a_debug_build_takes_the_support_folder_from_the_environment() {
        let moved = environment(&[("AGENT_WATCH_SUPPORT_DIR", "/tmp/aw")]);
        let home = Some(Path::new(HOME));
        assert_eq!(
            support_folder(&moved, DEBUG, home).unwrap(),
            Path::new("/tmp/aw/AgentWatch")
        );
        assert_eq!(
            support_folder(&moved, DEBUG_DEVELOPMENT, home).unwrap(),
            Path::new("/tmp/aw/AgentWatch Dev")
        );
        assert_eq!(
            support_folder(&moved, RELEASE, home).unwrap(),
            Path::new("/Users/someone/Library/Application Support/AgentWatch")
        );
        let empty = environment(&[("AGENT_WATCH_SUPPORT_DIR", "")]);
        assert_eq!(
            support_folder(empty, DEBUG, home).unwrap(),
            Path::new("/Users/someone/Library/Application Support/AgentWatch")
        );
    }

    #[test]
    fn the_home_follows_the_debug_variable_then_the_development_folder_then_the_account() {
        let home = Some(Path::new(HOME));
        let both = environment(&[
            ("AGENT_WATCH_HOME_DIR", "/tmp/home"),
            ("AGENT_WATCH_SUPPORT_DIR", "/tmp/aw"),
        ]);
        assert_eq!(home_of(&both, DEBUG_DEVELOPMENT, home), "/tmp/home");
        assert_eq!(home_of(&both, RELEASE, home), HOME);
        assert_eq!(
            home_of(&both, DEVELOPMENT, home),
            "/Users/someone/Library/Application Support/AgentWatch Dev/Home"
        );
        let support_only = environment(&[("AGENT_WATCH_SUPPORT_DIR", "/tmp/aw")]);
        assert_eq!(
            home_of(support_only, DEBUG_DEVELOPMENT, home),
            "/tmp/aw/AgentWatch Dev/Home"
        );
        assert_eq!(super::home(environment(&[]), RELEASE, None), None);
    }

    #[test]
    fn an_absolute_cffixed_user_home_stands_in_for_the_accounts() {
        let account = Some(PathBuf::from(HOME));
        let fixed = |value: &'static str| {
            foundation_home(
                move |name| (name == "CFFIXED_USER_HOME").then(|| value.to_owned()),
                account.clone(),
            )
            .unwrap()
        };
        assert_eq!(fixed("/tmp/a/../b/"), Path::new("/tmp/b"));
        assert_eq!(fixed(""), Path::new(HOME));
        assert_eq!(fixed("relative"), Path::new(HOME));
        assert_eq!(fixed("~"), Path::new(HOME));
        assert_eq!(foundation_home(|_| None, account.clone()), account);
    }

    fn home_of(
        variable: impl Fn(&str) -> Option<String>,
        build: Build,
        account_home: Option<&Path>,
    ) -> String {
        super::home(variable, build, account_home)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
}
