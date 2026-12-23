//! Writing the theme files: a change to the theme in use put into the themes folder by the core's
//! rules (`theme_editor::edited`, `ThemeShelf`), in the form the Swift app writes them
//! (`theme::theme_file`).
//!
//! What a change is and which file it goes into are the core's. This only writes and removes
//! files, each whole or not at all, as `SettingsModel.changeTheme` has `ThemeStore` do on macOS.
//!
//! The core makes a file's name from the theme's under Windows' rules (`FileNameRules::
//! Restricted`, ADR-0052): what Windows refuses becomes `-`, the dots at the end go, a device's
//! name gets `-`. A file name that is still not one plain name is refused here, before anything
//! is written or removed: no rule of the core should give one, and a theme written outside the
//! folder is worse than one not written.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use agent_watch_core::JsonValue;
use agent_watch_core::theme::{Theme, theme_file};
use agent_watch_core::theme_editor::edited;
use agent_watch_core::theme_store::{
    FileNameRules, ThemeProblem, ThemeShelf, available_file_under, write_target_under,
};
use agent_watch_core::widget_settings::SettingWrite;

use crate::agent_install::replace_file;
pub use crate::system::move_to_recycle_bin;

/// Why a change to the theme was not made.
#[derive(Debug)]
pub enum EditError {
    /// The core refused it, in its words.
    Problem(ThemeProblem),
    /// The theme's file would not be a plain name in the folder: a backstop no rule of the
    /// core reaches (see the module's opening).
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
        let file = available_file_under(&copy.name, FileNameRules::Restricted, exists);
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
    let target = write_target_under(
        shelf.file(&edit.previous),
        &theme.name,
        FileNameRules::Restricted,
        exists,
    );
    let old = target
        .removes
        .as_deref()
        .map(|old| in_folder(folder, old))
        .transpose()?;
    write(folder, &target.file, &theme)?;
    // As in Swift, the renamed theme is in use whether or not its old file goes: a program that
    // holds that file open leaves it in the list as a theme of its own.
    if let Some(old) = old {
        let _ = std::fs::remove_file(old);
    }
    writes.extend(shelf.saved(theme, &edit.previous, &target.file, &settings));
    Ok(())
}

/// Adds `theme` — a new one, a duplicate, an import, its name already free on `shelf` — to
/// `folder` under a free file of Windows' rules and puts it in use, as Swift's `ThemeStore.add`:
/// the selection is written only once the file is there.
pub fn add_theme(folder: &Path, shelf: &ThemeShelf, theme: Theme) -> Edited {
    let file = available_file_under(&theme.name, FileNameRules::Restricted, |file| {
        folder.join(file).exists()
    });
    match write(folder, &file, &theme) {
        Ok(()) => Edited {
            writes: vec![shelf.clone().added(theme, &file)],
            error: None,
        },
        Err(error) => Edited {
            writes: Vec::new(),
            error: Some(error),
        },
    }
}

/// A theme file from anywhere — `bytes`, read by the folder's rules — added under a name of its
/// own and put in use, as Swift's `ThemeStore.importTheme`. A file that is not a theme is
/// refused in the core's words.
pub fn import_theme(folder: &Path, shelf: &ThemeShelf, bytes: &[u8]) -> Edited {
    match shelf.import(bytes) {
        Ok(theme) => add_theme(folder, shelf, theme),
        Err(problem) => Edited {
            writes: Vec::new(),
            error: Some(EditError::Problem(problem)),
        },
    }
}

/// `theme` written to `path` as a file somebody else can import, whole or not at all, as
/// Swift's `ThemeStore.export` writes it atomically.
///
/// # Errors
///
/// The disk's, when the file cannot be written.
pub fn export_theme(theme: &Theme, path: &Path) -> std::io::Result<()> {
    let bytes = theme_file(theme).ok_or(std::io::Error::from(ErrorKind::InvalidData))?;
    replace_file(path, &bytes)
}

/// The name the Save dialog offers for `theme`: its file's name under Windows' rules, since the
/// dialog refuses a name Windows refuses. Swift offers `<name>.json` as it is.
pub fn export_name(theme: &Theme) -> String {
    format!(
        "{}.json",
        agent_watch_core::theme_store::file_stem_under(&theme.name, FileNameRules::Restricted)
    )
}

