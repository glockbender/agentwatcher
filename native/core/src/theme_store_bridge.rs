//! The themes folder's rules as the Swift app's `ThemeStore` asks for them over the bridge
//! (ADR-0032): which files are themes and under what names, which theme is in use, what may be
//! saved, deleted and imported, which file a theme goes into, and what the settings file gets.
//! The rules are `theme_store`'s; this module only spells them for the app.
//!
//! The bridge keeps nothing between questions. The app sends the shelf it holds — the custom
//! themes in order, each with its file and name — and a theme's body only where a rule looks
//! into it: an edit's and the saved theme's, so that "nothing changed" is the core's to say.
//! The app reads and writes the files' bytes; what is in them is read here, and a theme comes
//! back whole, with every value its file leaves out.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::json::JsonValue;
use crate::settings_bridge::written_json;
use crate::theme::{Theme, ThemeMode, ThemeRefusal, read_theme, theme_file, theme_value};
use crate::theme_store::{
    self, Editable, NEW_NAME, ThemeProblem, ThemeShelf, default_values, select, set_mode,
    write_target,
};
use crate::widget_settings::SettingWrite;

/// One custom theme of the shelf the app holds, in the order it holds them.
#[derive(Deserialize)]
pub(crate) struct Shelved {
    file: String,
    name: String,
    /// The theme as the file writes it; only the rules that look into a body need it.
    #[serde(default)]
    theme: Option<Value>,
}

/// One file of the folder and its bytes.
#[derive(Deserialize)]
pub(crate) struct Listed {
    file: String,
    bytes: Vec<u8>,
}

type Settings = BTreeMap<String, JsonValue>;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The theme keys at the value a fresh file gets.
    Defaults,
    /// The bytes of `theme`'s file, as Swift's `JSONEncoder` writes them.
    File { theme: Value },
    /// The theme in use, by name, and the mode.
    Read {
        settings: Settings,
        shelf: Vec<Shelved>,
    },
    /// Which of the folder's files are themes, in order and under which names, and which are not.
    Load { files: Vec<Listed> },
    /// The theme in use, ready to change: itself, or a copy of the built-in one under this name.
    Editable {
        settings: Settings,
        shelf: Vec<Shelved>,
    },
    /// The name a new theme gets from `name`, or from `NEW_NAME` when it is `null`.
    #[serde(rename_all = "camelCase")]
    NewName {
        shelf: Vec<Shelved>,
        name: Option<String>,
    },
    /// The name a copy of the theme called `name` gets.
    #[serde(rename_all = "camelCase")]
    DuplicateName { shelf: Vec<Shelved>, name: String },
    /// An imported file's theme under the name it gets, or why the file is not a theme.
    Import { shelf: Vec<Shelved>, bytes: Vec<u8> },
    /// Whether a changed theme is written, and under which name.
    #[serde(rename_all = "camelCase")]
    Save {
        shelf: Vec<Shelved>,
        theme: Value,
        previous_name: String,
    },
    /// The file a theme of this name goes into, given the files the folder is known to hold.
    #[serde(rename_all = "camelCase")]
    WriteTarget {
        old_file: Option<String>,
        name: String,
        taken: Vec<String>,
    },
    /// What the settings file gets once a theme was written over the one called `previous_name`.
    #[serde(rename_all = "camelCase")]
    Saved {
        settings: Settings,
        shelf: Vec<Shelved>,
        name: String,
        previous_name: String,
        file: String,
    },
    /// The file of the theme called `name`, if it may be deleted.
    Deletable { shelf: Vec<Shelved>, name: String },
    /// What the settings file gets once the theme called `name` is gone.
    Deleted {
        settings: Settings,
        shelf: Vec<Shelved>,
        name: String,
    },
    /// The write that puts the theme called `name` in use.
    Select { name: String },
    /// The write that sets the mode.
    SetMode { mode: String },
    /// Why nothing can be kept without a folder, in the words the app shows.
    NoFolder,
}

/// The shelf as the app holds it. A body the core cannot read refuses the question: the app
/// wrote it, so the two readers disagree, and no rule should go on from a guess.
fn shelf(shelved: Vec<Shelved>) -> Option<ThemeShelf> {
    let mut shelf = ThemeShelf::default();
    for entry in shelved {
        let theme = body(entry.theme.as_ref(), entry.name)?;
        shelf.added(theme, &entry.file);
    }
    Some(shelf)
}

/// A theme under `name`; without a body, the built-in colours stand in for a rule that never
/// looks at them.
fn body(theme: Option<&Value>, name: String) -> Option<Theme> {
    let mut theme = match theme {
        Some(theme) => read_theme(theme.to_string().as_bytes()).ok()?,
        None => Theme::standard(),
    };
    theme.name = name;
    Some(theme)
}

