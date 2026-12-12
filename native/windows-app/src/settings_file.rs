//! Writing the settings file: the core's settings changes (`SettingWrite`) put into the file as it
//! is on the disk now, in the form the Swift app writes it.
//!
//! What a key means and when to write it are the core's and the shell's. This reads the file
//! again at every write, so a value written by another copy or by hand since the app started is
//! kept, and changes only the keys it is given. A file that is there and does not read as one is
//! somebody's, and is left as it is rather than written over.

use std::io::ErrorKind;
use std::path::Path;

use agent_watch_core::agent_install::configuration_file;
use agent_watch_core::json::JsonValue;
use agent_watch_core::settings_file::read_settings;
use agent_watch_core::widget_settings::SettingWrite;

use crate::agent_install::replace_file;

/// Why the file was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The file is there and is not a settings file; it is left untouched.
    Unreadable,
    /// The disk said no, reading or writing.
    Disk(ErrorKind),
}

/// Puts `writes` into the settings file at `path`, creating it and its folder when they are
/// missing. Whole or not at all: a reader sees the old file or the new one.
///
/// # Errors
///
/// `Unreadable` when the file there is not a settings file, `Disk` when reading or writing fails.
pub fn save(path: &Path, writes: &[SettingWrite]) -> Result<(), SaveError> {
    let mut values = match std::fs::read(path) {
        Ok(bytes) => read_settings(&bytes).ok_or(SaveError::Unreadable)?,
        Err(error) if error.kind() == ErrorKind::NotFound => std::collections::BTreeMap::new(),
        Err(error) => return Err(SaveError::Disk(error.kind())),
    };
    for write in writes {
        values.insert(write.key.to_owned(), write.value.clone());
    }
    // `None` only for a number that is not finite, which no setting is.
    let bytes = configuration_file(&JsonValue::Object(values))
        .ok_or(SaveError::Disk(ErrorKind::InvalidData))?;
    replace_file(path, &bytes).map_err(|error| SaveError::Disk(error.kind()))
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

    #[test]
    fn a_save_changes_its_keys_and_keeps_every_other() {
        let scratch = Scratch::new("keeps");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(
            scratch.file(),
            br#"{"showsWidget": false, "widgetOriginX": 5, "theme": "Mine"}"#,
        )
        .unwrap();
        save(&scratch.file(), &save_origin(Point::new(1540.0, 30.0))).unwrap();
        let saved = values(&scratch.file());
        assert_eq!(saved.get(key::ORIGIN_X), Some(&JsonValue::Number(1540.0)));
        assert_eq!(saved.get(key::ORIGIN_Y), Some(&JsonValue::Number(30.0)));
        assert_eq!(saved.get("showsWidget"), Some(&JsonValue::Bool(false)));
        assert_eq!(saved.get("theme"), Some(&JsonValue::string("Mine")));
        assert_eq!(saved.len(), 4);
    }

    #[test]
    fn a_missing_file_is_created_with_its_folder() {
        let scratch = Scratch::new("missing");
        save(&scratch.file(), &save_origin(Point::new(-1200.0, 8.0))).unwrap();
        let saved = values(&scratch.file());
        assert_eq!(saved.get(key::ORIGIN_X), Some(&JsonValue::Number(-1200.0)));
        assert_eq!(saved.len(), 2);
        // The form the Swift app writes: sorted keys, two spaces, `" : "`.
        let text = std::fs::read_to_string(scratch.file()).unwrap();
        assert!(text.starts_with("{\n  \"widgetOriginX\" : -1200"), "{text}");
    }

    #[test]
    fn a_file_that_does_not_read_is_left_as_it_is() {
        let scratch = Scratch::new("unreadable");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let theirs = b"{\"showsWidget\": false,";
        std::fs::write(scratch.file(), theirs).unwrap();
        assert_eq!(
            save(&scratch.file(), &save_origin(Point::new(1.0, 2.0))),
            Err(SaveError::Unreadable)
        );
        assert_eq!(std::fs::read(scratch.file()).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
    }
}
