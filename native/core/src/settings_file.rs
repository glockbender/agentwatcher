//! The settings file as a table: what its bytes read as, the four kinds of value a setting is
//! read as, and the two ways a set of values goes into it at once.
//!
//! The file is a flat JSON object of plain values, one key per setting — the Swift app's
//! `PreferenceFile`. Where it lies and reading and writing its bytes are the caller's; so is
//! moving aside a file that could not be read, under the name `unreadable_file_name` gives it.
//! What each key means is the module of its subject: `widget_row` for the row's template.

use std::collections::BTreeMap;

use crate::agent_install::configuration_file;
use crate::json::JsonValue;
use crate::time::Moment;

/// The values a settings file holds, or `None` when its bytes are not a settings file: not
/// JSON, or JSON that is not one object. Such a file is somebody's, and is kept rather than
/// written over; a missing file is no file at all, and is the caller's to tell apart.
///
/// A key written twice keeps its first value, as every JSON the Swift app decodes does, and a byte
/// order mark before the text is passed over, as Swift's `JSONDecoder` does — measured on macOS
/// 27.2, it reads `EF BB BF {"a": 1}` as `["a": 1]` — so a file Notepad saved is not moved aside.
pub fn read_settings(bytes: &[u8]) -> Option<BTreeMap<String, JsonValue>> {
    match JsonValue::object_from_bytes(bytes)? {
        JsonValue::Object(values) => Some(values),
        _ => None,
    }
}

/// The file's bytes for these values: indented and in the order of the keys, for a person to read
/// and correct by hand. `None` when a number is not one JSON can hold; nothing is written then.
pub fn settings_file(settings: BTreeMap<String, JsonValue>) -> Option<Vec<u8>> {
    configuration_file(&JsonValue::Object(settings))
}

/// The text under `key`, or nothing when the key holds anything else.
pub fn string<'a>(settings: &'a BTreeMap<String, JsonValue>, key: &str) -> Option<&'a str> {
    settings.get(key).and_then(JsonValue::as_str)
}

/// The number under `key`. A value keeps its kind rather than its shape: `false` is not `0`,
/// and `"1"` is not `1`.
pub fn number(settings: &BTreeMap<String, JsonValue>, key: &str) -> Option<f64> {
    match settings.get(key) {
        Some(JsonValue::Number(number)) => Some(*number),
        _ => None,
    }
}

/// The flag under `key`: `true` or `false` written as such, never a number.
pub fn flag(settings: &BTreeMap<String, JsonValue>, key: &str) -> Option<bool> {
    match settings.get(key) {
        Some(JsonValue::Bool(flag)) => Some(*flag),
        _ => None,
    }
}

/// The words in a list, or nothing when the key holds no list. Whatever else a hand-edited list
/// holds is skipped, and its words are still read; a single word is not a list of one.
pub fn strings<'a>(settings: &'a BTreeMap<String, JsonValue>, key: &str) -> Option<Vec<&'a str>> {
    match settings.get(key) {
        Some(JsonValue::Array(values)) => {
            Some(values.iter().filter_map(JsonValue::as_str).collect())
        }
        _ => None,
    }
}

/// Puts in every default the settings do not already have, and says whether that changed
/// anything — whether the file has to be written.
///
/// Called at every launch, which is what makes the file complete: a fresh install gets the
/// whole configuration written out, and a version that adds a setting fills in that one key
/// without touching anything a person has chosen — even a value set back to the default.
pub fn seed(
    settings: &mut BTreeMap<String, JsonValue>,
    defaults: &BTreeMap<String, JsonValue>,
) -> bool {
    let mut changed = false;
    for (key, value) in defaults {
        if !settings.contains_key(key) {
            settings.insert(key.clone(), value.clone());
            changed = true;
        }
    }
    changed
}

/// Puts these values in whatever is there now, in one write. For a reset.
pub fn replace(settings: &mut BTreeMap<String, JsonValue>, values: &BTreeMap<String, JsonValue>) {
    settings.extend(
        values
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
}

/// The name a settings file that does not read is kept under before a new one takes its place:
/// `<name>.unreadable-<moment>-<id>`, as the Swift app's `PreferenceFile` names it. The moment is
/// written as a backup's (`agent_install::backup_name`), the id as Foundation's `uuidString`:
/// sixteen bytes in upper-case hexadecimal, grouped 8-4-4-4-12. The clock and the id are the
/// caller's. `None` only where `backup_name` gives none.
pub fn unreadable_file_name(file_name: &str, at: Moment, id: [u8; 16]) -> Option<String> {
    use std::fmt::Write as _;
    let stamp = crate::agent_install::utc_stamp(at)?;
    let mut uuid = String::with_capacity(36);
    for (index, byte) in id.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            uuid.push('-');
        }
        // Writing into a `String` does not fail.
        let _ = write!(uuid, "{byte:02X}");
    }
    Some(format!("{file_name}.unreadable-{stamp}-{uuid}"))
}
