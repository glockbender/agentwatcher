//! Writing the settings file: the core's settings changes (`SettingWrite`) put into the file as it
//! is on the disk now, in the form the Swift app writes it.
//!
//! What a key means and when to write it are the core's and the shell's. This reads the file
//! again at every write, so a value written by another copy or by hand since the app started is
//! kept, and changes only the keys it is given. A file that is there and does not read as one is
//! moved aside first, as the Swift app's `PreferenceFile` does: kept beside it under the name the
//! core gives (`unreadable_file_name`), and the new file starts from the settings in force, the
//! values the app read last: a slip in an edit by hand must not reset everything else. So does a
//! file that is gone. A file that cannot be moved is left as it is, and nothing is written over it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use agent_watch_core::agent_install::configuration_file;
use agent_watch_core::json::JsonValue;
use agent_watch_core::settings_file::{read_settings, unreadable_file_name};
use agent_watch_core::widget_settings::SettingWrite;

use crate::agent_install::{now, replace_file};

/// Why the file was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The file is there, is not a settings file, and could not be moved aside; it is left
    /// untouched.
    Unreadable,
    /// The disk said no, reading or writing.
    Disk(ErrorKind),
}

/// Puts `writes` into the settings file at `path`, creating it and its folder when they are
/// missing. `in_force` stands in for a file that is missing or does not read. Whole or not at all:
/// a reader sees the old file or the new one. Returns where a file that did not read was moved,
/// when one was.
///
/// # Errors
///
/// `Unreadable` when the file there is not a settings file and stays, `Disk` when reading or
/// writing fails.
pub fn save(
    path: &Path,
    writes: &[SettingWrite],
    in_force: &BTreeMap<String, JsonValue>,
) -> Result<Option<PathBuf>, SaveError> {
    let (mut values, kept) = current_values(path, in_force)?;
    for write in writes {
        values.insert(write.key.to_owned(), write.value.clone());
    }
    self::write(path, values)?;
    Ok(kept)
}

fn write(path: &Path, values: BTreeMap<String, JsonValue>) -> Result<(), SaveError> {
    // `None` only for a number that is not finite, which no setting is.
    let bytes = configuration_file(&JsonValue::Object(values))
        .ok_or(SaveError::Disk(ErrorKind::InvalidData))?;
    replace_file(path, &bytes).map_err(|error| SaveError::Disk(error.kind()))
}

/// Puts in the file every one of `defaults` it does not have yet, creating it when it is missing,
/// and leaves a complete file alone. Returns where a file that did not read was moved.
///
/// # Errors
///
/// As `save`.
pub fn seed(
    path: &Path,
    defaults: &BTreeMap<String, JsonValue>,
) -> Result<Option<PathBuf>, SaveError> {
    // At a launch nothing is in force yet.
    let (mut values, kept) = current_values(path, &BTreeMap::new())?;
    if agent_watch_core::settings_file::seed(&mut values, defaults) {
        write(path, values)?;
    }
    Ok(kept)
}

/// Moves a file at `path` that does not read as settings aside and writes the settings `in_force`
/// in its place; any other file, and a missing one, is left alone. For a person who comes to the
/// settings after an edit by hand, and for a caller that writes other files on what the settings
/// say. Returns where the file was moved, when it was.
///
/// # Errors
///
/// As `save`.
pub fn keep_aside_if_unreadable(
    path: &Path,
    in_force: &BTreeMap<String, JsonValue>,
) -> Result<Option<PathBuf>, SaveError> {
    let (values, kept) = current_values(path, in_force)?;
    if kept.is_some() {
        write(path, values)?;
    }
    Ok(kept)
}

/// The values the file holds now, after moving it aside when it does not read, or those `in_force`
/// when there is no file. A file moved is read for again: another copy of the app may have written
/// a good one in its place since.
fn current_values(
    path: &Path,
    in_force: &BTreeMap<String, JsonValue>,
) -> Result<(BTreeMap<String, JsonValue>, Option<PathBuf>), SaveError> {
    let mut kept = None;
    // Three looks: one, one after moving a file aside, and one more for a file that went away
    // between reading it and moving it.
    for _ in 0..3 {
        match std::fs::read(path) {
            Ok(bytes) => match read_settings(&bytes) {
                Some(values) => return Ok((values, kept)),
                None => kept = keep_aside(path)?.or(kept),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok((in_force.clone(), kept));
            }
            Err(error) => return Err(SaveError::Disk(error.kind())),
        }
    }
    Err(SaveError::Unreadable)
}

