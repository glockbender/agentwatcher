//! How much disk a folder takes, the twin of `WorktreeDiskScanner.measuredBytes` in Swift: the
//! bytes set aside for every file and folder under it, a file with several names counted once,
//! nothing on another volume, and no link followed. A `.git` at any depth and every folder Git
//! lists separately (`boundaries`) are left out, so a working copy inside another is not counted
//! twice.
//!
//! A folder that cannot be measured whole answers a failure, never a smaller number: something
//! that vanishes or refuses during the walk, and a folder held by a reparse point that is not a
//! link, such as a cloud folder whose files may be elsewhere.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_watch_core::working_copies::WorktreeScanFailure;

use crate::system::{FileFacts, file_facts};

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// The bit of a reparse tag that says the point names another item: a symbolic link, a junction,
/// a mounted volume.
const NAME_SURROGATE: u32 = 0x2000_0000;

/// The longest one measurement runs, as in Swift.
pub const MEASUREMENT_LIMIT: Duration = Duration::from_secs(10);

/// What the walk does with one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Counted, and its contents walked.
    Folder,
    /// Counted, and nothing under it.
    Item,
    /// On another volume: neither counted nor walked.
    Elsewhere,
}

fn step(facts: &FileFacts, root_volume: u32) -> Result<Step, WorktreeScanFailure> {
    if facts.volume != root_volume {
        return Ok(Step::Elsewhere);
    }
    let folder = facts.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    if facts.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        if facts.reparse_tag & NAME_SURROGATE != 0 {
            return Ok(Step::Item);
        }
        if folder {
            return Err(WorktreeScanFailure::Size);
        }
    }
    Ok(if folder { Step::Folder } else { Step::Item })
}

/// The bytes the folder at `root` takes, by `deadline` and within `MEASUREMENT_LIMIT`. `root` and
/// every boundary are spelled alike, as `plain_canonical` spells them.
///
/// # Errors
///
/// `Size` when anything under the folder cannot be read or the folder itself is not a plain
/// folder; `Timeout` when time runs out.
pub fn measured_bytes(
    root: &Path,
    boundaries: &BTreeSet<PathBuf>,
    deadline: Instant,
) -> Result<i64, WorktreeScanFailure> {
    let end = deadline.min(Instant::now() + MEASUREMENT_LIMIT);
    let top = file_facts(root).map_err(|_| WorktreeScanFailure::Size)?;
    if step(&top, top.volume)? != Step::Folder {
        return Err(WorktreeScanFailure::Size);
    }
    let mut bytes = 0_i64;
    let mut links = BTreeSet::new();
    let mut count = |facts: &FileFacts| -> Result<(), WorktreeScanFailure> {
        let folder = facts.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        if !folder && facts.links > 1 && !links.insert((facts.volume, facts.index)) {
            return Ok(());
        }
        if facts.allocated < 0 {
            return Err(WorktreeScanFailure::Size);
        }
        bytes = bytes
            .checked_add(facts.allocated)
            .ok_or(WorktreeScanFailure::Size)?;
        Ok(())
    };
    count(&top)?;
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|_| WorktreeScanFailure::Size)? {
            if Instant::now() >= end {
                return Err(WorktreeScanFailure::Timeout);
            }
            let entry = entry.map_err(|_| WorktreeScanFailure::Size)?;
            if entry.file_name() == ".git" {
                continue;
            }
            let path = entry.path();
            let facts = file_facts(&path).map_err(|_| WorktreeScanFailure::Size)?;
            match step(&facts, top.volume)? {
                Step::Elsewhere => {}
                Step::Item => count(&facts)?,
                Step::Folder => {
                    if boundaries.contains(&path) {
                        continue;
                    }
                    count(&facts)?;
                    folders.push(path);
                }
            }
        }
    }
    Ok(bytes)
}

/// The path with every link resolved, without the `\\?\` that `canonicalize` puts before a path
/// on Windows, so that it compares with a path Git prints. A path too long for the plain form
/// keeps the prefix.
///
/// # Errors
///
/// What `canonicalize` answers for a path that does not resolve.
pub fn plain_canonical(path: &Path) -> std::io::Result<PathBuf> {
    let resolved = std::fs::canonicalize(path)?;
    let Some(text) = resolved.to_str() else {
        return Ok(resolved);
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{share}")));
    }
    Ok(match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') && rest.len() < 260 => {
            PathBuf::from(rest)
        }
        _ => resolved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(attributes: u32, reparse_tag: u32, volume: u32) -> FileFacts {
        FileFacts {
            attributes,
            reparse_tag,
            allocated: 4096,
            links: 1,
            volume,
            index: 1,
        }
    }

    const SYMLINK: u32 = 0xA000_000C;
    const MOUNT_POINT: u32 = 0xA000_0003;
    const CLOUD: u32 = 0x9000_001A;
    const DEDUP: u32 = 0x8000_0013;

    #[test]
    fn a_link_of_any_kind_is_counted_and_not_followed() {
        let reparse_folder = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT;
        assert_eq!(step(&facts(reparse_folder, SYMLINK, 7), 7), Ok(Step::Item));
        assert_eq!(
            step(&facts(reparse_folder, MOUNT_POINT, 7), 7),
            Ok(Step::Item)
        );
        assert_eq!(
            step(&facts(FILE_ATTRIBUTE_REPARSE_POINT, SYMLINK, 7), 7),
            Ok(Step::Item)
        );
    }

    #[test]
    fn a_folder_held_by_another_reparse_point_cannot_be_measured() {
        let reparse_folder = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT;
        assert_eq!(
            step(&facts(reparse_folder, CLOUD, 7), 7),
            Err(WorktreeScanFailure::Size)
        );
        assert_eq!(
            step(&facts(FILE_ATTRIBUTE_REPARSE_POINT, DEDUP, 7), 7),
            Ok(Step::Item)
        );
    }

    #[test]
    fn another_volume_is_left_out_and_a_plain_folder_is_walked() {
        assert_eq!(
            step(&facts(FILE_ATTRIBUTE_DIRECTORY, 0, 8), 7),
            Ok(Step::Elsewhere)
        );
        assert_eq!(
            step(&facts(FILE_ATTRIBUTE_DIRECTORY, 0, 7), 7),
            Ok(Step::Folder)
        );
        assert_eq!(step(&facts(0x20, 0, 7), 7), Ok(Step::Item));
    }
}
