//! The widget's shortcut where the system registers a key by its meaning — a virtual-key code —
//! rather than by its place on the keyboard: how the settings file spells one
//! (`toggleWidgetVirtualKeyShortcut`, `ctrl+alt+W`), which keys it may use, and how it is shown.
//!
//! The key-code shortcut of the menu-bar app (`toggleWidgetShortcut`, `opt+cmd+13`) is the Swift
//! app's own and is not read here. The two are kept under two keys because their texts mean
//! different things: 13 is a place on the keyboard, `W` is the key whatever layout prints it.
//! Registering the combination is the shell's.

use std::collections::BTreeMap;

use crate::json::JsonValue;
use crate::widget_settings::SettingWrite;

/// The settings file's key.
pub const KEY: &str = "toggleWidgetVirtualKeyShortcut";

/// What an installed copy goes by while the file holds no shortcut: `W` for widget, with the two
/// modifiers the menu-bar app's `⌥⌘W` comes closest to. A development copy goes by none, as the
/// Swift app's does, so that it never takes a combination from the installed one.
pub const DEFAULT_TEXT: &str = "ctrl+alt+W";

/// What the file holds when a person has cleared the shortcut, as for the key-code shortcut.
pub const NO_SHORTCUT: &str = "";

/// The keys held with the one pressed. No Windows key: the system keeps combinations with it for
/// itself, so a shortcut made with it would be one the system may take back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyModifiers {
    pub const fn is_empty(self) -> bool {
        !(self.control || self.alt || self.shift)
    }
}

/// A combination the widget's shortcut may be: modifiers and a virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualKeyShortcut {
    pub modifiers: KeyModifiers,
    /// The virtual-key code the system registers.
    pub virtual_key: u16,
}

/// Stored names, in the order they are written and shown: Control, Alt, Shift — the order the
/// system's own menus print them in.
const MODIFIER_NAMES: [(&str, &str); 3] = [("ctrl", "Ctrl"), ("alt", "Alt"), ("shift", "Shift")];

/// The function keys' codes: `F1` is 0x70 and they run on to `F24`.
const F1: u16 = 0x70;
/// Kept for the debugger at all times, the system's documentation says, so never registered.
const F12: u16 = 0x7B;
const F24: u16 = 0x87;

/// Keys with a name of their own rather than their character. Punctuation is left out as on
/// macOS: its virtual-key codes differ from layout to layout far more than letters', so a shortcut
/// set on one would read back as another key.
const NAMED_KEYS: [(&str, u16); 7] = [
    ("Space", 0x20),
    ("Return", 0x0D),
    ("Tab", 0x09),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
];

impl VirtualKeyShortcut {
    /// The combination, if it is one the widget may use: a letter, a digit, a function key but
    /// `F12`, or one of the named keys; and at least one modifier unless the key is a function
    /// key, which nobody types into a document.
    pub fn new(modifiers: KeyModifiers, virtual_key: u16) -> Option<Self> {
        key_name(virtual_key)?;
        if modifiers.is_empty() && !is_function_key(virtual_key) {
            return None;
        }
        Some(Self {
            modifiers,
            virtual_key,
        })
    }

    /// Every virtual key a shortcut may use, for a recorder that asks which of them is down.
    pub fn offered_keys() -> impl Iterator<Item = u16> {
        (0x30..=0x39)
            .chain(0x41..=0x5A)
            .chain((F1..=F24).filter(|code| *code != F12))
            .chain(NAMED_KEYS.iter().map(|(_, code)| *code))
    }

    /// Reads the file's text: modifiers and the key's name joined by `+`, `ctrl+alt+W`. A name it
    /// does not know — `win` among them — makes it no shortcut.
    pub fn from_stored(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = key_code(parts.pop()?)?;
        let mut modifiers = KeyModifiers::default();
        for part in parts {
            match part {
                "ctrl" => modifiers.control = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                _ => return None,
            }
        }
        Self::new(modifiers, key)
    }

    /// What the file holds for it.
    pub fn stored(self) -> String {
        self.joined(|(stored, _)| stored)
    }

    /// The combination as the system's menus print it, `Ctrl+Alt+W`.
    pub fn displayed(self) -> String {
        self.joined(|(_, shown)| shown)
    }

    fn joined(self, name: impl Fn((&'static str, &'static str)) -> &'static str) -> String {
        let held = [
            self.modifiers.control,
            self.modifiers.alt,
            self.modifiers.shift,
        ];
        let mut text = String::new();
        for (names, _) in MODIFIER_NAMES.into_iter().zip(held).filter(|(_, on)| *on) {
            text.push_str(name(names));
            text.push('+');
        }
        // `new` let in only keys with a name.
        text.push_str(&key_name(self.virtual_key).unwrap_or_default());
        text
    }
}

