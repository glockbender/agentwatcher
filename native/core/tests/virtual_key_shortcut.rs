//! The widget's shortcut by virtual-key code: how the file spells it, which keys it may use, and
//! that the key-code shortcut of the menu-bar app is left as it was.

use std::collections::BTreeMap;

use agent_watch_core::json::JsonValue;
use agent_watch_core::virtual_key_shortcut::{
    DEFAULT_TEXT, KEY, KeyModifiers, VirtualKeyShortcut, menu_line, set_shortcut, shortcut,
};
use agent_watch_core::widget_settings::{
    WidgetSetting, announced_setting, default_values, key, toggle_shortcut_text,
};

const CONTROL_ALT: KeyModifiers = KeyModifiers {
    control: true,
    alt: true,
    shift: false,
};

fn settings(text: Option<&str>) -> BTreeMap<String, JsonValue> {
    text.map(|text| (KEY.to_owned(), JsonValue::String(text.to_owned())))
        .into_iter()
        .collect()
}

#[test]
fn the_default_is_control_alt_w_and_reads_back_as_it_is_written() {
    let shortcut = VirtualKeyShortcut::from_stored(DEFAULT_TEXT).unwrap();
    assert_eq!(shortcut.modifiers, CONTROL_ALT);
    assert_eq!(shortcut.virtual_key, u16::from(b'W'));
    assert_eq!(shortcut.stored(), "ctrl+alt+W");
    assert_eq!(shortcut.displayed(), "Ctrl+Alt+W");
}

#[test]
fn modifiers_are_written_in_one_order_whatever_order_they_were_read_in() {
    let shortcut = VirtualKeyShortcut::from_stored("shift+alt+ctrl+5").unwrap();
    assert_eq!(shortcut.stored(), "ctrl+alt+shift+5");
    assert_eq!(shortcut.displayed(), "Ctrl+Alt+Shift+5");
}

#[test]
fn a_bare_key_is_refused_unless_it_is_a_function_key() {
    assert_eq!(VirtualKeyShortcut::from_stored("W"), None);
    assert_eq!(VirtualKeyShortcut::from_stored("Left"), None);
    let f5 = VirtualKeyShortcut::from_stored("F5").unwrap();
    assert_eq!(f5.virtual_key, 0x74);
    assert_eq!(f5.displayed(), "F5");
    assert_eq!(
        VirtualKeyShortcut::from_stored("F24").map(|s| s.virtual_key),
        Some(0x87)
    );
}

#[test]
fn f12_the_windows_key_and_punctuation_are_never_a_shortcut() {
    for text in [
        "F12",
        "ctrl+F12",
        "win+W",
        "ctrl+win+W",
        "ctrl+alt+,",
        "ctrl+alt+w",
        "ctrl+alt+F25",
        "ctrl+alt+F0",
        "ctrl+alt+F05",
        "ctrl+alt+",
        "",
        "ctrl+alt+13",
        "opt+cmd+13",
    ] {
        assert_eq!(VirtualKeyShortcut::from_stored(text), None, "{text:?}");
    }
    assert_eq!(VirtualKeyShortcut::new(CONTROL_ALT, 0x7B), None);
    assert_eq!(VirtualKeyShortcut::new(CONTROL_ALT, 0xBC), None);
}

#[test]
fn the_named_keys_keep_their_codes() {
    for (name, code) in [
        ("Space", 0x20),
        ("Return", 0x0D),
        ("Tab", 0x09),
        ("Left", 0x25),
        ("Up", 0x26),
        ("Right", 0x27),
        ("Down", 0x28),
    ] {
        let shortcut = VirtualKeyShortcut::from_stored(&format!("ctrl+{name}")).unwrap();
        assert_eq!(shortcut.virtual_key, code, "{name}");
        assert_eq!(shortcut.stored(), format!("ctrl+{name}"));
    }
}

#[test]
fn a_missing_key_is_the_default_only_where_there_is_one_and_a_cleared_one_is_none() {
    let default = VirtualKeyShortcut::from_stored(DEFAULT_TEXT);
    assert_eq!(shortcut(&settings(None), true), default);
    assert_eq!(shortcut(&settings(None), false), None);
    assert_eq!(shortcut(&settings(Some("")), true), None);
    assert_eq!(shortcut(&settings(Some("nonsense")), true), None);
    assert_eq!(
        shortcut(&settings(Some("alt+F2")), false).map(VirtualKeyShortcut::stored),
        Some("alt+F2".to_owned())
    );
}

#[test]
fn writing_a_shortcut_or_none_puts_text_under_its_own_key() {
    let write = set_shortcut(VirtualKeyShortcut::from_stored("ctrl+shift+K"));
    assert_eq!(write.key, KEY);
    assert_eq!(write.value, JsonValue::String("ctrl+shift+K".to_owned()));
    let cleared = set_shortcut(None);
    assert_eq!(cleared.value, JsonValue::String(String::new()));
    assert_eq!(announced_setting(KEY), Some(WidgetSetting::ToggleShortcut));
}

#[test]
fn the_menu_line_names_the_shortcut_only_while_it_is_registered() {
    let shortcut = VirtualKeyShortcut::from_stored(DEFAULT_TEXT).unwrap();
    assert_eq!(
        menu_line("Hide Widget", Some(&shortcut)),
        "Hide Widget\tCtrl+Alt+W"
    );
    assert_eq!(menu_line("Show Widget", None), "Show Widget");
}

/// The menu-bar app's file is untouched: a fresh install's values hold its key-code text under
/// its own key and nothing under this one.
#[test]
fn the_key_code_shortcut_and_a_fresh_installs_values_are_left_as_they_were() {
    let values = default_values("opt+cmd+13");
    assert!(!values.contains_key(KEY));
    assert_eq!(
        values.get(key::TOGGLE_SHORTCUT),
        Some(&JsonValue::String("opt+cmd+13".to_owned()))
    );
    assert_eq!(toggle_shortcut_text(&values), Some("opt+cmd+13"));
    let mut both = values.clone();
    both.insert(KEY.to_owned(), JsonValue::String("ctrl+alt+Q".to_owned()));
    assert_eq!(toggle_shortcut_text(&both), Some("opt+cmd+13"));
}

#[test]
fn the_note_says_why_a_shortcut_does_not_work() {
    use agent_watch_core::virtual_key_shortcut::{ShortcutStatus, status_line};
    let shortcut = VirtualKeyShortcut::from_stored(DEFAULT_TEXT).unwrap();
    assert_eq!(
        status_line(ShortcutStatus::Active(shortcut)),
        "Ctrl+Alt+W shows and hides the widget from any application."
    );
    assert!(
        status_line(ShortcutStatus::TakenByAnother(shortcut))
            .starts_with("Another program holds Ctrl+Alt+W.")
    );
    assert!(status_line(ShortcutStatus::Refused(shortcut, 5)).contains("(error 5)"));
    assert!(status_line(ShortcutStatus::None).starts_with("No shortcut."));
}

#[test]
fn every_offered_key_is_one_a_shortcut_may_use_and_f12_is_not_offered() {
    let offered: Vec<u16> = VirtualKeyShortcut::offered_keys().collect();
    assert_eq!(offered.len(), 10 + 26 + 23 + 7);
    assert!(!offered.contains(&0x7B));
    for key in offered {
        assert!(
            VirtualKeyShortcut::new(CONTROL_ALT, key).is_some(),
            "{key:#x}"
        );
    }
}
