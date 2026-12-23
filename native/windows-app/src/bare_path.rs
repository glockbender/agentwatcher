//! A program's path as a word that stands bare in a shell command.
//!
//! Codex on Windows runs Git protection's executor outside its sandbox only by a rule, and only
//! as a plain call: a path that needs quotes needs `&` before them too, and the call stays inside
//! (ADR-0038). The app is installed under the account's folder, whose name may hold a space or
//! letters beyond Latin, so such folders are named by their short names, `C:\Users\12A0~1\…`.
//! Windows keeps those beside the long ones.

use std::path::{Component, Path, PathBuf};

use crate::system::short_name;

/// `path` with every part that cannot stand bare in its short form, or `path` itself when that
/// form is not to be had: a disk may keep no short names. Only the parts that need it change. The
/// app's own folder is made anew by every update, and its short name with it.
pub fn bare_path(path: &Path) -> PathBuf {
    bare_path_by(path, short_name).unwrap_or_else(|| path.to_path_buf())
}

fn bare_path_by(path: &Path, short_name: impl Fn(&Path) -> Option<String>) -> Option<PathBuf> {
    let mut long = PathBuf::new();
    let mut bare = PathBuf::new();
    for part in path.components() {
        long.push(part);
        match part {
            Component::Normal(name) if !name.to_str().is_some_and(stands_bare) => {
                bare.push(short_name(&long).filter(|short| stands_bare(short))?);
            }
            _ => bare.push(part),
        }
    }
    Some(bare)
}

/// Whether a part of a path needs no quotes: the characters the hook accepts in a path it prints
/// for a plain call (`bare` in `native/git-protection/src/hook/mod.rs`).
fn stands_bare(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortened(path: &str, short: Option<&str>) -> Option<String> {
        let found = bare_path_by(Path::new(path), |folder| {
            assert_eq!(
                folder,
                Path::new(r"C:\Users\Иван Петров"),
                "asked of {path}"
            );
            short.map(str::to_owned)
        });
        found.map(|path| path.to_str().unwrap().to_owned())
    }

    #[test]
    fn only_the_part_that_needs_quotes_is_named_in_short() {
        assert_eq!(
            shortened(
                r"C:\Users\Иван Петров\AppData\Local\AgentWatch\current\agent-watch-git.exe",
                Some("12A0~1")
            )
            .as_deref(),
            Some(r"C:\Users\12A0~1\AppData\Local\AgentWatch\current\agent-watch-git.exe")
        );
    }

    #[test]
    fn a_path_that_stands_bare_is_left_as_it_is() {
        for path in [
            r"C:\Users\me\AppData\Local\AgentWatch\current\agent-watch-git.exe",
            r"C:\Users\ILYAPE~1\agent-watch-git.exe",
        ] {
            assert_eq!(shortened(path, None).as_deref(), Some(path));
        }
    }

    /// A disk without short names answers with the long one or with nothing.
    #[test]
    fn a_folder_without_a_usable_short_name_gives_no_bare_path() {
        let path = r"C:\Users\Иван Петров\agent-watch-git.exe";
        for short in [None, Some("Иван Петров"), Some("")] {
            assert_eq!(shortened(path, short), None);
        }
    }
}
