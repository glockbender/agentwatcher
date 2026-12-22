//! `Trust in Codex…` on the Tooling and Git Protection pages (ADR-0067): Codex lists Agent
//! Watch's hooks in one of its folders, the person sees them in a question over the window, and
//! after a yes Codex is asked to trust exactly those.
//!
//! What is asked and which hooks are ours is the core's (`codex_trust`), the program's run is
//! `agent_watch_windows::codex_trust`'s. Here is what stands between the two answers: the folder
//! being asked about, the question and what the rows say after it. Codex is started only by a
//! press, never by opening a page: it writes databases into the folder it is started with. Each
//! run is on a thread of its own.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use agent_watch_core::AgentSource;
use agent_watch_core::codex_trust::{
    CONFIRM, ListedHook, OwnHook, QUESTION, TrustOffer, TrustProblem, question_text,
    reporting_hooks, waiting_for_trust, windows_git_hook,
};
use agent_watch_core::git_rules::CANCEL;
use agent_watch_windows::agent_install::command_form;
use agent_watch_windows::agent_programs::{self, Places};
use agent_watch_windows::codex_trust::Question;
use slint::ComponentHandle;

use crate::ui::{CodexTrust, SettingsWindow};
use crate::{APP, log_event};

/// A question on the screen: what Codex was asked about, and the hooks shown.
struct Shown {
    question: Question,
    hooks: Vec<ListedHook>,
    text: String,
}

#[derive(Default)]
struct State {
    /// The folder Codex is being asked about now; one at a time.
    asking: Option<PathBuf>,
    /// Folders Codex answered for in this run. Kept nowhere: once an event arrives the row says
    /// so by itself, and before that asking again costs a press.
    trusted: BTreeSet<PathBuf>,
    problem: Option<(PathBuf, String)>,
    shown: Option<Shown>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with_state<T>(change: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| change(&mut state.borrow_mut()))
}

/// Every hook this copy of the app writes for Codex.
fn own_hooks(sender: &str, executor: &str) -> Vec<OwnHook> {
    let mut own = reporting_hooks(sender, command_form(AgentSource::Codex));
    own.push(windows_git_hook(executor));
    own
}

/// Whether the person has a Codex that can be asked.
pub fn codex_program(home: Option<&Path>) -> Option<PathBuf> {
    agent_programs::find(
        AgentSource::Codex,
        &Places::of_this_account(home.map(Path::to_owned)),
    )
}

/// What the row of `folder` offers.
pub fn offer(folder: &Path, has_program: bool) -> TrustOffer {
    with_state(|state| {
        if state.trusted.contains(folder) {
            TrustOffer::Trusted
        } else if !has_program {
            TrustOffer::Unavailable
        } else if state.asking.is_some() {
            TrustOffer::Asking
        } else {
            TrustOffer::Ask
        }
    })
}

/// What went wrong the last time, with the folder it was about.
pub fn problem() -> Option<(PathBuf, String)> {
    with_state(|state| state.problem.clone())
}

/// A page with the press came on screen: an earlier visit's failure is forgotten.
pub fn page_opened() {
    with_state(|state| {
        state.problem = None;
        state.shown = None;
    });
}

/// The hooks in `folder` were written again or taken out, so what Codex said of them is over.
pub fn hooks_changed(folder: &Path) {
    with_state(|state| {
        state.trusted.remove(folder);
        state.problem = None;
    });
}

/// The press: Codex is asked which of our hooks it has in `folder`.
pub fn pressed(folder: PathBuf) {
    if with_state(|state| state.asking.is_some()) {
        return;
    }
    let asked = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        Some((app.tooling.home()?.to_owned(), app.tooling.sender_path()))
    });
    let Some((home, sender)) = asked else {
        return;
    };
    let executor = crate::git_protection::executor();
    let Some(program) = codex_program(Some(&home)) else {
        failed(folder, &TrustProblem::NoProgram);
        redraw();
        return;
    };
    let question = Question::new(program, home, folder.clone(), own_hooks(&sender, &executor));
    with_state(|state| {
        state.problem = None;
        state.asking = Some(folder);
    });
    redraw();
    std::thread::spawn(move || {
        let listed = question.look();
        let _ = slint::invoke_from_event_loop(move || {
            looked(question, listed, &sender, &executor);
            redraw();
        });
    });
}

