//! The widget's shortcut, the twin of Swift's `WidgetShortcutController`: the combination the
//! settings name (`virtual_key_shortcut` of the core) held through `global_shortcut` of
//! `windows-app`, how it stands, and the General page's recorder. A press calls the icon's
//! `Show Widget` / `Hide Widget` on the event loop. A combination that is not taken stops
//! nothing: the menu and the General page still show the widget (fail-open).

use agent_watch_core::virtual_key_shortcut::{
    ACCEPTED_KEYS, EMPTY_RECORDER, RECORDING_RECORDER, ShortcutStatus, VirtualKeyShortcut,
    status_line,
};
use agent_watch_windows::global_shortcut::{
    GlobalShortcut, Modifiers, RegistrationOutcome, Shortcut,
};

/// What a press on the recorder came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Not taken by the recorder: a modifier alone, or the recorder is not listening.
    Ignored,
    /// Escape: the shortcut stays as it was.
    Cancelled,
    /// Backspace or Delete: no shortcut.
    Cleared,
    Taken(VirtualKeyShortcut),
    /// A press that is no shortcut; the note says what one may be.
    Refused,
}

/// The virtual keys a recorder answers to with something else than a combination.
const ESCAPE: u32 = 0x1B;
const BACKSPACE: u32 = 0x08;
const DELETE: u32 = 0x2E;

