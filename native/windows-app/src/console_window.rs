//! Which window shows a process's console: the climb from an agent's process to its console's first
//! program, and from that program's window to the one on the screen
//! (`docs/session-focus-windows.md`). The rule reads a list of top-level windows and a question
//! about parents, so it is tested without a console; `console_window` asks the live system.
//!
//! It answers facts only. What a click raises, and whether it is one window or all of a host's,
//! the core decides (`session_reach`); this module raises nothing.

use std::collections::BTreeSet;

/// The class of the hidden window a console drawn by a terminal gives its first program. Its owner
/// is the terminal's window.
pub const PSEUDO_CONSOLE_CLASS: &str = "PseudoConsoleWindow";
/// The class of a classic console's window, which the system names the first program's.
pub const CLASSIC_CONSOLE_CLASS: &str = "ConsoleWindowClass";

/// The longest climb: far beyond any chain of shells, and an end to a loop of parent numbers.
const MAXIMUM_CLIMB: usize = 64;

/// A top-level window as the system lists it. Its title is never read: only what says whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopWindow {
    /// The window's handle as a number, which holds only while the window lives.
    pub handle: isize,
    /// The process the system names for the window (`GetWindowThreadProcessId`).
    pub process_id: u32,
    pub class: String,
    /// The window that owns this one (`GW_OWNER`), if any.
    pub owner: Option<isize>,
}

/// How the console is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleShape {
    /// A terminal draws it: the first program holds a `PseudoConsoleWindow`, and the window on the
    /// screen is its owner.
    Hosted,
    /// A classic console: the first program's own `ConsoleWindowClass` window is on the screen.
    Classic,
}

/// The window that shows a process's console, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleWindow {
    pub shape: ConsoleShape,
    /// The console's first program, where the climb stopped.
    pub console_process_id: u32,
    /// The window on the screen. A handle is a fact of the moment: whoever acts on it checks first
    /// that it is still `window_process_id`'s.
    pub window: isize,
    pub window_process_id: u32,
    pub window_class: String,
}

/// Climbs from `process_id`, the process itself first, to the first process the system names a
/// console window for, and answers with the window that shows that console. A process with a
/// console window ends the climb: its console is the one, even when the window on the screen
/// cannot be found, and then the answer is nothing rather than another console's window.
pub fn find_console_window(
    process_id: u32,
    windows: &[TopWindow],
    parent: impl Fn(u32) -> Option<u32>,
) -> Option<ConsoleWindow> {
    let mut visited = BTreeSet::new();
    let mut current = process_id;
    for _ in 0..MAXIMUM_CLIMB {
        if !visited.insert(current) {
            return None;
        }
        if let Some(console) = windows.iter().find(|window| {
            window.process_id == current
                && (window.class == PSEUDO_CONSOLE_CLASS || window.class == CLASSIC_CONSOLE_CLASS)
        }) {
            return shown(console, windows);
        }
        current = parent(current)?;
    }
    None
}

/// The window on the screen for a console window: a classic one itself, a pseudo one's owner. A
/// pseudo window is never the answer.
fn shown(console: &TopWindow, windows: &[TopWindow]) -> Option<ConsoleWindow> {
    let (shape, window) = if console.class == CLASSIC_CONSOLE_CLASS {
        (ConsoleShape::Classic, console)
    } else {
        let owner = console.owner?;
        let window = windows
            .iter()
            .find(|window| window.handle == owner && window.class != PSEUDO_CONSOLE_CLASS)?;
        (ConsoleShape::Hosted, window)
    };
    Some(ConsoleWindow {
        shape,
        console_process_id: console.process_id,
        window: window.handle,
        window_process_id: window.process_id,
        window_class: window.class.clone(),
    })
}

