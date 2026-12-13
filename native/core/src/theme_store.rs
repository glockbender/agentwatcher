//! The themes on offer and the one in use: the built-in theme and every file of the themes
//! folder, the names they go by, and what may be saved, deleted and imported. In Swift
//! `ThemeStore`, without its files: the shell lists the folder, says whether a file is there,
//! reads and writes the bytes and moves a deleted file to the bin, and tells this what came of
//! it. Which file a theme goes into is decided here.
//!
//! The built-in theme is never written: it lives in the code, so an update can improve it. A
//! person who changes it gets a copy of their own first.
//!
//! A name is kept as it is written and compared as Swift's `String` compares it: canonically
//! equal spellings — `é` composed and `e` with a combining accent — are one name, and files are
//! read in the order of their composed spelling.

use std::collections::{BTreeMap, BTreeSet};

use crate::json::JsonValue;
use crate::settings_file;
use crate::text::{canonical_order_key, canonically_equal, trimmed};
use crate::theme::{STANDARD_NAME, Theme, ThemeMode, ThemeRefusal, UNTITLED_NAME, read_theme};
use crate::widget_settings::SettingWrite;

/// The settings file's keys: the theme in use, by name, and the mode.
pub mod key {
    pub const THEME: &str = "theme";
    pub const MODE: &str = "themeMode";
}

/// What a fresh installation is given: the built-in theme, following the system.
pub fn default_values() -> BTreeMap<String, JsonValue> {
    [
        (key::THEME, JsonValue::string(STANDARD_NAME)),
        (key::MODE, JsonValue::string(ThemeMode::Auto.name())),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// The mode the file names; anything else follows the system.
pub fn mode(settings: &BTreeMap<String, JsonValue>) -> ThemeMode {
    settings_file::string(settings, key::MODE)
        .and_then(ThemeMode::named)
        .unwrap_or(ThemeMode::Auto)
}

pub fn set_mode(mode: ThemeMode) -> SettingWrite {
    SettingWrite {
        key: key::MODE,
        value: JsonValue::string(mode.name()),
    }
}

pub fn select(theme: &Theme) -> SettingWrite {
    SettingWrite {
        key: key::THEME,
        value: JsonValue::string(&theme.name),
    }
}

/// Whether the dark look is drawn. In `Auto` the system says, and the shell asks it.
pub const fn is_dark(mode: ThemeMode, system_is_dark: bool) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::Auto => system_is_dark,
    }
}

/// Why a change to the themes is refused, in the words the settings window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeProblem {
    NoFolder,
    /// A file that is not a theme; how its reason is worded is the shell's.
    Unreadable(ThemeRefusal),
    NameTaken(String),
    EmptyName,
    BuiltIn,
}

impl ThemeProblem {
    /// The sentence, with the reason a file is unreadable worded by the caller.
    pub fn message(&self, reason: impl FnOnce(&ThemeRefusal) -> String) -> String {
        match self {
            Self::NoFolder => "There is no folder to keep themes in.".to_owned(),
            Self::Unreadable(refusal) => format!("Not a theme: {}", reason(refusal)),
            Self::NameTaken(name) => format!("A theme called “{name}” already exists."),
            Self::EmptyName => "A theme needs a name.".to_owned(),
            Self::BuiltIn => "The built-in theme cannot be changed; edit a copy of it.".to_owned(),
        }
    }
}

/// `name`, or `name 2`, `name 3` and on — whichever is free. The built-in theme's name is never
/// free, so a file that claims it is read as `Default (file)`; a name of nothing but spaces is
/// `Untitled Theme`.
pub fn unique_name(name: &str, taken: &BTreeSet<&str>) -> String {
    let trimmed = trimmed(name);
    let mut base = if trimmed.is_empty() {
        UNTITLED_NAME
    } else {
        trimmed
    }
    .to_owned();
    if base == STANDARD_NAME {
        base.push_str(" (file)");
    }
    let mut candidate = base.clone();
    let mut number = 2_u64;
    while taken.iter().any(|name| canonically_equal(name, &candidate)) {
        candidate = format!("{base} {number}");
        number += 1;
    }
    candidate
}

/// Whether a file of the folder is read as a theme: by its extension, `json` in small letters.
pub fn is_theme_file(file_name: &str) -> bool {
    file_name
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && extension == "json")
}