/// Moves the file at `path` beside itself under the core's name for an unreadable one. `None`
/// when it went away before it could be moved.
fn keep_aside(path: &Path) -> Result<Option<PathBuf>, SaveError> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Err(SaveError::Unreadable);
    };
    let kept = now()
        .zip(crate::system::new_id())
        .and_then(|(at, id)| unreadable_file_name(name, at, id))
        .map(|kept| folder.join(kept))
        .ok_or(SaveError::Unreadable)?;
    match std::fs::rename(path, &kept) {
        Ok(()) => Ok(Some(kept)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(SaveError::Unreadable),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use agent_watch_core::geometry::Point;
    use agent_watch_core::widget_frame::{key, save_origin};

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "AgentWatchSettingsTests.{name}.{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("settings.json")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn values(path: &Path) -> std::collections::BTreeMap<String, JsonValue> {
        read_settings(&std::fs::read(path).unwrap()).unwrap()
    }

    fn nothing() -> BTreeMap<String, JsonValue> {
        BTreeMap::new()
    }

    /// What the app runs on: a choice of the person's and a key it does not know.
    fn chosen() -> BTreeMap<String, JsonValue> {
        BTreeMap::from([
            ("showsWidget".to_owned(), JsonValue::Bool(false)),
            ("fromALaterVersion".to_owned(), JsonValue::Number(7.0)),
        ])
    }

    /// An edit by hand that no longer parses costs the person that edit, not the other settings.
    #[test]
    fn a_broken_edit_leaves_the_settings_in_force() {
        let scratch = Scratch::new("in-force");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let theirs = b"{\"showsWidget\": true,";
        std::fs::write(scratch.file(), theirs).unwrap();
        let kept = save(
            &scratch.file(),
            &save_origin(Point::new(1.0, 2.0)),
            &chosen(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(std::fs::read(kept).unwrap(), theirs);
        let mut expected = chosen();
        expected.insert(key::ORIGIN_X.to_owned(), JsonValue::Number(1.0));
        expected.insert(key::ORIGIN_Y.to_owned(), JsonValue::Number(2.0));
        assert_eq!(values(&scratch.file()), expected);

        // A person who only comes to look finds them in the file too.
        std::fs::write(scratch.file(), theirs).unwrap();
        let kept = keep_aside_if_unreadable(&scratch.file(), &chosen()).unwrap();
        assert_eq!(std::fs::read(kept.unwrap()).unwrap(), theirs);
        assert_eq!(values(&scratch.file()), chosen());
    }

    /// A good edit by hand still wins over what the app runs on, and a deleted file is written
    /// again from it.
    #[test]
    fn the_settings_in_force_stand_in_only_for_a_file_that_is_not_there() {
        let scratch = Scratch::new("stand-in");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.file(), br#"{"showsWidget": true}"#).unwrap();
        let at = save_origin(Point::new(1.0, 2.0));
        assert_eq!(save(&scratch.file(), &at, &chosen()), Ok(None));
        let saved = values(&scratch.file());
        assert_eq!(saved.get("showsWidget"), Some(&JsonValue::Bool(true)));
        assert_eq!(saved.len(), 3);

        std::fs::remove_file(scratch.file()).unwrap();
        assert_eq!(
            keep_aside_if_unreadable(&scratch.file(), &chosen()),
            Ok(None)
        );
        assert!(!scratch.file().exists());
        assert_eq!(save(&scratch.file(), &at, &chosen()), Ok(None));
        let saved = values(&scratch.file());
        assert_eq!(saved.get("showsWidget"), Some(&JsonValue::Bool(false)));
        assert_eq!(saved.len(), 4);
    }

    #[test]
    fn a_save_changes_its_keys_and_keeps_every_other() {
        let scratch = Scratch::new("keeps");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(
            scratch.file(),
            br#"{"showsWidget": false, "widgetOriginX": 5, "theme": "Mine"}"#,
        )
        .unwrap();
        assert_eq!(
            save(
                &scratch.file(),
                &save_origin(Point::new(1540.0, 30.0)),
                &nothing()
            ),
            Ok(None)
        );
        let saved = values(&scratch.file());
        assert_eq!(saved.get(key::ORIGIN_X), Some(&JsonValue::Number(1540.0)));
        assert_eq!(saved.get(key::ORIGIN_Y), Some(&JsonValue::Number(30.0)));
        assert_eq!(saved.get("showsWidget"), Some(&JsonValue::Bool(false)));
        assert_eq!(saved.get("theme"), Some(&JsonValue::string("Mine")));
        assert_eq!(saved.len(), 4);
    }

    #[test]
    fn seeding_fills_in_what_is_missing_and_leaves_a_complete_file_alone() {
        let scratch = Scratch::new("seeds");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.file(), br#"{"showsWidget": false}"#).unwrap();
        let defaults = BTreeMap::from([
            ("showsWidget".to_owned(), JsonValue::Bool(true)),
            ("theme".to_owned(), JsonValue::string("Default")),
        ]);
        assert_eq!(seed(&scratch.file(), &defaults), Ok(None));
        let saved = values(&scratch.file());
        assert_eq!(saved.get("showsWidget"), Some(&JsonValue::Bool(false)));
        assert_eq!(saved.get("theme"), Some(&JsonValue::string("Default")));

        // By hand, in a form of its own: a file with every key is not written again.
        let theirs = br#"{"theme":"Mine","showsWidget":false}"#;
        std::fs::write(scratch.file(), theirs).unwrap();
        assert_eq!(seed(&scratch.file(), &defaults), Ok(None));
        assert_eq!(std::fs::read(scratch.file()).unwrap(), theirs);

        std::fs::write(scratch.file(), b"not settings").unwrap();
        assert!(seed(&scratch.file(), &defaults).unwrap().is_some());
        assert_eq!(values(&scratch.file()), defaults);
    }

    #[test]
    fn a_missing_file_is_created_with_its_folder() {
        let scratch = Scratch::new("missing");
        assert_eq!(
            save(
                &scratch.file(),
                &save_origin(Point::new(-1200.0, 8.0)),
                &nothing()
            ),
            Ok(None)
        );
        let saved = values(&scratch.file());
        assert_eq!(saved.get(key::ORIGIN_X), Some(&JsonValue::Number(-1200.0)));
        assert_eq!(saved.len(), 2);
        // The form the Swift app writes: sorted keys, two spaces, `" : "`.
        let text = std::fs::read_to_string(scratch.file()).unwrap();
        assert!(text.starts_with("{\n  \"widgetOriginX\" : -1200"), "{text}");
    }

    #[test]
    fn a_file_that_does_not_read_is_kept_aside_and_a_new_one_written() {
        let scratch = Scratch::new("unreadable");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let theirs = b"{\"showsWidget\": false,";
        std::fs::write(scratch.file(), theirs).unwrap();
        let kept = save(
            &scratch.file(),
            &save_origin(Point::new(1.0, 2.0)),
            &nothing(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(kept.parent(), Some(scratch.0.as_path()));
        let name = kept.file_name().unwrap().to_str().unwrap();
        // `settings.json.unreadable-` and a moment and an id, which the core's cases pin.
        assert!(name.starts_with("settings.json.unreadable-"), "{name}");
        assert_eq!(
            name.len(),
            "settings.json.unreadable-".len() + 20 + 1 + 36,
            "{name}"
        );
        assert_eq!(std::fs::read(&kept).unwrap(), theirs);
        assert_eq!(values(&scratch.file()).len(), 2);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 2);
        // The next write finds a good file and moves nothing.
        assert_eq!(
            save(
                &scratch.file(),
                &save_origin(Point::new(3.0, 4.0)),
                &nothing()
            ),
            Ok(None)
        );
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 2);
    }

    #[test]
    fn a_file_that_does_not_read_and_cannot_be_moved_is_left_as_it_is() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let scratch = Scratch::new("held");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let theirs = b"not settings";
        std::fs::write(scratch.file(), theirs).unwrap();
        // Another program holds it open and does not share its deletion, so it cannot move.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(scratch.file())
            .unwrap();
        assert_eq!(
            save(
                &scratch.file(),
                &save_origin(Point::new(1.0, 2.0)),
                &nothing()
            ),
            Err(SaveError::Unreadable)
        );
        assert_eq!(
            keep_aside_if_unreadable(&scratch.file(), &nothing()),
            Err(SaveError::Unreadable)
        );
        drop(held);
        assert_eq!(std::fs::read(scratch.file()).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn a_good_file_or_none_is_not_moved() {
        let scratch = Scratch::new("good");
        assert_eq!(
            keep_aside_if_unreadable(&scratch.file(), &nothing()),
            Ok(None)
        );
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.file(), b"{}").unwrap();
        assert_eq!(
            keep_aside_if_unreadable(&scratch.file(), &nothing()),
            Ok(None)
        );
        assert_eq!(std::fs::read(scratch.file()).unwrap(), b"{}");
    }

    #[test]
    fn two_ids_from_the_system_differ() {
        let first = crate::system::new_id().unwrap();
        assert_ne!(first, crate::system::new_id().unwrap());
        assert_ne!(first, [0; 16]);
    }
}
