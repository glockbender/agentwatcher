//! The settings file as a table, asked of bytes and maps rather than of a file on disk.
//!
//! The cases named as in Swift are the cases of `PreferenceFileTests` about values, and the two
//! cases of `RowLayoutStoreTests` about seeding. Swift reopens the file to read what was
//! written; here the table is written to JSON text and read back, which is the part of a
//! reopening this crate owns. Where the file lies, a folder that is not there yet, and moving
//! aside a file that cannot be read are the caller's, and their Swift cases stay there; the name
//! it is moved to is asked here, and named as in Swift too. The cases after them exist only here.

use std::collections::BTreeMap;

use agent_watch_core::JsonValue;
use agent_watch_core::settings_file::{
    flag, number, read_settings, replace, seed, settings_file, string, strings,
    unreadable_file_name,
};
use agent_watch_core::time::Moment;
use agent_watch_core::widget_row::{
    RowLayout, RowPart, row_layout_from_settings, row_layout_settings,
};

type Settings = BTreeMap<String, JsonValue>;

fn table<const N: usize>(values: [(&str, JsonValue); N]) -> Settings {
    values
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// The table as the next launch finds it: written as JSON text and read back.
fn reopened(settings: &Settings) -> Settings {
    let text = serde_json::to_vec(&JsonValue::Object(settings.clone())).expect("a table of values");
    read_settings(&text).expect("a settings file")
}

#[test]
fn has_no_value_before_anything_is_written() {
    let settings = Settings::new();

    assert_eq!(string(&settings, "widgetBackground"), None);
    assert_eq!(number(&settings, "widgetBackgroundOpacity"), None);
    assert_eq!(flag(&settings, "lockWidgetSize"), None);
}

#[test]
fn a_value_survives_into_the_next_launch() {
    let settings = table([
        ("widgetBackground", JsonValue::string("slate")),
        ("widgetBackgroundOpacity", JsonValue::Number(0.54)),
        ("lockWidgetSize", JsonValue::Bool(true)),
    ]);

    let reopened = reopened(&settings);
    assert_eq!(string(&reopened, "widgetBackground"), Some("slate"));
    assert_eq!(number(&reopened, "widgetBackgroundOpacity"), Some(0.54));
    assert_eq!(flag(&reopened, "lockWidgetSize"), Some(true));
}

#[test]
fn a_list_of_words_survives_into_the_next_launch() {
    let settings = table([(
        "menuSessionAttentions",
        JsonValue::Array(vec![
            JsonValue::string("needsPerson"),
            JsonValue::string("done"),
        ]),
    )]);

    assert_eq!(
        strings(&reopened(&settings), "menuSessionAttentions"),
        Some(vec!["needsPerson", "done"])
    );
}

/// A person may edit the file by hand. What is not a word in a list is not read as one, and the
/// words beside it still are.
#[test]
fn a_list_keeps_its_words_and_drops_what_is_not_a_word() {
    let settings = table([
        (
            "menuSessionAttentions",
            JsonValue::Array(vec![
                JsonValue::string("done"),
                JsonValue::Number(1.0),
                JsonValue::Null,
            ]),
        ),
        ("notAList", JsonValue::string("done")),
    ]);

    assert_eq!(
        strings(&settings, "menuSessionAttentions"),
        Some(vec!["done"])
    );
    assert_eq!(
        strings(&settings, "notAList"),
        None,
        "a single word is not a list of one"
    );
}

/// Whether a number comes back as a flag: `false` and `0` mean different things here, and a
/// setting that read `0` as "off" by accident would be right until the day someone stored a
/// zero that meant zero.
#[test]
fn a_value_keeps_its_kind_rather_than_its_shape() {
    let settings = table([
        ("aNumber", JsonValue::Number(0.0)),
        ("aFlag", JsonValue::Bool(false)),
    ]);

    let reopened = reopened(&settings);
    assert_eq!(number(&reopened, "aNumber"), Some(0.0));
    assert_eq!(
        flag(&reopened, "aNumber"),
        None,
        "a stored number is not a flag"
    );
    assert_eq!(flag(&reopened, "aFlag"), Some(false));
    assert_eq!(
        number(&reopened, "aFlag"),
        None,
        "a stored flag is not a number"
    );
}

#[test]
fn seeding_fills_only_what_is_missing() {
    let mut settings = table([("widgetBackground", JsonValue::string("slate"))]);

    seed(
        &mut settings,
        &table([
            ("widgetBackground", JsonValue::string("graphite")),
            ("widgetBackgroundOpacity", JsonValue::Number(0.96)),
            ("lockWidgetSize", JsonValue::Bool(false)),
        ]),
    );

    let reopened = reopened(&settings);
    assert_eq!(
        string(&reopened, "widgetBackground"),
        Some("slate"),
        "a choice already made stands"
    );
    assert_eq!(number(&reopened, "widgetBackgroundOpacity"), Some(0.96));
    assert_eq!(flag(&reopened, "lockWidgetSize"), Some(false));
}

/// Seeding runs at every launch, so running it again must be a no-op — including for a value a
/// person has since set back to what the default happens to be.
#[test]
fn seeding_twice_changes_nothing_the_second_time() {
    let mut settings = Settings::new();
    let defaults = table([("widgetBackgroundOpacity", JsonValue::Number(0.96))]);

    seed(&mut settings, &defaults);
    settings.insert("widgetBackgroundOpacity".to_owned(), JsonValue::Number(0.4));
    seed(&mut settings, &defaults);

    assert_eq!(
        number(&reopened(&settings), "widgetBackgroundOpacity"),
        Some(0.4)
    );
}

#[test]
fn replacing_overwrites_whatever_is_there() {
    let mut settings = table([("widgetBackgroundOpacity", JsonValue::Number(0.4))]);

    replace(
        &mut settings,
        &table([("widgetBackgroundOpacity", JsonValue::Number(0.96))]),
    );

    assert_eq!(
        number(&reopened(&settings), "widgetBackgroundOpacity"),
        Some(0.96)
    );
}

/// The file says what the widget is going to do rather than leaving it to the source, so the
/// launch that finds no template writes the app's own out in full.
#[test]
fn a_launch_with_no_template_writes_the_apps_own_out() {
    let mut settings = Settings::new();

    seed(&mut settings, &row_layout_settings(&RowLayout::standard()));

    assert_eq!(row_layout_from_settings(&settings), RowLayout::standard());
    assert_eq!(
        string(&settings, "rowLayout.parts"),
        Some("timer,lamp,agent,fault,name,gap,counters,context")
    );
}

/// And a row somebody has arranged survives every launch after it: seeding fills in the keys a
/// file lacks and touches nothing it already holds.
#[test]
fn a_template_in_the_file_survives_the_next_launchs_seeding() {
    let mut settings = table([("rowLayout.parts", JsonValue::string("lamp,name,gap"))]);

    seed(&mut settings, &row_layout_settings(&RowLayout::standard()));

    assert_eq!(
        row_layout_from_settings(&settings).parts(),
        [RowPart::Lamp, RowPart::Name, RowPart::Gap]
    );
}

#[test]
fn an_unreadable_settings_file_is_kept_under_a_name_of_its_moment() {
    // The moment as a backup's, rounded as `ISO8601DateFormatter` rounds it; the id as
    // Foundation's `uuidString`.
    let moment = Moment::from_unix_nanoseconds(1_796_610_449_900_000_000);
    let id = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0xab, 0xcd, 0xef, 0x0d, 0x0e,
        0xff,
    ];
    assert_eq!(
        unreadable_file_name("settings.json", moment, id).as_deref(),
        Some("settings.json.unreadable-2026-12-07T02-27-29Z-00010203-0405-0607-0809-ABCDEF0D0EFF")
    );
}