/// The name a new theme is offered under when the person gives none.
pub const NEW_NAME: &str = "New Theme";

/// What a file name may hold on the system that keeps the themes folder. The system itself is
/// never named here; the shell says which rules its file system has. ADR-0052.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileNameRules {
    /// Only `/` and `:` are out, as on macOS: what `file_stem` and the rest do.
    #[default]
    Ordinary,
    /// Besides, none of `\ * ? " < > |`, no dot at the end, and not a device's name before the
    /// first dot (`CON`, `NUL`, `COM1`…) — the names Windows refuses or reserves. Control
    /// characters are not replaced: the owner's rule names none, and the disk refuses them.
    Restricted,
}

/// The device names a restricted file name may not begin with, compared without regard to
/// letter case: Windows' list, the superscript digits included. Windows 10.0.22621 writes
/// `CON.json` and the rest as files (Measured on Windows 10.0.22621); Microsoft's naming rules
/// reserve them with any extension on earlier Windows, and a themes folder may travel.
const DEVICE_NAMES: [&str; 30] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM0",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT0",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// A theme's name as a file can carry it: `/` and `:`, which a macOS file name cannot hold,
/// become `-`. The name inside the file stays as it was.
pub fn file_stem(name: &str) -> String {
    file_stem_under(name, FileNameRules::Ordinary)
}

/// `file_stem` under the file system's rules. Restricted, the characters Windows refuses become
/// `-` as `/` and `:` do, dots at the end go — a stem of dots alone becomes `-`, since `.json`
/// is no theme file — and a device's name before the first dot gets `-` after it.
pub fn file_stem_under(name: &str, rules: FileNameRules) -> String {
    match rules {
        FileNameRules::Ordinary => name.replace(['/', ':'], "-"),
        FileNameRules::Restricted => {
            let replaced = name.replace(['/', ':', '\\', '*', '?', '"', '<', '>', '|'], "-");
            let stem = replaced.trim_end_matches('.');
            if stem.is_empty() {
                return "-".to_owned();
            }
            let base = stem.split('.').next().unwrap_or(stem).trim_end_matches(' ');
            if DEVICE_NAMES
                .iter()
                .any(|device| device.eq_ignore_ascii_case(base))
            {
                format!("{base}-{}", stem.get(base.len()..).unwrap_or_default())
            } else {
                stem.to_owned()
            }
        }
    }
}

/// The file a theme of this name goes into: `<name>.json`, or `<name> 2.json` and on — the first
/// the folder does not hold. Whether it holds one is the file system's to say, case and all, so
/// the shell answers `exists`.
pub fn available_file(name: &str, exists: impl Fn(&str) -> bool) -> String {
    available_file_under(name, FileNameRules::Ordinary, exists)
}

/// `available_file` under the file system's rules.
pub fn available_file_under(
    name: &str,
    rules: FileNameRules,
    exists: impl Fn(&str) -> bool,
) -> String {
    let stem = file_stem_under(name, rules);
    let mut candidate = format!("{stem}.json");
    let mut number = 2_u64;
    while exists(&candidate) {
        candidate = format!("{stem} {number}.json");
        number += 1;
    }
    candidate
}

/// Where a theme is written: over its old file while that still carries its name, into a free
/// file otherwise. The old file, when it is not the one written, goes for good after the write —
/// it is the same theme, not one for the bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteTarget {
    pub file: String,
    pub removes: Option<String>,
}

pub fn write_target(
    old_file: Option<&str>,
    name: &str,
    exists: impl Fn(&str) -> bool,
) -> WriteTarget {
    write_target_under(old_file, name, FileNameRules::Ordinary, exists)
}

/// `write_target` under the file system's rules: an old file whose name the rules would not
/// give the theme is replaced, as a renamed theme's is.
pub fn write_target_under(
    old_file: Option<&str>,
    name: &str,
    rules: FileNameRules,
    exists: impl Fn(&str) -> bool,
) -> WriteTarget {
    let stem = file_stem_under(name, rules);
    let kept = old_file.filter(|old| {
        old.strip_suffix(".json")
            .is_some_and(|old| canonically_equal(old, &stem))
    });
    let file = kept.map_or_else(|| available_file_under(name, rules, exists), str::to_owned);
    WriteTarget {
        removes: old_file.filter(|old| *old != file).map(str::to_owned),
        file,
    }
}

