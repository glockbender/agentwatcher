//! A key combination the system hands to the app wherever the focus is, through
//! `RegisterHotKey`: the twin of `GlobalShortcutRegistrar` in Swift. Windows ties a registration
//! to the thread that made it and posts the press to that thread's queue as `WM_HOTKEY`, so the
//! registrar runs a thread of its own that holds the registration and waits for messages. Which
//! keys a shortcut may use, and how the settings file spells one, is not decided here.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, GetLastError};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
};

/// The one registration a registrar holds.
const SHORTCUT_ID: i32 = 1;
/// The same number as `WM_HOTKEY` carries it.
const SHORTCUT_PARAMETER: usize = 1;
/// Tells the registrar's thread a command is waiting.
const COMMAND: u32 = WM_APP + 1;
/// How long a caller waits for the thread's answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);

/// The keys held with the one pressed, a set of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers(u32);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CONTROL: Self = Self(MOD_CONTROL);
    pub const ALT: Self = Self(MOD_ALT);
    pub const SHIFT: Self = Self(MOD_SHIFT);
    pub const WINDOWS: Self = Self(MOD_WIN);

    /// This set with `other` added.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn mask(self) -> u32 {
        self.0
    }
}

/// A combination: modifiers and a virtual-key code, which names a key's meaning rather than a
/// place on the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub modifiers: Modifiers,
    pub virtual_key: u32,
}

/// The modifiers down as the key message the calling thread is handling saw them: for a window
/// procedure that keeps a key press for later, since the keyboard's state moves on with the queue.
pub fn held_modifiers() -> Modifiers {
    // SAFETY: no pointer is passed; the high bit of the answer says the key is down.
    let down = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
    let mut modifiers = Modifiers::NONE;
    for (key, modifier) in [
        (VK_CONTROL, Modifiers::CONTROL),
        (VK_MENU, Modifiers::ALT),
        (VK_SHIFT, Modifiers::SHIFT),
        (VK_LWIN, Modifiers::WINDOWS),
        (VK_RWIN, Modifiers::WINDOWS),
    ] {
        if down(key) {
            modifiers = modifiers.with(modifier);
        }
    }
    modifiers
}

/// What the system said about a combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationOutcome {
    Registered,
    /// This registrar already holds a combination: it is taken down first.
    AlreadyOurs,
    /// `ERROR_HOTKEY_ALREADY_REGISTERED`: another program, or another registrar here, holds it.
    /// Unlike macOS, Windows refuses a combination another process holds (measured on Windows
    /// 10.0.22621).
    TakenByAnother,
    /// Any other refusal, with the system's error code; or the registrar's thread is gone.
    Refused(u32),
}

enum Command {
    Register(Shortcut, mpsc::Sender<RegistrationOutcome>),
    Unregister(mpsc::Sender<()>),
}

