//! The themes on offer, the one in use, and the file a person's own colours become — the
//! `ThemeStoreTests` cases about the store, with the folder played by a list of files.
//!
//! A theme is a file meant to be written by hand or by somebody else, so what the tests hold to
//! is what a sparse, broken or foreign file does — and that the built-in theme is always there
//! to fall back on.

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::json::JsonValue;
use agent_watch_core::theme::{Theme, ThemeMode, ThemeRefusal};
use agent_watch_core::theme_store::{
    Editable, FileNameRules, NEW_NAME, ThemeProblem, ThemeShelf, WriteTarget, available_file,
    available_file_under, default_values, file_stem, file_stem_under, is_dark, is_theme_file, key,
    mode, select, set_mode, unique_name, write_target, write_target_under,
};
use agent_watch_core::widget_settings::{SettingWrite, WidgetSetting, announced_setting};

/// The settings file as the shell keeps it: what each write puts there, and what it announced.
#[derive(Default)]
struct Settings {
    values: BTreeMap<String, JsonValue>,
    announced: Vec<WidgetSetting>,
}

impl Settings {
    fn write(&mut self, write: SettingWrite) {
        if let Some(setting) = announced_setting(write.key) {
            self.announced.push(setting);
        }
        self.values.insert(write.key.to_owned(), write.value);
    }

    fn in_use(&self, themes: &ThemeShelf) -> String {
        themes.theme(&self.values).name
    }
}

fn shelf(files: &[(&str, &str)]) -> ThemeShelf {
    ThemeShelf::load(files.iter().map(|(name, text)| (*name, text.as_bytes())))
}

fn names(shelf: &ThemeShelf) -> Vec<&str> {
    shelf
        .themes()
        .iter()
        .map(|theme| theme.name.as_str())
        .collect()
}

/// What the shell does to make a theme: picks the file, writes it, adds it, selects it.
fn create(shelf: &mut ThemeShelf, settings: &mut Settings, theme: &Theme) -> String {
    let taken: BTreeSet<String> = shelf
        .custom_themes()
        .filter_map(|theme| shelf.file(&theme.name).map(str::to_owned))
        .collect();
    let file = available_file(&theme.name, |file| taken.contains(file));
    settings.write(shelf.added(theme.clone(), &file));
    file
}

// MARK: - Reading the folder

/// A file that cannot be read is named, with what was wrong, and costs nothing else: the
/// built-in theme is still offered and still the one in use.
#[test]
fn a_broken_file_is_reported_and_the_built_in_theme_is_still_offered() {
    let shelf = shelf(&[("Broken.json", "not a theme")]);

    assert_eq!(
        shelf.problems(),
        [("Broken.json".to_owned(), ThemeRefusal::NotJson)]
    );
    assert_eq!(shelf.themes(), [Theme::standard()]);
    assert_eq!(shelf.theme(&BTreeMap::new()), Theme::standard());
}

/// A value of the wrong kind is not guessed at: the file is not read, and is named with what was
/// wrong. A lamp is one value, so a lamp missing a field is one of those.
#[test]
fn a_file_with_a_value_of_the_wrong_kind_is_reported_rather_than_guessed_at() {
    let shelf = shelf(&[
        (
            "Typed.json",
            r#"{"name": "Typed", "dark": {"opacity": "half"}}"#,
        ),
        (
            "Lamp.json",
            r##"{"name": "Lamp", "dark": {"lamps": {"executing": {"color": "#FF0000"}}}}"##,
        ),
    ]);

    assert_eq!(shelf.themes(), [Theme::standard()]);
    let files: Vec<&str> = shelf
        .problems()
        .iter()
        .map(|(file, _)| file.as_str())
        .collect();
    assert_eq!(files, ["Lamp.json", "Typed.json"]);
}