/// By name alone: a file that calls its theme `Default` is read under another name.
pub fn is_built_in(theme: &Theme) -> bool {
    theme.name == STANDARD_NAME
}

/// What an edit starts from: the theme in use when it is a file, or a copy to make of the
/// built-in one first.
#[derive(Debug, Clone, PartialEq)]
pub enum Editable {
    Itself(Theme),
    /// The copy, under a free name: the caller writes it, adds it and puts it in use.
    Copy(Theme),
}

/// The themes on offer: the built-in one first, then each file the folder held that is a
/// theme, in the order of the files' names, each under a name no other has.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeShelf {
    themes: Vec<Theme>,
    /// Each custom theme's file, by theme name: the name inside a file is what counts, and the
    /// file may be called anything.
    files: BTreeMap<String, String>,
    /// The files that are not themes, with why.
    problems: Vec<(String, ThemeRefusal)>,
}

impl Default for ThemeShelf {
    fn default() -> Self {
        Self {
            themes: vec![Theme::standard()],
            files: BTreeMap::new(),
            problems: Vec::new(),
        }
    }
}

impl ThemeShelf {
    /// The folder's files as the caller read them, by file name. A file that is not `.json` is
    /// passed over; one that is not a theme is a problem, and costs nothing else.
    pub fn load<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let mut listed: Vec<_> = files
            .into_iter()
            .filter(|(name, _)| is_theme_file(name))
            .collect();
        listed.sort_by_cached_key(|(name, _)| canonical_order_key(name));
        let mut shelf = Self::default();
        for (file, bytes) in listed {
            match read_theme(bytes) {
                Ok(theme) => shelf.add(theme, file),
                Err(refusal) => shelf.problems.push((file.to_owned(), refusal)),
            }
        }
        shelf
    }

    /// The folder read again: a theme dropped in, edited or removed is picked up. The answer is
    /// whether the theme in use reads differently now — an announcement of
    /// `WidgetSetting::Theme` with nothing to write — so the widget shows the edit.
    pub fn reload<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
        settings: &BTreeMap<String, JsonValue>,
    ) -> bool {
        let in_use = self.theme(settings);
        *self = Self::load(files);
        self.theme(settings) != in_use
    }

    pub fn themes(&self) -> &[Theme] {
        &self.themes
    }

    pub fn problems(&self) -> &[(String, ThemeRefusal)] {
        &self.problems
    }

    /// The file a custom theme is kept in.
    pub fn file(&self, name: &str) -> Option<&str> {
        self.files
            .get(&canonical_order_key(name))
            .map(String::as_str)
    }

    /// Every theme but the built-in one: the ones a person can edit, rename and delete.
    pub fn custom_themes(&self) -> impl Iterator<Item = &Theme> {
        self.themes.iter().filter(|theme| !is_built_in(theme))
    }

    /// The theme the settings file names, or the built-in one.
    pub fn theme(&self, settings: &BTreeMap<String, JsonValue>) -> Theme {
        let name = settings_file::string(settings, key::THEME);
        self.themes
            .iter()
            .find(|theme| name.is_some_and(|name| canonically_equal(&theme.name, name)))
            .cloned()
            .unwrap_or_else(Theme::standard)
    }

    fn names(&self) -> BTreeSet<&str> {
        self.themes
            .iter()
            .map(|theme| theme.name.as_str())
            .collect()
    }

    /// A theme just read or written, under a name no other has.
    fn add(&mut self, mut theme: Theme, file: &str) {
        theme.name = unique_name(&theme.name, &self.names());
        self.files
            .insert(canonical_order_key(&theme.name), file.to_owned());
        self.themes.push(theme);
    }

    /// The theme of this name, spelled either way.
    fn named(&self, name: &str) -> Option<&Theme> {
        self.themes
            .iter()
            .find(|theme| canonically_equal(&theme.name, name))
    }

    /// A copy of `source` under a free name, for the caller to write and then `added`.
    pub fn new_theme(&self, source: &Theme, name: &str) -> Theme {
        Theme {
            name: unique_name(name, &self.names()),
            ..source.clone()
        }
    }

    /// The copy the shelf makes of a theme: `<name> copy`, or the next free name.
    pub fn duplicate(&self, theme: &Theme) -> Theme {
        self.new_theme(theme, &format!("{} copy", theme.name))
    }

    /// A new theme the caller wrote into `file`. It is in use at once: the answer is the
    /// selection to write.
    pub fn added(&mut self, theme: Theme, file: &str) -> SettingWrite {
        let write = select(&theme);
        self.files
            .insert(canonical_order_key(&theme.name), file.to_owned());
        self.themes.push(theme);
        write
    }

    /// What an edit of the theme in use starts from.
    pub fn editable(&self, settings: &BTreeMap<String, JsonValue>) -> Editable {
        let current = self.theme(settings);
        if is_built_in(&current) {
            Editable::Copy(self.duplicate(&current))
        } else {
            Editable::Itself(current)
        }
    }

    /// A file from anywhere, read by the same rules as the folder, as a new theme under a name
    /// of its own, for the caller to write and add.
    ///
    /// # Errors
    ///
    /// `Unreadable`, with what is wrong with the file, when it is not a theme.
    pub fn import(&self, bytes: &[u8]) -> Result<Theme, ThemeProblem> {
        let theme = read_theme(bytes).map_err(ThemeProblem::Unreadable)?;
        Ok(self.new_theme(&theme, &theme.name))
    }

    /// Whether a changed theme may be written over the one it was, which may have had another
    /// name: the theme to write, with its name trimmed, or nothing when nothing changed — a
    /// colour well reports every shade the pointer passes, and each write rebuilds every row.
    ///
    /// # Errors
    ///
    /// `BuiltIn` when the theme it was is the built-in one or not on offer, `EmptyName` for a
    /// name of nothing but spaces, `NameTaken` for another theme's name.
    pub fn save(&self, theme: &Theme, previous_name: &str) -> Result<Option<Theme>, ThemeProblem> {
        let Some(previous) = self
            .named(previous_name)
            .filter(|previous| !is_built_in(previous))
        else {
            return Err(ThemeProblem::BuiltIn);
        };
        if canonically_equal(&theme.name, &previous.name)
            && (Theme {
                name: previous.name.clone(),
                ..theme.clone()
            }) == *previous
        {
            return Ok(None);
        }
        let name = trimmed(&theme.name);
        if name.is_empty() {
            return Err(ThemeProblem::EmptyName);
        }
        if !canonically_equal(name, previous_name) && self.named(name).is_some() {
            return Err(ThemeProblem::NameTaken(name.to_owned()));
        }
        Ok(Some(Theme {
            name: name.to_owned(),
            ..theme.clone()
        }))
    }

    /// A theme the caller wrote over `previous_name`, into `file`. The widget follows the theme
    /// in use, and only that one: the answer is the selection to write when it was the one.
    pub fn saved(
        &mut self,
        theme: Theme,
        previous_name: &str,
        file: &str,
        settings: &BTreeMap<String, JsonValue>,
    ) -> Option<SettingWrite> {
        let was_in_use = canonically_equal(&self.theme(settings).name, previous_name);
        self.files.remove(&canonical_order_key(previous_name));
        self.files
            .insert(canonical_order_key(&theme.name), file.to_owned());
        let write = was_in_use.then(|| select(&theme));
        match self
            .themes
            .iter_mut()
            .find(|old| canonically_equal(&old.name, previous_name))
        {
            Some(old) => *old = theme,
            None => self.themes.push(theme),
        }
        write
    }

    /// The file to hand to the bin for a theme.
    ///
    /// # Errors
    ///
    /// `BuiltIn` for the built-in theme and for one no file holds.
    pub fn deletable(&self, theme: &Theme) -> Result<&str, ThemeProblem> {
        if is_built_in(theme) {
            return Err(ThemeProblem::BuiltIn);
        }
        self.file(&theme.name).ok_or(ThemeProblem::BuiltIn)
    }

    /// A theme whose file the caller handed to the bin. The built-in theme takes over where it
    /// was in use: the answer is the selection to write then.
    pub fn deleted(
        &mut self,
        theme: &Theme,
        settings: &BTreeMap<String, JsonValue>,
    ) -> Option<SettingWrite> {
        let was_in_use = canonically_equal(&self.theme(settings).name, &theme.name);
        self.files.remove(&canonical_order_key(&theme.name));
        self.themes
            .retain(|kept| !canonically_equal(&kept.name, &theme.name));
        was_in_use.then(|| select(&Theme::standard()))
    }
}