// MARK: - Only here

/// A file this app cannot read is no table: not JSON at all, cut short, empty, or JSON that is
/// not one object. Such a file is somebody's and is kept rather than read as empty.
#[test]
fn bytes_that_are_not_one_object_are_not_a_settings_file() {
    for bytes in [
        &br#"{"widgetBackground": "slate", "lockWidgetSize": tru"#[..],
        b"invalid JSON",
        b"",
        b"[]",
        b"\"slate\"",
        b"null",
    ] {
        assert_eq!(
            read_settings(bytes),
            None,
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
    assert_eq!(read_settings(b"{}"), Some(Settings::new()));
}

/// A byte order mark before the text is passed over, as Swift's `JSONDecoder` passes it over
/// (measured on macOS 27.2): a file Notepad saved is read, not moved aside.
#[test]
fn a_byte_order_mark_before_the_settings_is_passed_over() {
    assert_eq!(
        read_settings(b"\xEF\xBB\xBF{\"lockWidgetSize\": true}"),
        read_settings(b"{\"lockWidgetSize\": true}")
    );
    assert!(read_settings(b"\xEF\xBB\xBF{}").is_some());
}

/// A key written twice keeps its first value, as every JSON the Swift app decodes does.
#[test]
fn a_key_written_twice_keeps_its_first_value() {
    let settings =
        read_settings(br#"{"widgetScale": 1.5, "widgetScale": 2}"#).expect("a settings file");

    assert_eq!(number(&settings, "widgetScale"), Some(1.5));
}

/// Seeding says whether it put anything in, so a launch that finds the file complete writes
/// nothing.
#[test]
fn seeding_says_whether_the_file_has_to_be_written() {
    let mut settings = Settings::new();
    let defaults = table([("showsWidget", JsonValue::Bool(true))]);

    assert!(seed(&mut settings, &defaults));
    assert!(!seed(&mut settings, &defaults));
    assert!(!seed(&mut settings, &Settings::new()));
}

/// Values of every other kind are read as no value of the kind asked for: text is not a number
/// or a flag, and a list is not text.
#[test]
fn every_reader_reads_only_its_own_kind() {
    let settings = table([
        ("text", JsonValue::string("1")),
        ("list", JsonValue::Array(vec![JsonValue::string("a")])),
        ("nothing", JsonValue::Null),
    ]);

    assert_eq!(number(&settings, "text"), None);
    assert_eq!(flag(&settings, "text"), None);
    assert_eq!(string(&settings, "list"), None);
    for key in ["text", "list", "nothing"] {
        assert_eq!(flag(&settings, key), None, "{key}");
        assert_eq!(number(&settings, key), None, "{key}");
    }
    assert_eq!(strings(&settings, "nothing"), None);
    assert_eq!(string(&settings, "text"), Some("1"));
}

/// What is written reads back, laid out for a person: one key to a line, in order.
#[test]
fn the_file_is_laid_out_for_a_person() {
    let settings = table([
        ("widgetScale", JsonValue::Number(1.25)),
        ("lockWidgetSize", JsonValue::Bool(true)),
        ("folder", JsonValue::string("/a/b")),
    ]);
    let bytes = settings_file(settings.clone()).expect("a settings file");

    assert_eq!(
        String::from_utf8_lossy(&bytes),
        "{\n  \"folder\" : \"\\/a\\/b\",\n  \"lockWidgetSize\" : true,\n  \"widgetScale\" : 1.25\n}"
    );
    assert_eq!(read_settings(&bytes), Some(settings));
    let endless = table([("widgetScale", JsonValue::Number(f64::INFINITY))]);
    assert_eq!(settings_file(endless), None);
}