/// The window that shows the console of the live process `process_id`, or `None` when it has no
/// console, the system will not say, or the window on the screen cannot be found.
#[cfg(windows)]
pub fn console_window(process_id: u32) -> Option<ConsoleWindow> {
    let windows = crate::system::top_windows();
    find_console_window(process_id, &windows, |child| {
        let found = agent_watch_lookup::parent(i32::try_from(child).ok()?)?;
        u32::try_from(found).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: &str = "CASCADIA_HOSTING_WINDOW_CLASS";

    fn window(handle: isize, process_id: u32, class: &str, owner: Option<isize>) -> TopWindow {
        TopWindow {
            handle,
            process_id,
            class: class.to_owned(),
            owner,
        }
    }

    /// Parents as pairs of child and parent.
    fn parents(pairs: &[(u32, u32)]) -> impl Fn(u32) -> Option<u32> {
        let pairs = pairs.to_vec();
        move |child| {
            pairs
                .iter()
                .find(|(of, _)| *of == child)
                .map(|(_, parent)| *parent)
        }
    }

    /// A tab opened in Windows Terminal: the agent runs under the shell, the shell under the
    /// terminal, and the shell's pseudo window is owned by the terminal's window.
    #[test]
    fn a_terminal_tab_answers_the_terminals_window() {
        let windows = [
            window(10, 200, TERMINAL, None),
            window(11, 300, PSEUDO_CONSOLE_CLASS, Some(10)),
            window(12, 999, "Chrome_WidgetWin_1", None),
        ];
        let found = find_console_window(400, &windows, parents(&[(400, 300), (300, 200)]));
        assert_eq!(
            found,
            Some(ConsoleWindow {
                shape: ConsoleShape::Hosted,
                console_process_id: 300,
                window: 10,
                window_process_id: 200,
                window_class: TERMINAL.to_owned(),
            })
        );
    }

    /// A console handed over to the terminal: the terminal is not among the shell's ancestors,
    /// and only the pseudo window's owner leads to it.
    #[test]
    fn a_handed_over_console_is_found_through_the_owner_alone() {
        let windows = [
            window(10, 700, TERMINAL, None),
            window(11, 300, PSEUDO_CONSOLE_CLASS, Some(10)),
        ];
        let found = find_console_window(400, &windows, parents(&[(400, 300), (300, 50)]))
            .expect("a window");
        assert_eq!((found.window, found.window_process_id), (10, 700));
        assert_eq!(found.shape, ConsoleShape::Hosted);
    }

    /// A classic console: its window names the shell and has no owner, and it is the answer.
    #[test]
    fn a_classic_console_answers_its_own_window() {
        let windows = [window(20, 300, CLASSIC_CONSOLE_CLASS, None)];
        let found = find_console_window(400, &windows, parents(&[(400, 300)])).expect("a window");
        assert_eq!(found.shape, ConsoleShape::Classic);
        assert_eq!((found.window, found.window_process_id), (20, 300));
        assert_eq!(found.console_process_id, 300);
    }

    /// A `cmd` started inside another gets no window of its own: the climb passes it.
    #[test]
    fn a_nested_shell_passes_the_climb_to_the_outer_one() {
        let windows = [window(20, 300, CLASSIC_CONSOLE_CLASS, None)];
        let found = find_console_window(500, &windows, parents(&[(500, 400), (400, 300)]))
            .expect("a window");
        assert_eq!(found.console_process_id, 300);
    }

    /// The agent may itself be the console's first program.
    #[test]
    fn the_process_itself_is_asked_first() {
        let windows = [
            window(10, 200, TERMINAL, None),
            window(11, 400, PSEUDO_CONSOLE_CLASS, Some(10)),
            window(21, 300, CLASSIC_CONSOLE_CLASS, None),
        ];
        let found = find_console_window(400, &windows, parents(&[(400, 300)])).expect("a window");
        assert_eq!((found.console_process_id, found.window), (400, 10));
    }

    /// A pseudo window whose owner is missing ends the climb with nothing, not with an outer
    /// console's window and never with the pseudo window.
    #[test]
    fn a_pseudo_window_without_its_owner_answers_nothing() {
        let outer = window(20, 100, CLASSIC_CONSOLE_CLASS, None);
        let no_owner = [window(11, 300, PSEUDO_CONSOLE_CLASS, None), outer.clone()];
        let parents_up = || parents(&[(400, 300), (300, 100)]);
        assert_eq!(find_console_window(400, &no_owner, parents_up()), None);
        let owner_gone = [window(11, 300, PSEUDO_CONSOLE_CLASS, Some(10)), outer];
        assert_eq!(find_console_window(400, &owner_gone, parents_up()), None);
        let owner_pseudo = [
            window(10, 200, PSEUDO_CONSOLE_CLASS, None),
            window(11, 300, PSEUDO_CONSOLE_CLASS, Some(10)),
        ];
        assert_eq!(find_console_window(400, &owner_pseudo, parents_up()), None);
    }

    /// The owner's class is carried, not judged: what to make of it is the caller's.
    #[test]
    fn the_owners_class_is_carried_as_it_is() {
        let windows = [
            window(10, 200, "SomeOtherHost", None),
            window(11, 300, PSEUDO_CONSOLE_CLASS, Some(10)),
        ];
        let found = find_console_window(300, &windows, parents(&[])).expect("a window");
        assert_eq!(found.window_class, "SomeOtherHost");
    }

    /// No parent answer, as for a parent whose number went to a younger process, ends the climb.
    #[test]
    fn a_missing_parent_ends_the_climb_with_nothing() {
        let windows = [window(20, 100, CLASSIC_CONSOLE_CLASS, None)];
        assert_eq!(
            find_console_window(400, &windows, parents(&[(400, 300)])),
            None
        );
        assert_eq!(find_console_window(400, &[], parents(&[(400, 300)])), None);
    }

    /// A loop of parent numbers ends, and so does a chain longer than any real one.
    #[test]
    fn a_loop_or_an_endless_chain_ends_the_climb() {
        let windows = [window(20, 1, CLASSIC_CONSOLE_CLASS, None)];
        let looped = parents(&[(400, 300), (300, 400)]);
        assert_eq!(find_console_window(400, &windows, looped), None);
        let endless = |child: u32| Some(child + 4);
        assert_eq!(find_console_window(400, &windows, endless), None);
    }
}
