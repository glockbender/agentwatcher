//! Writing the theme files: a change to the theme in use put into the themes folder by the core's
//! rules (`theme_editor::edited`, `ThemeShelf`), in the form the Swift app writes them
//! (`theme::theme_file`).
//!
//! What a change is and which file it goes into are the core's. This only writes and removes
//! files, each whole or not at all, as `SettingsModel.changeTheme` has `ThemeStore` do on macOS.
//!
//! The core makes a file's name from the theme's by replacing `/` and `:`, as macOS needs. On
//! Windows `\\` divides a path too, so a theme called `..\\x` would be written outside the
//! folder: a file name that is not one plain name is refused here, before anything is written or
//! removed. What to call such a theme's file instead is the owner's to decide (step 5.2 of the
//! Windows plan).

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use agent_watch_core::JsonValue;
use agent_watch_core::theme::{Theme, theme_file};
use agent_watch_core::theme_editor::edited;
use agent_watch_core::theme_store::{ThemeProblem, ThemeShelf, available_file, write_target};
use agent_watch_core::widget_settings::SettingWrite;

use crate::agent_install::replace_file;

/// Why a change to the theme was not made.
#[derive(Debug)]
pub enum EditError {
    /// The core refused it, in its words.
    Problem(ThemeProblem),
    /// The theme's file would not be a plain name in the folder (see the module's opening).
    FileName(String),
    /// The disk said no; the system's words, as Swift shows Foundation's.
    Disk(std::io::Error),
}

/// What a change to the theme came to.
#[derive(Debug)]
pub struct Edited {
    /// What the settings file has to say afterwards: the copy put in use, or the renamed theme.
    /// Written even when `error` is there, so a copy already made is the one in use.
    pub writes: Vec<SettingWrite>,
    pub error: Option<EditError>,
}

/// Makes `change` to the theme in use and writes it into `folder`: first a copy of the built-in
/// theme, when that is the one in use, then the changed theme over its file. A change that
/// changes nothing writes nothing.
///
/// `error` is `Problem` when the core refuses the change, `FileName` when the theme's file would
/// not be a plain name, `Disk` when a file cannot be written or removed. A copy already written
/// stays and is in use, as in Swift.
pub fn edit_theme(
    folder: &Path,
    shelf: &ThemeShelf,
    settings: &BTreeMap<String, JsonValue>,
    change: impl Fn(&mut Theme),
) -> Edited {
    let mut writes = Vec::new();
    let error = edit_into(folder, shelf, settings, change, &mut writes).err();
    Edited { writes, error }
}

fn edit_into(
    folder: &Path,
    shelf: &ThemeShelf,
    settings: &BTreeMap<String, JsonValue>,
    change: impl Fn(&mut Theme),
    writes: &mut Vec<SettingWrite>,
) -> Result<(), EditError> {
    let Some(edit) = edited(shelf, settings, change) else {
        return Ok(());
    };
    let mut shelf = shelf.clone();
    let mut settings = settings.clone();
    let exists = |file: &str| folder.join(file).exists();
    if let Some(copy) = edit.copy {
        let file = available_file(&copy.name, exists);
        write(folder, &file, &copy)?;
        let write = shelf.added(copy, &file);
        settings.insert(write.key.to_owned(), write.value.clone());
        writes.push(write);
    }
    let Some(theme) = shelf
        .save(&edit.theme, &edit.previous)
        .map_err(EditError::Problem)?
    else {
        return Ok(());
    };
    let target = write_target(shelf.file(&edit.previous), &theme.name, exists);
    let old = target
        .removes
        .as_deref()
        .map(|old| in_folder(folder, old))
        .transpose()?;
    write(folder, &target.file, &theme)?;
    if let Some(old) = old {
        match std::fs::remove_file(old) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(EditError::Disk(error));
            }
            _ => {}
        }
    }
    writes.extend(shelf.saved(theme, &edit.previous, &target.file, &settings));
    Ok(())
}

fn write(folder: &Path, file: &str, theme: &Theme) -> Result<(), EditError> {
    let path = in_folder(folder, file)?;
    let bytes = theme_file(theme).ok_or(EditError::Disk(ErrorKind::InvalidData.into()))?;
    replace_file(&path, &bytes).map_err(EditError::Disk)
}