/// Only a `.json` file is a theme; the rest of the folder is passed over without a word.
#[test]
fn only_a_json_file_is_read_and_others_are_passed_over() {
    assert!(is_theme_file("Mine.json"));
    assert!(is_theme_file("a.b.json"));
    assert!(!is_theme_file("Mine.JSON"));
    assert!(!is_theme_file("Mine.json.txt"));
    assert!(!is_theme_file("Mine"));
    assert!(!is_theme_file(".json"));

    let shelf = shelf(&[
        ("notes.txt", "not a theme"),
        ("Mine.json", r#"{"name": "Mine"}"#),
    ]);
    assert_eq!(names(&shelf), ["Default", "Mine"]);
    assert!(shelf.problems().is_empty());
}

/// The files are read in the order of their names, and a theme that claims a name already on
/// offer — the built-in one's included — is read under the next free one.
#[test]
fn files_are_read_in_order_and_a_name_on_offer_is_not_given_twice() {
    let shelf = shelf(&[
        ("b.json", r#"{"name": "Same"}"#),
        ("a.json", r#"{"name": "Same"}"#),
        ("c.json", r#"{"name": "Default"}"#),
        ("d.json", r#"{"name": "  "}"#),
    ]);

    assert_eq!(
        names(&shelf),
        [
            "Default",
            "Same",
            "Same 2",
            "Default (file)",
            "Untitled Theme"
        ]
    );
    assert_eq!(shelf.file("Same"), Some("a.json"));
    assert_eq!(shelf.file("Same 2"), Some("b.json"));
    assert_eq!(shelf.file("Default"), None);
}

#[test]
fn a_name_is_trimmed_and_numbered_until_it_is_free() {
    let taken = BTreeSet::from(["Mine", "Mine 2", "Untitled Theme"]);
    assert_eq!(unique_name(" Mine\n", &taken), "Mine 3");
    assert_eq!(unique_name("\u{3000}Ours\t", &taken), "Ours");
    assert_eq!(unique_name("\r\n", &taken), "Untitled Theme 2");
    assert_eq!(unique_name("Default", &taken), "Default (file)");
    // Foundation trims the zero width space too, and keeps the byte order mark (measured on
    // macOS 27.2).
    assert_eq!(unique_name("\u{200B}Zero", &taken), "Zero");
    assert_eq!(unique_name("\u{FEFF}Mark", &taken), "\u{FEFF}Mark");
}

/// The folder read again tells the widget only when the theme on screen reads differently.
#[test]
fn a_folder_read_again_announces_only_a_change_to_the_theme_in_use() {
    let mine = r#"{"name": "Mine"}"#;
    let mut shelf = shelf(&[("Mine.json", mine)]);
    let mut settings = Settings::default();
    settings.write(select(&shelf.themes()[1]));
    let files = |extra: &'static [(&'static str, &'static str)]| {
        extra.iter().map(|(name, text)| (*name, text.as_bytes()))
    };

    assert!(!shelf.reload(
        files(&[
            ("Mine.json", r#"{"name": "Mine"}"#),
            ("Other.json", r#"{"name": "Other"}"#)
        ]),
        &settings.values
    ));
    assert_eq!(names(&shelf), ["Default", "Mine", "Other"]);
    assert!(shelf.reload(
        files(&[(
            "Mine.json",
            r##"{"name": "Mine", "dark": {"background": "#112233"}}"##
        )]),
        &settings.values
    ));
    assert!(shelf.reload(files(&[]), &settings.values));
    assert_eq!(settings.in_use(&shelf), "Default");
    assert!(!shelf.reload(files(&[]), &settings.values));
}

// MARK: - The mode and the selection

/// Light and dark pick their half of the theme whatever the system's own appearance is.
#[test]
fn the_mode_chooses_the_matching_look() {
    let mut settings = Settings::default();

    settings.write(set_mode(ThemeMode::Light));
    assert_eq!(mode(&settings.values), ThemeMode::Light);
    assert!(!is_dark(mode(&settings.values), true));
    let standard = Theme::standard();
    assert_eq!(
        standard.look(is_dark(mode(&settings.values), true)),
        &standard.light
    );

    settings.write(set_mode(ThemeMode::Dark));
    assert_eq!(mode(&settings.values), ThemeMode::Dark);
    assert!(is_dark(mode(&settings.values), false));

    assert_eq!(
        settings.announced,
        [WidgetSetting::Theme, WidgetSetting::Theme]
    );
}

#[test]
fn auto_follows_the_system_and_an_unknown_mode_is_auto() {
    assert!(is_dark(ThemeMode::Auto, true));
    assert!(!is_dark(ThemeMode::Auto, false));
    let mut values = BTreeMap::new();
    assert_eq!(mode(&values), ThemeMode::Auto);
    values.insert(key::MODE.to_owned(), JsonValue::string("Dark"));
    assert_eq!(mode(&values), ThemeMode::Auto);
    assert_eq!(
        default_values(),
        BTreeMap::from([
            (key::THEME.to_owned(), JsonValue::string("Default")),
            (key::MODE.to_owned(), JsonValue::string("auto")),
        ])
    );
}

/// A name the folder does not hold — a theme deleted in the Finder — is the built-in theme.
#[test]
fn a_selected_name_no_file_holds_is_the_built_in_theme() {
    let shelf = shelf(&[("Mine.json", r#"{"name": "Mine"}"#)]);
    let mut values = BTreeMap::new();
    values.insert(key::THEME.to_owned(), JsonValue::string("Gone"));
    assert_eq!(shelf.theme(&values), Theme::standard());
    values.insert(key::THEME.to_owned(), JsonValue::Number(1.0));
    assert_eq!(shelf.theme(&values), Theme::standard());
}

// MARK: - Making, changing and removing themes

/// Duplicating is how editing starts: the copy is a file of its own, selected, with a name that
/// does not collide with one already on offer.
#[test]
fn duplicate_writes_a_copy_and_selects_it() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();

    let copy = shelf.duplicate(&shelf.theme(&settings.values));
    assert_eq!(
        create(&mut shelf, &mut settings, &copy),
        "Default copy.json"
    );
    assert_eq!(settings.in_use(&shelf), "Default copy");
    assert_eq!(shelf.theme(&settings.values).dark, Theme::standard().dark);

    let again = shelf.duplicate(&Theme::standard());
    create(&mut shelf, &mut settings, &again);

    assert_eq!(settings.in_use(&shelf), "Default copy 2");
    assert_eq!(names(&shelf), ["Default", "Default copy", "Default copy 2"]);
}

/// The built-in theme lives in the code and is never written; the first change to it is made to
/// a copy, which is then the theme in use.
#[test]
fn editing_the_built_in_theme_makes_a_copy_first() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();

    let Editable::Copy(copy) = shelf.editable(&settings.values) else {
        panic!("the built-in theme is copied");
    };
    assert_eq!(copy.name, "Default copy");
    assert_eq!(
        create(&mut shelf, &mut settings, &copy),
        "Default copy.json"
    );
    assert_eq!(settings.in_use(&shelf), "Default copy");

    assert_eq!(
        shelf.editable(&settings.values),
        Editable::Itself(copy),
        "a file is its own copy"
    );
    assert_eq!(
        shelf.save(&Theme::standard(), "Default"),
        Err(ThemeProblem::BuiltIn)
    );
}

/// A save writes the file over, follows a new name onto a new file, and tells the widget only
/// when the theme on screen changed — and only when something did.
#[test]
#[expect(
    clippy::float_cmp,
    reason = "the opacity is the number set, not one computed"
)]
fn saving_writes_the_file_and_follows_a_rename() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let mut theme = shelf.new_theme(&Theme::standard(), "Mine");
    let file = create(&mut shelf, &mut settings, &theme);
    settings.announced.clear();

    assert_eq!(
        shelf.save(&theme, "Mine"),
        Ok(None),
        "nothing changed, so nothing is written"
    );

    theme.dark.opacity = 0.5;
    theme.name = "Renamed".to_owned();
    let saved = shelf
        .save(&theme, "Mine")
        .expect("a save")
        .expect("a change");
    let target = write_target(shelf.file("Mine"), &saved.name, |name| name == file);
    assert_eq!(
        target,
        WriteTarget {
            file: "Renamed.json".to_owned(),
            removes: Some("Mine.json".to_owned()),
        }
    );
    if let Some(write) = shelf.saved(saved, "Mine", &target.file, &settings.values) {
        settings.write(write);
    }

    assert_eq!(settings.announced, [WidgetSetting::Theme]);
    assert_eq!(settings.in_use(&shelf), "Renamed");
    assert_eq!(shelf.file("Renamed"), Some("Renamed.json"));
    assert_eq!(shelf.file("Mine"), None);
    assert_eq!(shelf.theme(&settings.values).dark.opacity, 0.5);
}

/// A theme on screen saved under its own name is still announced, so the widget redraws; one
/// that is not on screen is not.
#[test]
fn a_save_of_the_theme_in_use_is_announced_and_of_another_is_not() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let other = shelf.new_theme(&Theme::standard(), "Other");
    create(&mut shelf, &mut settings, &other);
    let mut mine = shelf.new_theme(&Theme::standard(), "Mine");
    create(&mut shelf, &mut settings, &mine);

    mine.dark.background = "#112233".to_owned();
    let saved = shelf
        .save(&mine, "Mine")
        .expect("a save")
        .expect("a change");
    assert_eq!(
        shelf.saved(saved, "Mine", "Mine.json", &settings.values),
        Some(select(&mine))
    );

    let mut other = other;
    other.dark.background = "#445566".to_owned();
    let saved = shelf
        .save(&other, "Other")
        .expect("a save")
        .expect("a change");
    assert_eq!(
        shelf.saved(saved, "Other", "Other.json", &settings.values),
        None
    );
    assert_eq!(names(&shelf), ["Default", "Other", "Mine"]);
    assert_eq!(
        shelf
            .custom_themes()
            .next()
            .map(|theme| theme.dark.background.as_str()),
        Some("#445566")
    );
}

#[test]
fn a_name_is_neither_empty_nor_one_already_taken() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let first = shelf.new_theme(&Theme::standard(), "First");
    create(&mut shelf, &mut settings, &first);
    let mut second = shelf.new_theme(&Theme::standard(), "Second");
    create(&mut shelf, &mut settings, &second);

    second.name = "First".to_owned();
    assert_eq!(
        shelf.save(&second, "Second"),
        Err(ThemeProblem::NameTaken("First".to_owned()))
    );
    second.name = "  ".to_owned();
    assert_eq!(shelf.save(&second, "Second"), Err(ThemeProblem::EmptyName));
    assert_eq!(settings.in_use(&shelf), "Second");
}

/// A name is trimmed before it is saved, and a theme keeps its own name however it is spelt.
#[test]
fn a_saved_name_is_trimmed_and_may_stay_its_own() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let mut mine = shelf.new_theme(&Theme::standard(), "Mine");
    create(&mut shelf, &mut settings, &mine);

    mine.name = " Mine\n".to_owned();
    let saved = shelf
        .save(&mine, "Mine")
        .expect("a save")
        .expect("a change");
    assert_eq!(saved.name, "Mine");
    assert_eq!(
        shelf.save(&Theme::standard(), "Gone"),
        Err(ThemeProblem::BuiltIn),
        "a theme the shelf does not hold is not written"
    );
}

/// Deleting hands the file to the bin, and the built-in theme takes over if the deleted one was
/// on screen.
#[test]
fn deleting_hands_the_file_over_and_falls_back_to_the_built_in_theme() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let mine = shelf.new_theme(&Theme::standard(), "Mine");
    create(&mut shelf, &mut settings, &mine);

    assert_eq!(shelf.deletable(&mine), Ok("Mine.json"));
    let write = shelf.deleted(&mine, &settings.values);
    assert_eq!(write, Some(select(&Theme::standard())));
    settings.write(write.expect("the built-in theme selected"));

    assert_eq!(shelf.theme(&settings.values), Theme::standard());
    assert_eq!(shelf.custom_themes().count(), 0);
    assert_eq!(
        shelf.deletable(&Theme::standard()),
        Err(ThemeProblem::BuiltIn)
    );
}

