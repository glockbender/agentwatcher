//! How the app asks Git about a repository, as far as it is one rule in both shells: apart from
//! whatever Git started the app, on this machine only, with a bounded answer, and what is said
//! when a call has none. Starting the program and stopping it are the shell's.

/// What stands before the arguments of every call: a file system monitor is a program Git would
/// start and leave running.
pub const FIRST_ARGUMENTS: [&str; 2] = ["-c", "core.fsmonitor=false"];

/// Variables of this prefix are not handed on: the ones a hook inherits name the repository Git
/// runs it for, not the one asked about.
pub const REMOVED_PREFIX: &str = "GIT_";

/// What every call's environment holds: no optional locks, and nothing fetched, also when objects
/// are missing in a partial clone.
pub const ENVIRONMENT: [(&str, &str); 3] = [
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", ""),
];

/// The most output a call reads, in bytes.
pub const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

/// Why a call has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    CannotRun,
    CannotRead,
    TimedOut,
    OutputLimit,
}

impl Failure {
    pub const fn text(self) -> &'static str {
        match self {
            Self::CannotRun => "Could not start Git in the selected folder.",
            Self::CannotRead => "Could not read Git’s result.",
            Self::TimedOut => {
                "Git took too long. Its process was stopped; try again when the disk is less busy."
            }
            Self::OutputLimit => "Git returned more data than this check can safely read.",
        }
    }
}