/// `file` in `folder`, when it is one plain name: no folder, root, drive, `.` or `..` in it.
fn in_folder(folder: &Path, file: &str) -> Result<PathBuf, EditError> {
    let mut components = Path::new(file).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) if name == file => Ok(folder.join(name)),
        _ => Err(EditError::FileName(file.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use agent_watch_core::theme::{TOP_LEFT, read_theme};
    use agent_watch_core::theme_store::key;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "AgentWatchThemeTests.{name}.{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn shelf(&self) -> ThemeShelf {
            shelf_of(&self.0)
        }
    }

    /// The themes `folder` holds, as the shell reads them.
    fn shelf_of(folder: &Path) -> ThemeShelf {
        let files: Vec<(String, Vec<u8>)> = std::fs::read_dir(folder)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| {
                        (
                            entry.file_name().into_string().unwrap(),
                            std::fs::read(entry.path()).unwrap(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        ThemeShelf::load(
            files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        )
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Edited {
        /// The writes of an edit that met no problem.
        fn done(self) -> Vec<SettingWrite> {
            assert!(self.error.is_none(), "{:?}", self.error);
            self.writes
        }
    }

    fn applied(writes: &[SettingWrite]) -> BTreeMap<String, JsonValue> {
        writes
            .iter()
            .map(|write| (write.key.to_owned(), write.value.clone()))
            .collect()
    }

    #[test]
    fn a_change_to_the_built_in_theme_writes_a_copy_and_puts_it_in_use() {
        let scratch = Scratch::new("copy");
        let writes = edit_theme(
            &scratch.0,
            &ThemeShelf::default(),
            &BTreeMap::new(),
            |theme| {
                theme.timing.dot.inset = 40.0;
            },
        )
        .done();
        let settings = applied(&writes);
        assert_eq!(
            settings.get(key::THEME),
            Some(&JsonValue::string("Default copy"))
        );
        let written = std::fs::read(scratch.0.join("Default copy.json")).unwrap();
        let theme = read_theme(&written).unwrap();
        assert_eq!(theme.name, "Default copy");
        assert!((theme.timing.dot.inset - 40.0).abs() < f64::EPSILON);
        // Nothing else in the folder: no file left half written.
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);

        // The copy is changed where it is, and stays in use.
        let writes = edit_theme(&scratch.0, &scratch.shelf(), &settings, |theme| {
            theme.timing.dot.corner = TOP_LEFT.to_owned();
        })
        .done();
        assert!(writes.iter().all(
            |write| write.key == key::THEME && write.value == JsonValue::string("Default copy")
        ));
        let theme =
            read_theme(&std::fs::read(scratch.0.join("Default copy.json")).unwrap()).unwrap();
        assert_eq!(theme.timing.dot.corner, TOP_LEFT);
        assert!((theme.timing.dot.inset - 40.0).abs() < f64::EPSILON);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    /// A name with `\\` in it reads as a path on Windows; its file is refused, and nothing is
    /// written or removed anywhere.
    #[test]
    fn a_theme_whose_file_would_leave_the_folder_is_not_written() {
        let scratch = Scratch::new("escape");
        let themes = scratch.0.join("Themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(themes.join("Mine.json"), br#"{"name": "..\\Outside"}"#).unwrap();
        let settings: BTreeMap<String, JsonValue> =
            [(key::THEME.to_owned(), JsonValue::string("..\\Outside"))].into();
        let shelf = shelf_of(&themes);
        let result = edit_theme(&themes, &shelf, &settings, |theme| {
            theme.timing.dot.inset = 40.0;
        });
        assert!(
            matches!(&result.error, Some(EditError::FileName(file)) if file == "..\\Outside.json"),
            "{result:?}"
        );
        assert!(result.writes.is_empty());
        assert!(themes.join("Mine.json").exists());
        assert!(!scratch.0.join("Outside.json").exists());
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn only_a_plain_name_is_a_file_in_the_folder() {
        let folder = Path::new(r"C:\Themes");
        assert_eq!(
            in_folder(folder, "Default copy.json").unwrap(),
            folder.join("Default copy.json")
        );
        for file in [
            r"..\x.json",
            r"a\b.json",
            r"\x.json",
            r"C:x.json",
            r"C:\x.json",
            r"\\host\share\x.json",
            "..",
            ".",
            "",
        ] {
            assert!(
                matches!(in_folder(folder, file), Err(EditError::FileName(_))),
                "{file}"
            );
        }
    }

    #[test]
    fn a_change_that_changes_nothing_writes_nothing() {
        let scratch = Scratch::new("nothing");
        let writes = edit_theme(
            &scratch.0,
            &ThemeShelf::default(),
            &BTreeMap::new(),
            |theme| {
                theme.timing.dot.inset = 28.0;
            },
        )
        .done();
        assert!(writes.is_empty());
        assert!(!scratch.0.exists());
    }

    #[test]
    fn a_renamed_theme_moves_to_a_file_of_its_new_name() {
        let scratch = Scratch::new("rename");
        let settings = applied(
            &edit_theme(
                &scratch.0,
                &ThemeShelf::default(),
                &BTreeMap::new(),
                |theme| {
                    theme.timing.dot.inset = 30.0;
                },
            )
            .done(),
        );
        let writes = edit_theme(&scratch.0, &scratch.shelf(), &settings, |theme| {
            theme.name = "Night".to_owned();
        })
        .done();
        assert_eq!(
            applied(&writes).get(key::THEME),
            Some(&JsonValue::string("Night"))
        );
        assert!(scratch.0.join("Night.json").exists());
        assert!(!scratch.0.join("Default copy.json").exists());
    }
}