/// A theme deleted while another is on screen leaves the selection alone.
#[test]
fn deleting_a_theme_not_in_use_keeps_the_one_in_use() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let gone = shelf.new_theme(&Theme::standard(), "Gone");
    create(&mut shelf, &mut settings, &gone);
    let kept = shelf.new_theme(&Theme::standard(), "Kept");
    create(&mut shelf, &mut settings, &kept);

    assert_eq!(shelf.deleted(&gone, &settings.values), None);
    assert_eq!(settings.in_use(&shelf), "Kept");
    assert_eq!(names(&shelf), ["Default", "Kept"]);
}

/// An imported file joins the folder under a name nobody has, and is put in use. The built-in
/// theme's name is never given away.
#[test]
fn importing_copies_the_file_in_under_a_free_name() {
    let mut shelf = ThemeShelf::default();
    let mut settings = Settings::default();
    let shared = br##"{"name": "Shared", "dark": {"background": "#112233"}}"##;

    let first = shelf.import(shared).expect("a theme");
    create(&mut shelf, &mut settings, &first);
    let second = shelf.import(shared).expect("a theme");
    create(&mut shelf, &mut settings, &second);
    let claimed = shelf.import(br#"{"name": "Default"}"#).expect("a theme");
    create(&mut shelf, &mut settings, &claimed);

    assert_eq!(
        [
            first.name.as_str(),
            second.name.as_str(),
            claimed.name.as_str()
        ],
        ["Shared", "Shared 2", "Default (file)"]
    );
    assert_eq!(settings.in_use(&shelf), "Default (file)");
    assert_eq!(first.dark.background, "#112233");
}

#[test]
fn a_file_that_is_not_a_theme_is_refused_and_nothing_is_added() {
    let shelf = ThemeShelf::default();
    assert_eq!(
        shelf.import(b"not a theme"),
        Err(ThemeProblem::Unreadable(ThemeRefusal::NotJson))
    );
    assert_eq!(shelf.themes(), [Theme::standard()]);
}

// MARK: - Files

/// A name becomes a file name with `/` and `:` replaced, and a file the folder holds — as the
/// file system tells — is not written over.
#[test]
fn a_new_theme_takes_the_first_free_file() {
    assert_eq!(file_stem("A/B:C"), "A-B-C");
    assert_eq!(available_file("Mine", |_| false), "Mine.json");
    assert_eq!(
        available_file("A/B", |file| file == "A-B.json" || file == "A-B 2.json"),
        "A-B 3.json"
    );
}

/// Under Windows' rules what Windows refuses becomes `-` as `/` and `:` do, the dots at the end
/// go, and a device's name before the first dot gets `-` after it; under macOS's nothing of it
/// changes. ADR-0052.
#[test]
fn a_restricted_file_name_holds_nothing_windows_refuses() {
    let restricted = |name| file_stem_under(name, FileNameRules::Restricted);
    for (name, stem) in [
        (r#"A\B*C?D"E<F>G|H/I:J"#, "A-B-C-D-E-F-G-H-I-J"),
        ("Mine.", "Mine"),
        ("Mine...", "Mine"),
        ("a.b", "a.b"),
        (".", "-"),
        ("...", "-"),
        ("..", "-"),
        ("CON", "CON-"),
        ("con", "con-"),
        ("Nul.backup", "Nul-.backup"),
        ("con .x", "con- .x"),
        ("COM1", "COM1-"),
        ("LPT\u{b9}", "LPT\u{b9}-"),
        ("CONSOLE", "CONSOLE"),
        ("COM10", "COM10"),
        ("my CON", "my CON"),
        ("Default copy", "Default copy"),
    ] {
        assert_eq!(restricted(name), stem, "{name}");
    }
    for name in [r"A\B*C", "Mine.", "CON", "a:b"] {
        assert_eq!(
            file_stem_under(name, FileNameRules::Ordinary),
            file_stem(name),
            "{name}"
        );
    }
    assert_eq!(file_stem(r"A\B*C."), r"A\B*C.");
    for name in ["", ".", "...", "CON", r"..\x", "a/b", "?"] {
        let file = available_file_under(name, FileNameRules::Restricted, |_| false);
        assert!(is_theme_file(&file), "{name}: {file}");
        assert!(!file.contains(['/', '\\']), "{name}: {file}");
    }
}

/// Under Windows' rules a file named as macOS would name it moves on its next save, as a renamed
/// theme's does; one already named by the rules is kept.
#[test]
fn a_restricted_save_moves_a_file_the_rules_would_not_name() {
    let restricted = |old, name: &str, exists: &dyn Fn(&str) -> bool| {
        write_target_under(old, name, FileNameRules::Restricted, exists)
    };
    assert_eq!(
        restricted(Some("A*B.json"), "A*B", &|file| file == "A*B.json"),
        WriteTarget {
            file: "A-B.json".to_owned(),
            removes: Some("A*B.json".to_owned())
        }
    );
    assert_eq!(
        restricted(Some("CON-.json"), "CON", &|file| file == "CON-.json"),
        WriteTarget {
            file: "CON-.json".to_owned(),
            removes: None
        }
    );
    assert_eq!(
        restricted(None, "A?B", &|file| file == "A-B.json"),
        WriteTarget {
            file: "A-B 2.json".to_owned(),
            removes: None
        }
    );
}

/// A theme saved under its name keeps its file; a renamed one moves to a free file and the old
/// one goes; a file that never carried the name is replaced by one that does.
#[test]
fn a_saved_theme_keeps_its_file_while_the_file_carries_its_name() {
    assert_eq!(
        write_target(Some("Mine.json"), "Mine", |file| file == "Mine.json"),
        WriteTarget {
            file: "Mine.json".to_owned(),
            removes: None
        }
    );
    assert_eq!(
        write_target(Some("a.json"), "Mine", |file| file == "a.json"),
        WriteTarget {
            file: "Mine.json".to_owned(),
            removes: Some("a.json".to_owned())
        }
    );
    assert_eq!(
        write_target(Some("A-B.json"), "A/B", |file| file == "A-B.json"),
        WriteTarget {
            file: "A-B.json".to_owned(),
            removes: None
        }
    );
    assert_eq!(
        write_target(None, "Mine", |file| file == "Mine.json"),
        WriteTarget {
            file: "Mine 2.json".to_owned(),
            removes: None
        }
    );
}

/// Each refusal in the words the settings window shows.
#[test]
fn each_problem_is_worded_as_the_window_shows_it() {
    let reason = |_: &ThemeRefusal| "the reason".to_owned();
    for (problem, words) in [
        (
            ThemeProblem::NoFolder,
            "There is no folder to keep themes in.",
        ),
        (
            ThemeProblem::Unreadable(ThemeRefusal::NotJson),
            "Not a theme: the reason",
        ),
        (
            ThemeProblem::NameTaken("Mine".to_owned()),
            "A theme called “Mine” already exists.",
        ),
        (ThemeProblem::EmptyName, "A theme needs a name."),
        (
            ThemeProblem::BuiltIn,
            "The built-in theme cannot be changed; edit a copy of it.",
        ),
    ] {
        assert_eq!(problem.message(reason), words);
    }
    assert_eq!(NEW_NAME, "New Theme");
}

/// `été` composed and `e` with a combining accent: one name to Swift's `String`.
const COMPOSED: &str = "\u{E9}t\u{E9}";
const DECOMPOSED: &str = "e\u{301}te\u{301}";

fn named(name: &str) -> String {
    serde_json::json!({ "name": name }).to_string()
}

#[test]
fn a_name_spelled_either_way_is_one_name() {
    let composed = named(COMPOSED);
    let decomposed = named(DECOMPOSED);
    let themes = shelf(&[("a.json", &composed), ("b.json", &decomposed)]);

    let names: Vec<_> = themes
        .themes()
        .iter()
        .map(|theme| theme.name.as_str())
        .collect();
    assert_eq!(names, ["Default", COMPOSED, &format!("{DECOMPOSED} 2")]);
    assert_eq!(themes.file(DECOMPOSED), Some("a.json"));
    assert_eq!(
        unique_name(DECOMPOSED, &BTreeSet::from([COMPOSED])),
        format!("{DECOMPOSED} 2")
    );

    let mut settings = Settings::default();
    settings.write(SettingWrite {
        key: key::THEME,
        value: JsonValue::string(DECOMPOSED),
    });
    assert_eq!(settings.in_use(&themes), COMPOSED);
}

#[test]
fn files_are_read_in_the_order_of_their_composed_spelling() {
    let files = [
        ("Cafe\u{301}z.json", named("Third")),
        ("Caf\u{E9}a.json", named("Second")),
        ("Cafez.json", named("First")),
    ];
    let themes = ThemeShelf::load(files.iter().map(|(file, text)| (*file, text.as_bytes())));

    let names: Vec<_> = themes
        .themes()
        .iter()
        .map(|theme| theme.name.as_str())
        .collect();
    assert_eq!(names, ["Default", "First", "Second", "Third"]);
}

#[test]
fn renaming_to_another_spelling_of_a_taken_name_is_refused() {
    let composed = named(COMPOSED);
    let mine = named("Mine");
    let themes = shelf(&[("a.json", &composed), ("b.json", &mine)]);
    let mut renamed = themes.themes()[2].clone();
    renamed.name = DECOMPOSED.to_owned();

    assert_eq!(
        themes.save(&renamed, "Mine"),
        Err(ThemeProblem::NameTaken(DECOMPOSED.to_owned()))
    );
}

#[test]
fn respelling_a_name_alone_changes_nothing_and_keeps_the_file() {
    let composed = named(COMPOSED);
    let themes = shelf(&[("a.json", &composed)]);
    let mut respelled = themes.themes()[1].clone();
    respelled.name = DECOMPOSED.to_owned();

    assert_eq!(themes.save(&respelled, DECOMPOSED), Ok(None));
    assert_eq!(
        write_target(Some(&format!("{COMPOSED}.json")), DECOMPOSED, |_| true),
        WriteTarget {
            file: format!("{COMPOSED}.json"),
            removes: None,
        }
    );
}

/// A refusal in words, the place in the file named, or "A value" when there is none: what both
/// shells show where Foundation has no sentence of its own.
#[test]
fn a_refusal_is_said_in_the_cores_words() {
    assert_eq!(ThemeRefusal::NotJson.sentence(), "The file is not JSON.");
    assert_eq!(
        ThemeRefusal::Missing {
            at: "light.lamps".to_owned()
        }
        .sentence(),
        "light.lamps is missing."
    );
    assert_eq!(
        ThemeRefusal::WrongKind { at: String::new() }.sentence(),
        "A value is not the kind of value a theme has there."
    );
}