/// The text the file holds, `NO_SHORTCUT` when a person cleared it, or `None` when it holds none —
/// which the caller reads as `DEFAULT_TEXT`, or as none in a development copy.
pub fn stored_text(settings: &BTreeMap<String, JsonValue>) -> Option<&str> {
    match settings.get(KEY) {
        Some(JsonValue::String(text)) => Some(text),
        _ => None,
    }
}

/// The shortcut the app goes by: the file's, or the default when the file holds none and
/// `has_default`. A cleared shortcut, or text that is no shortcut, is none.
pub fn shortcut(
    settings: &BTreeMap<String, JsonValue>,
    has_default: bool,
) -> Option<VirtualKeyShortcut> {
    match stored_text(settings) {
        Some(text) => VirtualKeyShortcut::from_stored(text),
        None if has_default => VirtualKeyShortcut::from_stored(DEFAULT_TEXT),
        None => None,
    }
}

/// Writes the shortcut, or `NO_SHORTCUT` for none.
pub fn set_shortcut(shortcut: Option<VirtualKeyShortcut>) -> SettingWrite {
    let text = shortcut.map_or_else(|| NO_SHORTCUT.to_owned(), VirtualKeyShortcut::stored);
    SettingWrite::new(KEY, JsonValue::String(text))
}

/// The menu's widget line with the shortcut beside it, after a tab, which the system's menus
/// print at the right edge; the line alone while no shortcut is registered, so that the menu never
/// promises a combination that does nothing.
pub fn menu_line(title: &str, registered: Option<&VirtualKeyShortcut>) -> String {
    match registered {
        Some(shortcut) => format!("{title}\t{}", shortcut.displayed()),
        None => title.to_owned(),
    }
}

const fn is_function_key(code: u16) -> bool {
    code >= F1 && code <= F24
}

fn key_name(code: u16) -> Option<String> {
    match code {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(u32::from(code)).map(String::from),
        F12 => None,
        code if is_function_key(code) => Some(format!("F{}", code - F1 + 1)),
        code => NAMED_KEYS
            .iter()
            .find(|(_, named)| *named == code)
            .map(|(name, _)| (*name).to_owned()),
    }
}

fn key_code(name: &str) -> Option<u16> {
    if let [character] = name.as_bytes()
        && (character.is_ascii_uppercase() || character.is_ascii_digit())
    {
        return Some(u16::from(*character));
    }
    if let Some(number) = name.strip_prefix('F')
        && !number.starts_with('0')
        && let Ok(number) = number.parse::<u16>()
        && (1..=24).contains(&number)
    {
        return Some(F1 + number - 1);
    }
    NAMED_KEYS
        .iter()
        .find(|(named, _)| *named == name)
        .map(|(_, code)| *code)
}

/// The General page's group for the shortcut, as the menu-bar app words it.
pub const SECTION_TITLE: &str = "Shortcut";
pub const ROW_TITLE: &str = "Show and hide widget";
pub const CLEAR_TITLE: &str = "Clear";
/// The recorder with no shortcut, and while it waits for a press.
pub const EMPTY_RECORDER: &str = "Click to record";
pub const RECORDING_RECORDER: &str = "Press a combination…";

/// What a shortcut may be made of, said in full: the recorder's tooltip, and the note after a
/// press it will not take. The exceptions are said rather than left to be found.
pub const ACCEPTED_KEYS: &str = "A function key but F12 works alone. Anything else needs Ctrl, \
Alt or Shift held with a letter, a digit or an arrow. Punctuation is not offered: it moves \
between keyboard layouts. Nor is the Win key: the system keeps it.";

/// How the shortcut stands, for the note under the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutStatus {
    None,
    Active(VirtualKeyShortcut),
    /// Another program holds the combination, which the system refuses to share.
    TakenByAnother(VirtualKeyShortcut),
    /// Any other refusal, with the system's error code.
    Refused(VirtualKeyShortcut, u32),
}

/// The note under the group: every reason the shortcut does not work, in one sentence, since the
/// menu stays silent about a shortcut that does not.
pub fn status_line(status: ShortcutStatus) -> String {
    match status {
        ShortcutStatus::None => {
            "No shortcut. The widget is shown and hidden from the icon's menu.".to_owned()
        }
        ShortcutStatus::Active(shortcut) => format!(
            "{} shows and hides the widget from any application.",
            shortcut.displayed()
        ),
        ShortcutStatus::TakenByAnother(shortcut) => format!(
            "Another program holds {}. Record a different one, or close that program and \
             restart Agent Watch.",
            shortcut.displayed()
        ),
        ShortcutStatus::Refused(shortcut, code) => format!(
            "The system would not take {} (error {code}). Record a different one.",
            shortcut.displayed()
        ),
    }
}