fn looked(
    question: Question,
    listed: Result<Vec<ListedHook>, TrustProblem>,
    sender: &str,
    executor: &str,
) {
    with_state(|state| state.asking = None);
    match listed {
        Err(problem) => failed(question.folder, &problem),
        Ok(hooks) => {
            let waiting = waiting_for_trust(&hooks);
            if waiting.is_empty() {
                log_event(&format!(
                    "Codex already trusts Agent Watch's hooks in {}",
                    question.folder.display()
                ));
                with_state(|state| state.trusted.insert(question.folder));
                return;
            }
            let file = question.folder.join("hooks.json");
            let text = question_text(&waiting, sender, executor, &file.to_string_lossy());
            with_state(|state| {
                state.shown = Some(Shown {
                    question,
                    hooks: waiting,
                    text,
                });
            });
        }
    }
}

/// The yes: Codex is asked to trust the hooks that were shown.
fn confirmed() {
    let Some(shown) = with_state(|state| state.shown.take()) else {
        return;
    };
    with_state(|state| state.asking = Some(shown.question.folder.clone()));
    redraw();
    std::thread::spawn(move || {
        let outcome = shown.question.trust(&shown.hooks);
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|state| state.asking = None);
            let folder = shown.question.folder;
            match outcome {
                Ok(()) => {
                    log_event(&format!(
                        "Codex trusts {} of Agent Watch's hooks in {}",
                        shown.hooks.len(),
                        folder.display()
                    ));
                    with_state(|state| state.trusted.insert(folder));
                }
                Err(problem) => failed(folder, &problem),
            }
            redraw();
        });
    });
}

fn failed(folder: PathBuf, problem: &TrustProblem) {
    let text = problem.text();
    log_event(&format!(
        "Trusting hooks in {} failed: {text}",
        folder.display()
    ));
    with_state(|state| state.problem = Some((folder, text)));
}

/// Both pages and the question, drawn from the state.
fn redraw() {
    crate::tooling_page::with_tooling(|_, _| {});
    crate::git_protection::with_page(|_| {});
    APP.with(|app| {
        let app = app.borrow();
        let window = app.as_ref().and_then(|app| app.settings_window.as_ref());
        with_state(|state| {
            let Some(window) = window else {
                // Nobody is there to answer.
                state.shown = None;
                return;
            };
            let page = window.global::<CodexTrust>();
            page.set_asking(state.shown.is_some());
            if let Some(shown) = &state.shown {
                page.set_title(QUESTION.into());
                page.set_message(shown.text.as_str().into());
                page.set_confirm_text(CONFIRM.into());
                page.set_cancel_text(CANCEL.into());
            }
        });
    });
}

pub fn wire(window: &SettingsWindow) {
    let page = window.global::<CodexTrust>();
    page.on_confirmed(confirmed);
    page.on_cancelled(|| {
        with_state(|state| state.shown = None);
        redraw();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One folder is asked about at a time, a changed hook makes the answer old, and without a
    /// program there is nothing to press.
    #[test]
    fn a_row_offers_what_the_state_allows() {
        let (one, other) = (Path::new(r"C:\one"), Path::new(r"C:\other"));
        assert_eq!(offer(one, true), TrustOffer::Ask);
        assert_eq!(offer(one, false), TrustOffer::Unavailable);
        with_state(|state| state.asking = Some(one.to_owned()));
        assert_eq!(offer(other, true), TrustOffer::Asking);
        with_state(|state| {
            state.asking = None;
            state.trusted.insert(one.to_owned());
        });
        assert_eq!(offer(one, true), TrustOffer::Trusted);
        assert_eq!(offer(other, true), TrustOffer::Ask);
        hooks_changed(one);
        assert_eq!(offer(one, true), TrustOffer::Ask);
    }

    #[test]
    fn a_listing_with_nothing_left_to_trust_asks_no_question() {
        let folder = PathBuf::from(r"C:\nothing-left");
        let question = Question::new(
            PathBuf::from("codex.exe"),
            PathBuf::from(r"C:\home"),
            folder.clone(),
            own_hooks("s", "e"),
        );
        let mut hook = ListedHook {
            key: "k".to_owned(),
            hash: "h".to_owned(),
            event: "Stop",
            command: "s".to_owned(),
            purpose: agent_watch_core::codex_trust::Purpose::Reporting,
            is_trusted: true,
            is_enabled: true,
        };
        looked(question.clone(), Ok(vec![hook.clone()]), "s", "e");
        assert!(with_state(|state| state.shown.is_none()));
        assert_eq!(offer(&folder, true), TrustOffer::Trusted);

        hook.is_trusted = false;
        hooks_changed(&folder);
        looked(question, Ok(vec![hook]), "s", "e");
        assert!(with_state(|state| state.shown.is_some()));
    }
}