/// The refusal by its kind and place, and in the words the app shows for it.
fn refusal(refusal: &ThemeRefusal) -> Value {
    let sentence = refusal.sentence();
    match refusal {
        ThemeRefusal::NotJson => json!({ "kind": "notJson", "sentence": sentence }),
        ThemeRefusal::Missing { at } => {
            json!({ "kind": "missing", "at": at, "sentence": sentence })
        }
        ThemeRefusal::WrongKind { at } => {
            json!({ "kind": "wrongKind", "at": at, "sentence": sentence })
        }
    }
}

/// Why a change is refused, by name and in the words the app shows.
fn problem(problem: &ThemeProblem) -> Value {
    let name = match problem {
        ThemeProblem::NoFolder => "noFolder",
        ThemeProblem::Unreadable(_) => "unreadable",
        ThemeProblem::NameTaken(_) => "nameTaken",
        ThemeProblem::EmptyName => "emptyName",
        ThemeProblem::BuiltIn => "builtIn",
    };
    json!({ "problem": name, "sentence": problem.message(ThemeRefusal::sentence) })
}

fn written(write: Option<SettingWrite>) -> Value {
    write.map_or(Value::Null, |write| written_json(&write))
}

/// The folder read: its themes whole, in order and under their names, and what is not one.
fn loaded(files: &[Listed]) -> Value {
    let loaded = ThemeShelf::load(
        files
            .iter()
            .map(|file| (file.file.as_str(), &file.bytes[..])),
    );
    let themes: Vec<_> = loaded
        .custom_themes()
        .map(|theme| {
            json!({
                "file": loaded.file(&theme.name),
                "name": theme.name,
                "theme": theme_value(theme),
            })
        })
        .collect();
    let problems: Vec<_> = loaded
        .problems()
        .iter()
        .map(|(file, reason)| json!({ "file": file, "refusal": refusal(reason) }))
        .collect();
    json!({ "themes": themes, "problems": problems })
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Defaults => json!(default_values()),
        Rule::File { theme } => json!(theme_file(&read_theme(theme.to_string().as_bytes()).ok()?)?),
        Rule::Read {
            settings,
            shelf: shelved,
        } => json!({
            "inUse": shelf(shelved)?.theme(&settings).name,
            "mode": theme_store::mode(&settings).name(),
        }),
        Rule::Load { files } => loaded(&files),
        Rule::Editable {
            settings,
            shelf: shelved,
        } => match shelf(shelved)?.editable(&settings) {
            Editable::Itself(theme) => json!({ "itself": theme.name }),
            Editable::Copy(copy) => json!({ "copy": copy.name }),
        },
        Rule::NewName {
            shelf: shelved,
            name,
        } => json!(
            shelf(shelved)?
                .new_theme(&Theme::standard(), name.as_deref().unwrap_or(NEW_NAME))
                .name
        ),
        Rule::DuplicateName {
            shelf: shelved,
            name,
        } => json!(shelf(shelved)?.duplicate(&body(None, name)?).name),
        Rule::Import {
            shelf: shelved,
            bytes,
        } => match shelf(shelved)?.import(&bytes) {
            Ok(theme) => json!({ "name": theme.name, "theme": theme_value(&theme) }),
            Err(refused) => problem(&refused),
        },
        Rule::Save {
            shelf: shelved,
            theme,
            previous_name,
        } => {
            // The name as the person typed it: the rule trims it and refuses it empty.
            let name = theme.get("name").and_then(Value::as_str)?.to_owned();
            let theme = body(Some(&theme), name)?;
            match shelf(shelved)?.save(&theme, &previous_name) {
                Ok(Some(saved)) => json!({ "name": saved.name }),
                Ok(None) => json!({ "unchanged": true }),
                Err(refused) => problem(&refused),
            }
        }
        Rule::WriteTarget {
            old_file,
            name,
            taken,
        } => {
            let target = write_target(old_file.as_deref(), &name, |file| {
                taken.iter().any(|taken| taken == file)
            });
            json!({ "file": target.file, "removes": target.removes })
        }
        Rule::Saved {
            settings,
            shelf: shelved,
            name,
            previous_name,
            file,
        } => {
            let mut shelf = shelf(shelved)?;
            written(shelf.saved(body(None, name)?, &previous_name, &file, &settings))
        }
        Rule::Deletable {
            shelf: shelved,
            name,
        } => match shelf(shelved)?.deletable(&body(None, name)?) {
            Ok(file) => json!({ "file": file }),
            Err(refused) => problem(&refused),
        },
        Rule::Deleted {
            settings,
            shelf: shelved,
            name,
        } => written(shelf(shelved)?.deleted(&body(None, name)?, &settings)),
        Rule::Select { name } => written_json(&select(&body(None, name)?)),
        Rule::SetMode { mode } => written_json(&set_mode(ThemeMode::named(&mode)?)),
        Rule::NoFolder => problem(&ThemeProblem::NoFolder),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Option<Value> {
        let question = json!({ "op": "themeStoreRule", "rule": rule });
        let answer = crate::engine_bridge::query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    fn bytes(text: &str) -> Value {
        json!(text.as_bytes())
    }

    #[test]
    fn a_folder_answers_its_themes_in_order_and_its_problems() {
        let mut answer = ask(&json!({ "rule": "load", "files": [
            { "file": "b.json", "bytes": bytes(r#"{"name":"Mine"}"#) },
            { "file": "a.json", "bytes": bytes(r#"{"name":"Mine","dark":{"opacity":0.5}}"#) },
            { "file": "c.json", "bytes": bytes("{") },
            { "file": "notes.txt", "bytes": bytes("{}") },
        ] }))
        .unwrap();

        // Whole: what the file says and what it leaves out.
        let mut bodies = Vec::new();
        for theme in answer["themes"].as_array_mut().unwrap() {
            bodies.push(theme.as_object_mut().unwrap().remove("theme").unwrap());
        }
        assert_eq!(bodies[0]["dark"]["opacity"], 0.5);
        assert_eq!(bodies[0]["light"]["background"], "#E3EAF2");
        assert_eq!(bodies[1]["name"], "Mine 2");
        assert_eq!(
            answer,
            json!({
                "themes": [{ "file": "a.json", "name": "Mine" }, { "file": "b.json", "name": "Mine 2" }],
                "problems": [{
                    "file": "c.json",
                    "refusal": { "kind": "notJson", "sentence": "The file is not JSON." },
                }],
            })
        );
    }

    #[test]
    fn a_save_says_whether_anything_changed_and_under_which_name() {
        let mine = json!({ "name": "Mine", "dark": { "background": "#000000" } });
        let shelf = json!([{ "file": "Mine.json", "name": "Mine", "theme": mine }]);
        let save = |theme: Value| {
            ask(&json!({ "rule": "save", "shelf": shelf, "theme": theme, "previousName": "Mine" }))
                .unwrap()
        };

        assert_eq!(save(mine.clone()), json!({ "unchanged": true }));
        assert_eq!(
            save(json!({ "name": " Ours ", "dark": { "background": "#000000" } })),
            json!({ "name": "Ours" })
        );
        assert_eq!(
            save(json!({ "name": "Mine", "dark": { "background": "#000001" } })),
            json!({ "name": "Mine" })
        );
        assert_eq!(
            save(json!({ "name": "Default", "dark": { "background": "#000000" } })),
            json!({ "problem": "nameTaken", "sentence": "A theme called “Default” already exists." })
        );
    }

    #[test]
    fn a_theme_goes_into_the_first_free_file_and_its_writes_announce_the_theme() {
        assert_eq!(
            ask(
                &json!({ "rule": "writeTarget", "oldFile": "Old.json", "name": "A/B",
                "taken": ["A-B.json"] })
            ),
            Some(json!({ "file": "A-B 2.json", "removes": "Old.json" }))
        );
        assert_eq!(
            ask(&json!({ "rule": "select", "name": "Mine" })),
            Some(json!({ "key": "theme", "value": "Mine", "announces": "theme" }))
        );
        assert_eq!(ask(&json!({ "rule": "setMode", "mode": "sepia" })), None);
    }

    #[test]
    fn deleting_the_theme_in_use_puts_the_built_in_one_back() {
        let shelf = json!([{ "file": "Mine.json", "name": "Mine" }]);
        let settings = json!({ "theme": "Mine" });

        assert_eq!(
            ask(&json!({ "rule": "deletable", "shelf": shelf, "name": "Mine" })),
            Some(json!({ "file": "Mine.json" }))
        );
        assert_eq!(
            ask(
                &json!({ "rule": "deleted", "shelf": shelf, "name": "Mine", "settings": settings })
            ),
            Some(json!({ "key": "theme", "value": "Default", "announces": "theme" }))
        );
        assert_eq!(
            ask(&json!({ "rule": "read", "shelf": shelf, "settings": settings })),
            Some(json!({ "inUse": "Mine", "mode": "auto" }))
        );
    }

    #[test]
    fn a_theme_file_is_the_bytes_swift_writes() {
        let written = include_str!("../../../Fixtures/Themes/written-standard.json");
        let theme: Value = serde_json::from_str(written).unwrap();
        let bytes: Vec<u8> =
            serde_json::from_value(ask(&json!({ "rule": "file", "theme": theme })).unwrap())
                .unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), written);
        assert_eq!(
            ask(&json!({ "rule": "file", "theme": "not a theme" })),
            None
        );
    }
}