/// Holds at most one combination and calls `on_press` on its own thread at each press. Dropping
/// it takes the combination down and ends the thread.
pub struct GlobalShortcut {
    thread_id: u32,
    commands: mpsc::Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl GlobalShortcut {
    /// Starts the registrar's thread. `on_press` must not take long: presses wait behind it.
    ///
    /// # Errors
    ///
    /// The thread could not start or did not answer.
    pub fn start(on_press: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (commands, received) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("global shortcut".into())
            .spawn(move || serve(&received, &ready, &on_press))?;
        let thread_id = started
            .recv_timeout(ANSWER_LIMIT)
            .map_err(|_| std::io::Error::other("The shortcut thread did not start."))?;
        Ok(Self {
            thread_id,
            commands,
            thread: Some(thread),
        })
    }

    /// Puts the combination into the system's table.
    pub fn register(&self, shortcut: Shortcut) -> RegistrationOutcome {
        let (answer, answered) = mpsc::channel();
        if !self.send(Command::Register(shortcut, answer)) {
            return RegistrationOutcome::Refused(0);
        }
        answered
            .recv_timeout(ANSWER_LIMIT)
            .unwrap_or(RegistrationOutcome::Refused(0))
    }

    /// Takes the combination out of the system's table, if one is held.
    pub fn unregister(&self) {
        let (answer, answered) = mpsc::channel();
        if self.send(Command::Unregister(answer)) {
            let _ = answered.recv_timeout(ANSWER_LIMIT);
        }
    }

    fn send(&self, command: Command) -> bool {
        // SAFETY: no pointer is passed; a thread that has ended refuses the message.
        self.commands.send(command).is_ok()
            && unsafe { PostThreadMessageW(self.thread_id, COMMAND, 0, 0) } != 0
    }
}

impl Drop for GlobalShortcut {
    fn drop(&mut self) {
        // SAFETY: no pointer is passed; the thread takes its combination down as it ends.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0;
        if let Some(thread) = self.thread.take().filter(|_| posted) {
            let _ = thread.join();
        }
    }
}

/// The registrar's thread: it holds the registration, answers commands and reports presses
/// until it is told to quit.
fn serve(
    commands: &mpsc::Receiver<Command>,
    ready: &mpsc::Sender<u32>,
    on_press: &(impl Fn() + Send),
) {
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // A thread has a message queue only once it asks for a message; this makes it before anyone
    // can post to it.
    // SAFETY: `message` is a live `MSG`; no window is named.
    unsafe { PeekMessageW(&raw mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    // SAFETY: no preconditions.
    if ready.send(unsafe { GetCurrentThreadId() }).is_err() {
        return;
    }
    let mut held = false;
    loop {
        // SAFETY: `message` is a live `MSG`; no window is named, so every message of this thread
        // comes. The answer is 0 for `WM_QUIT` and -1 for an error.
        let got = unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) };
        if got == 0 || got == -1 {
            break;
        }
        match message.message {
            WM_HOTKEY if message.wParam == SHORTCUT_PARAMETER => {
                // A panic in the caller's code must not end the thread that holds the shortcut.
                let _ = catch_unwind(AssertUnwindSafe(on_press));
            }
            COMMAND => {
                while let Ok(command) = commands.try_recv() {
                    held = obey(command, held);
                }
            }
            _ => {}
        }
    }
    if held {
        // SAFETY: no pointer is passed; the registration belongs to this thread.
        unsafe { UnregisterHotKey(std::ptr::null_mut(), SHORTCUT_ID) };
    }
}

/// Carries out one command and answers whether a combination is held after it.
fn obey(command: Command, held: bool) -> bool {
    match command {
        Command::Register(shortcut, answer) => {
            let (outcome, now_held) = if held {
                (RegistrationOutcome::AlreadyOurs, true)
            } else {
                let modifiers = shortcut.modifiers.mask() | MOD_NOREPEAT;
                // SAFETY: no pointer is passed; without a window the press is posted to this
                // thread, which runs the message loop.
                let registered = unsafe {
                    RegisterHotKey(
                        std::ptr::null_mut(),
                        SHORTCUT_ID,
                        modifiers,
                        shortcut.virtual_key,
                    )
                } != 0;
                if registered {
                    (RegistrationOutcome::Registered, true)
                } else {
                    // SAFETY: no preconditions; read right after the call that failed.
                    let error = unsafe { GetLastError() };
                    let outcome = if error == ERROR_HOTKEY_ALREADY_REGISTERED {
                        RegistrationOutcome::TakenByAnother
                    } else {
                        RegistrationOutcome::Refused(error)
                    };
                    (outcome, false)
                }
            };
            let _ = answer.send(outcome);
            now_held
        }
        Command::Unregister(answer) => {
            if held {
                // SAFETY: no pointer is passed; the registration belongs to this thread.
                unsafe { UnregisterHotKey(std::ptr::null_mut(), SHORTCUT_ID) };
            }
            let _ = answer.send(());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A press reaches `on_press` as the system delivers it: `WM_HOTKEY` with the registration's
    /// number in the thread's queue. A press of another number does not. Posting the message
    /// stands in for a key: synthetic keys would reach whatever window has the focus.
    #[test]
    fn a_press_of_our_number_reaches_the_caller_and_another_does_not() {
        let (press, presses) = mpsc::channel();
        let shortcut = GlobalShortcut::start(move || {
            let _ = press.send(());
        })
        .unwrap();
        // SAFETY: no pointer is passed.
        let posted = unsafe { PostThreadMessageW(shortcut.thread_id, WM_HOTKEY, 2, 0) };
        assert_ne!(posted, 0);
        // SAFETY: as above.
        let posted =
            unsafe { PostThreadMessageW(shortcut.thread_id, WM_HOTKEY, SHORTCUT_PARAMETER, 0) };
        assert_ne!(posted, 0);
        presses.recv_timeout(ANSWER_LIMIT).unwrap();
        assert!(presses.recv_timeout(Duration::from_millis(200)).is_err());
    }

    /// A panic in the caller's code leaves the thread answering.
    #[test]
    fn a_panic_on_press_does_not_end_the_thread() {
        let shortcut = GlobalShortcut::start(|| panic!("the caller's code")).unwrap();
        // SAFETY: no pointer is passed.
        let posted =
            unsafe { PostThreadMessageW(shortcut.thread_id, WM_HOTKEY, SHORTCUT_PARAMETER, 0) };
        assert_ne!(posted, 0);
        let (answer, answered) = mpsc::channel();
        assert!(shortcut.send(Command::Unregister(answer)));
        answered.recv_timeout(ANSWER_LIMIT).unwrap();
    }
}
