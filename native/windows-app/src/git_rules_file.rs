//! Git protection's rules file on disk, as Git Protection's page reads and writes it: the half of
//! Swift's `GitProtectionRules.load` and `save` that touches the file. What the file says is the
//! core's (`git_rules`); the executor reads the same file on its own.

use std::io::{ErrorKind, Read};
use std::path::Path;

use agent_watch_core::git_rules::{GitRules, MAX_BYTES, RulesError};

use crate::agent_install::replace_file;

/// Why the file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The file is there and is not a rules file this app reads.
    Rules(RulesError),
    /// The disk refused it.
    Disk(ErrorKind),
}

impl ReadError {
    pub fn text(&self) -> String {
        match self {
            Self::Rules(error) => error.text(),
            Self::Disk(kind) => format!("The file could not be read: {kind}."),
        }
    }
}

/// The rules in `path`; the original ones when there is no file, as Swift's `load` gives them.
///
/// # Errors
///
/// When the file is too large, not a rules file, or the disk refuses it.
pub fn read(path: &Path) -> Result<GitRules, ReadError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(GitRules::default()),
        Err(error) => return Err(ReadError::Disk(error.kind())),
    };
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_BYTES).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ReadError::Disk(error.kind()))?;
    if bytes.len() > MAX_BYTES {
        return Err(ReadError::Rules(RulesError::TooLarge));
    }
    let text = String::from_utf8(bytes).map_err(|_| ReadError::Rules(RulesError::Unreadable))?;
    GitRules::parse(&text).map_err(ReadError::Rules)
}

/// Writes `rules` into `path` whole or not at all, making its folder when it is missing.
///
/// # Errors
///
/// The sentence the page shows when the rules are too large or the disk refuses.
pub fn write(path: &Path, rules: &GitRules) -> Result<(), String> {
    let bytes = rules.bytes().map_err(|error| error.text())?;
    replace_file(path, &bytes)
        .map_err(|error| format!("Could not write {}: {}.", path.display(), error.kind()))
}