/// Hands the file of the theme called `name` to `discard` — the Recycle Bin in the app — and,
/// once it is gone, puts the built-in theme in use where that theme was, as Swift's
/// `ThemeStore.delete`. A theme no file holds, or the built-in one, is refused by the core; a
/// file `discard` keeps changes nothing.
pub fn delete_theme(
    folder: &Path,
    shelf: &ThemeShelf,
    settings: &BTreeMap<String, JsonValue>,
    name: &str,
    discard: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Edited {
    let refused = |error| Edited {
        writes: Vec::new(),
        error: Some(error),
    };
    let Some(theme) = shelf.custom_themes().find(|theme| theme.name == name) else {
        return refused(EditError::Problem(ThemeProblem::BuiltIn));
    };
    let file = match shelf.deletable(theme) {
        Ok(file) => file,
        Err(problem) => return refused(EditError::Problem(problem)),
    };
    let path = match in_folder(folder, file) {
        Ok(path) => path,
        Err(error) => return refused(error),
    };
    if let Err(error) = discard(&path) {
        return refused(EditError::Disk(error));
    }
    let theme = theme.clone();
    Edited {
        writes: shelf
            .clone()
            .deleted(&theme, settings)
            .into_iter()
            .collect(),
        error: None,
    }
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
    use agent_watch_core::theme_store::{is_theme_file, key};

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

    /// A name with `\\` in it would read as a path on Windows: its file is named under Windows'
    /// rules, in the folder, and nothing is written outside it.
    #[test]
    fn a_theme_whose_name_reads_as_a_path_stays_in_the_folder() {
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
        assert!(result.error.is_none(), "{result:?}");
        let theme = read_theme(&std::fs::read(themes.join("..-Outside.json")).unwrap()).unwrap();
        assert_eq!(theme.name, "..\\Outside");
        assert!(!themes.join("Mine.json").exists());
        assert!(!scratch.0.join("Outside.json").exists());
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(&themes).unwrap().count(), 1);
    }

    /// Every name Windows refuses or reserves, saved on a real disk: a file of the folder that
    /// is read back as a theme file under the name it was given.
    #[test]
    fn a_hard_name_is_written_and_read_back_under_its_own_name() {
        let scratch = Scratch::new("hard-names");
        for (index, name) in [
            r#"A\\B*C?D"E<F>G|H"#,
            "Mine.",
            "...",
            "CON",
            "nul.backup",
            "COM1",
            "LPT\u{b9}",
            "a/b:c",
        ]
        .into_iter()
        .enumerate()
        {
            let themes = scratch.0.join(index.to_string());
            std::fs::create_dir_all(&themes).unwrap();
            std::fs::write(themes.join("Mine.json"), format!(r#"{{"name": {name:?}}}"#)).unwrap();
            let settings: BTreeMap<String, JsonValue> =
                [(key::THEME.to_owned(), JsonValue::string(name))].into();
            let result = edit_theme(&themes, &shelf_of(&themes), &settings, |theme| {
                theme.timing.dot.inset = 40.0;
            });
            assert!(result.error.is_none(), "{name}: {result:?}");
            let files: Vec<String> = std::fs::read_dir(&themes)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            assert_eq!(files.len(), 1, "{name}: {files:?}");
            assert!(is_theme_file(&files[0]), "{name}: {files:?}");
            let shelf = shelf_of(&themes);
            assert_eq!(shelf.file(name), Some(files[0].as_str()), "{name}");
        }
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

    /// An editor that holds the old file open keeps it there; the renamed theme is in use anyway.
    #[test]
    #[cfg(windows)]
    fn a_renamed_theme_is_in_use_though_its_old_file_is_held() {
        use std::os::windows::fs::OpenOptionsExt;
        const READ_ONLY_SHARE: u32 = 1;
        let scratch = Scratch::new("held");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let old = scratch.0.join("Mine.json");
        std::fs::write(&old, br#"{"name": "Mine"}"#).unwrap();
        let shelf = scratch.shelf();
        let settings = applied(&[select_named("Mine")]);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(READ_ONLY_SHARE)
            .open(&old)
            .unwrap();
        let writes = edit_theme(&scratch.0, &shelf, &settings, |theme| {
            theme.name = "Night".to_owned();
        })
        .done();
        assert_eq!(
            applied(&writes).get(key::THEME),
            Some(&JsonValue::string("Night"))
        );
        assert!(old.exists() && scratch.0.join("Night.json").exists());
        drop(held);
    }

    /// A new theme and a duplicate go into files of their own under free names and are put in
    /// use, as Swift's `ThemeStore.create` and `duplicate`.
    #[test]
    fn a_new_theme_and_a_duplicate_are_written_and_put_in_use() {
        let scratch = Scratch::new("add");
        let shelf = scratch.shelf();
        let new = shelf.new_theme(&Theme::standard(), agent_watch_core::theme_store::NEW_NAME);
        let added = add_theme(&scratch.0, &shelf, new);
        assert!(added.error.is_none(), "{added:?}");
        assert_eq!(added.writes, vec![select_named("New Theme")]);
        let shelf = scratch.shelf();
        let mine = shelf.custom_themes().next().unwrap().clone();
        let copy = add_theme(&scratch.0, &shelf, shelf.duplicate(&mine));
        assert_eq!(copy.writes, vec![select_named("New Theme copy")]);
        let theme =
            read_theme(&std::fs::read(scratch.0.join("New Theme copy.json")).unwrap()).unwrap();
        assert_eq!(theme.name, "New Theme copy");
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 2);
    }

    /// The theme in use, deleted, hands over to the built-in one; another theme deleted writes
    /// nothing; the file goes only by the hand given.
    #[test]
    fn a_deleted_theme_goes_to_the_bin_and_the_built_in_one_takes_over_where_it_was_in_use() {
        let scratch = Scratch::new("delete");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("a.json"), br#"{"name": "Mine"}"#).unwrap();
        std::fs::write(scratch.0.join("b.json"), br#"{"name": "Other"}"#).unwrap();
        let settings: BTreeMap<String, JsonValue> =
            [(key::THEME.to_owned(), JsonValue::string("Mine"))].into();
        let mut binned = Vec::new();
        let other = delete_theme(&scratch.0, &scratch.shelf(), &settings, "Other", |file| {
            binned.push(file.to_owned());
            std::fs::remove_file(file)
        });
        assert!(
            other.error.is_none() && other.writes.is_empty(),
            "{other:?}"
        );
        let in_use = delete_theme(&scratch.0, &scratch.shelf(), &settings, "Mine", |file| {
            binned.push(file.to_owned());
            std::fs::remove_file(file)
        });
        assert!(in_use.error.is_none(), "{in_use:?}");
        assert_eq!(in_use.writes, vec![select_named("Default")]);
        assert_eq!(binned, [scratch.0.join("b.json"), scratch.0.join("a.json")]);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 0);
    }

    /// A bin that keeps the file, the built-in theme and a theme no file holds change nothing.
    #[test]
    fn a_delete_that_is_refused_changes_nothing() {
        let scratch = Scratch::new("refused");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("a.json"), br#"{"name": "Mine"}"#).unwrap();
        let settings: BTreeMap<String, JsonValue> =
            [(key::THEME.to_owned(), JsonValue::string("Mine"))].into();
        let kept = delete_theme(&scratch.0, &scratch.shelf(), &settings, "Mine", |_| {
            Err(ErrorKind::Interrupted.into())
        });
        assert!(matches!(kept.error, Some(EditError::Disk(_))), "{kept:?}");
        assert!(kept.writes.is_empty());
        assert!(scratch.0.join("a.json").exists());
        for name in ["Default", "Nobody"] {
            let refused = delete_theme(&scratch.0, &scratch.shelf(), &settings, name, |_| {
                panic!("nothing is discarded for {name}")
            });
            assert!(
                matches!(
                    refused.error,
                    Some(EditError::Problem(ThemeProblem::BuiltIn))
                ),
                "{name}: {refused:?}"
            );
        }
    }

    /// The real bin: the file leaves the folder. Whether it is in the bin is checked by
    /// `settings-check.ps1` in Windows Sandbox; on a desktop of a person this puts a file into
    /// their bin, so it runs by hand.
    #[test]
    #[ignore = "puts a file into this account's Recycle Bin"]
    fn the_recycle_bin_takes_the_file() {
        let scratch = Scratch::new("bin");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let file = scratch.0.join("AgentWatch bin probe.json");
        std::fs::write(&file, b"{}").unwrap();
        move_to_recycle_bin(&file).unwrap();
        assert!(!file.exists());
    }

    fn select_named(name: &str) -> SettingWrite {
        SettingWrite {
            key: key::THEME,
            value: JsonValue::string(name),
        }
    }

    /// A theme file from elsewhere is added under a name of its own and put in use; one that is
    /// not a theme is refused in the core's words and writes nothing. An exported theme reads
    /// back as the same theme.
    #[test]
    fn an_imported_theme_is_added_and_an_exported_one_reads_back() {
        let scratch = Scratch::new("import");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("Mine.json"), br#"{"name": "Mine"}"#).unwrap();
        let imported = import_theme(&scratch.0, &scratch.shelf(), br#"{"name": "Mine"}"#);
        assert!(imported.error.is_none(), "{imported:?}");
        assert_eq!(imported.writes, vec![select_named("Mine 2")]);
        assert!(scratch.0.join("Mine 2.json").exists());
        let refused = import_theme(&scratch.0, &scratch.shelf(), b"{not json");
        assert!(
            matches!(
                &refused.error,
                Some(EditError::Problem(ThemeProblem::Unreadable(_)))
            ),
            "{refused:?}"
        );
        assert!(refused.writes.is_empty());
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 2);
        let shelf = scratch.shelf();
        let mine = shelf.custom_themes().next().unwrap();
        let out = scratch.0.join("out").join("exported.json");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        export_theme(mine, &out).unwrap();
        assert_eq!(&read_theme(&std::fs::read(&out).unwrap()).unwrap(), mine);
        let hard = Theme {
            name: "A*B?".to_owned(),
            ..Theme::standard()
        };
        assert_eq!(export_name(&hard), "A-B-.json");
    }
}