/// Whether a key is one of the modifiers, which arrive as presses of their own.
const fn is_modifier_key(key: u32) -> bool {
    matches!(key, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

pub struct Shortcuts {
    /// The registrar's thread, or `None` when it could not start: the shortcut then does
    /// nothing, and everything else works.
    registrar: Option<GlobalShortcut>,
    /// What the settings name.
    wanted: Option<VirtualKeyShortcut>,
    status: ShortcutStatus,
    /// How it stood when the event log last heard of it.
    told: ShortcutStatus,
    /// The recorder listens; the combination is let go meanwhile, so that pressing it does not
    /// hide the widget from under the person choosing a new one.
    recording: bool,
    /// The last press on the recorder was no shortcut.
    refused: bool,
}

impl Shortcuts {
    pub fn new(on_press: impl Fn() + Send + 'static) -> Self {
        Self {
            registrar: GlobalShortcut::start(on_press).ok(),
            wanted: None,
            status: ShortcutStatus::None,
            told: ShortcutStatus::None,
            recording: false,
            refused: false,
        }
    }

    /// Holds `wanted`, the settings' combination, unless it is held already. True when how it
    /// stands is news to the event log: the recorder may have changed it before the settings did.
    pub fn apply(&mut self, wanted: Option<VirtualKeyShortcut>) -> bool {
        let held = wanted == self.wanted && matches!(self.status, ShortcutStatus::Active(_));
        if !held {
            self.wanted = wanted;
            if !self.recording {
                self.hold();
            }
        }
        let news = self.status != self.told;
        self.told = self.status;
        news
    }

    /// The event log's line about the combination, as Swift's `applyShortcut` writes it.
    pub fn log_line(&self) -> String {
        format!("Shortcut · {}", status_line(self.status))
    }

    fn hold(&mut self) {
        let Some(registrar) = &self.registrar else {
            self.status = ShortcutStatus::None;
            return;
        };
        registrar.unregister();
        self.status = match self.wanted {
            None => ShortcutStatus::None,
            Some(shortcut) => match registrar.register(system_shortcut(shortcut)) {
                RegistrationOutcome::Registered | RegistrationOutcome::AlreadyOurs => {
                    ShortcutStatus::Active(shortcut)
                }
                RegistrationOutcome::TakenByAnother => ShortcutStatus::TakenByAnother(shortcut),
                RegistrationOutcome::Refused(code) => ShortcutStatus::Refused(shortcut, code),
            },
        };
    }

    /// The combination that works now: what the menu may print.
    pub fn active(&self) -> Option<VirtualKeyShortcut> {
        match self.status {
            ShortcutStatus::Active(shortcut) if !self.recording => Some(shortcut),
            _ => None,
        }
    }

    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    pub const fn wanted(&self) -> Option<VirtualKeyShortcut> {
        self.wanted
    }

    /// The recorder starts listening and the combination is let go.
    pub fn start_recording(&mut self) {
        if self.recording {
            return;
        }
        self.recording = true;
        self.refused = false;
        if let Some(registrar) = &self.registrar {
            registrar.unregister();
        }
    }

    /// The recorder stops listening — the focus left it, or the page went — and the combination
    /// is held again.
    pub fn stop_recording(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        self.hold();
    }

    /// A press while the recorder listens: the key that went down, with the modifiers held as
    /// Windows handed over its message.
    pub fn record(&mut self, pressed: Option<Shortcut>) -> Press {
        let Some(pressed) = pressed.filter(|_| self.recording) else {
            return Press::Ignored;
        };
        let outcome = match pressed.virtual_key {
            key if is_modifier_key(key) => return Press::Ignored,
            ESCAPE => Press::Cancelled,
            BACKSPACE | DELETE => Press::Cleared,
            _ => app_shortcut(pressed).map_or(Press::Refused, Press::Taken),
        };
        self.refused = outcome == Press::Refused;
        match outcome {
            Press::Taken(shortcut) => self.wanted = Some(shortcut),
            Press::Cleared => self.wanted = None,
            _ => {}
        }
        if outcome != Press::Refused {
            self.recording = false;
            self.hold();
        }
        outcome
    }

    /// The press on the recorder is forgotten: Clear was pressed.
    pub fn clear_refusal(&mut self) {
        self.refused = false;
    }

    /// The note under the group: what a shortcut may be after a refused press, or how it stands.
    pub fn note(&self) -> String {
        if self.refused || self.recording {
            ACCEPTED_KEYS.to_owned()
        } else {
            status_line(self.status)
        }
    }

    /// What the recorder shows.
    pub fn recorder_text(&self) -> String {
        if self.recording {
            RECORDING_RECORDER.to_owned()
        } else {
            self.wanted
                .map_or_else(|| EMPTY_RECORDER.to_owned(), VirtualKeyShortcut::displayed)
        }
    }
}

fn system_shortcut(shortcut: VirtualKeyShortcut) -> Shortcut {
    let mut modifiers = Modifiers::NONE;
    for (on, modifier) in [
        (shortcut.modifiers.control, Modifiers::CONTROL),
        (shortcut.modifiers.alt, Modifiers::ALT),
        (shortcut.modifiers.shift, Modifiers::SHIFT),
    ] {
        if on {
            modifiers = modifiers.with(modifier);
        }
    }
    Shortcut {
        modifiers,
        virtual_key: u32::from(shortcut.virtual_key),
    }
}

/// A combination the keyboard says is down, as a shortcut the app may use: none with the Windows
/// key held.
fn app_shortcut(held: Shortcut) -> Option<VirtualKeyShortcut> {
    if held.modifiers.contains(Modifiers::WINDOWS) {
        return None;
    }
    let modifiers = agent_watch_core::virtual_key_shortcut::KeyModifiers {
        control: held.modifiers.contains(Modifiers::CONTROL),
        alt: held.modifiers.contains(Modifiers::ALT),
        shift: held.modifiers.contains(Modifiers::SHIFT),
    };
    VirtualKeyShortcut::new(modifiers, u16::try_from(held.virtual_key).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(modifiers: Modifiers, key: u32) -> Shortcut {
        Shortcut {
            modifiers,
            virtual_key: key,
        }
    }

    fn listening() -> Shortcuts {
        let mut shortcuts = Shortcuts {
            registrar: None,
            wanted: VirtualKeyShortcut::from_stored("ctrl+alt+W"),
            status: ShortcutStatus::None,
            told: ShortcutStatus::None,
            recording: false,
            refused: false,
        };
        shortcuts.start_recording();
        shortcuts
    }

    #[test]
    fn a_modifier_alone_is_waited_past_and_a_combination_ends_the_recording() {
        let mut shortcuts = listening();
        assert_eq!(shortcuts.recorder_text(), RECORDING_RECORDER);
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::CONTROL, 0x11))),
            Press::Ignored
        );
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::NONE, 0xA0))),
            Press::Ignored
        );
        assert!(shortcuts.is_recording());
        let control_shift = Modifiers::CONTROL.with(Modifiers::SHIFT);
        assert_eq!(
            shortcuts.record(Some(key(control_shift, u32::from(b'K')))),
            Press::Taken(VirtualKeyShortcut::from_stored("ctrl+shift+K").unwrap())
        );
        assert!(!shortcuts.is_recording());
        assert_eq!(shortcuts.recorder_text(), "Ctrl+Shift+K");
    }

    #[test]
    fn escape_cancels_backspace_clears_and_the_windows_key_or_a_bare_letter_is_refused() {
        let mut shortcuts = listening();
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::NONE, u32::from(b'W')))),
            Press::Refused
        );
        assert_eq!(shortcuts.note(), ACCEPTED_KEYS);
        assert!(shortcuts.is_recording());
        let windows = Modifiers::WINDOWS.with(Modifiers::CONTROL);
        assert_eq!(
            shortcuts.record(Some(key(windows, u32::from(b'W')))),
            Press::Refused
        );
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::CONTROL, 0xBC))),
            Press::Refused
        );
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::NONE, ESCAPE))),
            Press::Cancelled
        );
        assert!(!shortcuts.is_recording());
        assert_eq!(shortcuts.recorder_text(), "Ctrl+Alt+W");
        shortcuts.start_recording();
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::NONE, BACKSPACE))),
            Press::Cleared
        );
        assert_eq!(shortcuts.recorder_text(), EMPTY_RECORDER);
    }

    /// The recorder holds a new combination, or lets one go, before the settings file names it:
    /// the log still hears of each change once.
    #[test]
    fn the_log_hears_of_a_change_the_recorder_made() {
        let held = VirtualKeyShortcut::from_stored("ctrl+alt+W").unwrap();
        let mut shortcuts = listening();
        shortcuts.recording = false;
        shortcuts.status = ShortcutStatus::Active(held);
        assert!(shortcuts.apply(Some(held)), "the first it hears of it");
        assert!(!shortcuts.apply(Some(held)));
        shortcuts.start_recording();
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::NONE, BACKSPACE))),
            Press::Cleared
        );
        assert!(shortcuts.apply(None));
        assert!(!shortcuts.apply(None));
    }

    #[test]
    fn nothing_is_recorded_while_the_recorder_is_not_listening() {
        let mut shortcuts = listening();
        shortcuts.stop_recording();
        assert_eq!(
            shortcuts.record(Some(key(Modifiers::CONTROL, u32::from(b'K')))),
            Press::Ignored
        );
        assert_eq!(shortcuts.record(None), Press::Ignored);
        assert_eq!(shortcuts.recorder_text(), "Ctrl+Alt+W");
    }
}
