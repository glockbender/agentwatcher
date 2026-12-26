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
use agent_watch_core::agent_install::CODEX_HOOKS_FILE;
use agent_watch_core::codex_trust::{
    self as trust_rules, CONFIRM, ListedHook, Looked, OwnHook, Purpose, QUESTION, TrustOffer,
    TrustProblem, question_text, reporting_hooks, windows_git_hook,
};
use agent_watch_core::git_rules::CANCEL;
use agent_watch_core::widget_settings::agent_program;
use agent_watch_windows::agent_install::command_form;
use agent_watch_windows::agent_programs::{self, Places};
use agent_watch_windows::codex_trust::Question;
use slint::ComponentHandle;

use crate::ui::{AppWindow, CodexTrust};
use crate::{APP, log_event};

/// A question on the screen: what Codex was asked about, and the hooks shown.
struct Shown {
    question: Question,
    /// What Codex listed hooks of ours for, those it trusts already included.
    listed: BTreeSet<Purpose>,
    hooks: Vec<ListedHook>,
    text: String,
}

#[derive(Default)]
struct State {
    /// The folder Codex is being asked about now; one at a time.
    asking: Option<PathBuf>,
    /// What Codex answered for in this run, by folder and by what the hooks are for: one row
    /// speaks of the reporting hooks, another of Git protection's, and Codex may list only one of
    /// them. Kept nowhere: once an event arrives the row says so by itself, and before that asking
    /// again costs a press.
    trusted: BTreeSet<(PathBuf, Purpose)>,
    problem: Option<(PathBuf, String)>,
    shown: Option<Shown>,
    /// How often hooks were written or taken out: an answer Codex gave before that is not about
    /// what stands there now.
    changes: u64,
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

/// The Codex to ask: the one a person chose, as the settings hold it, or the first there is.
pub fn codex_program(home: Option<&Path>, chosen: Option<&str>) -> Option<PathBuf> {
    agent_programs::find(
        AgentSource::Codex,
        &Places::of_this_account(home.map(Path::to_owned)),
        chosen,
    )
}

/// What the row of `folder` that speaks of the hooks for `purpose` offers.
pub fn offer(folder: &Path, purpose: Purpose, has_program: bool) -> TrustOffer {
    with_state(|state| {
        if state.trusted.contains(&(folder.to_owned(), purpose)) {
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

/// The person left for a page with the press, or closed the window: a question still open and an
/// earlier failure are forgotten. A turn to the other tab is not leaving: Codex may answer
/// meanwhile, and the answer waits for the way back.
pub fn left() {
    with_state(|state| {
        state.problem = None;
        state.shown = None;
    });
    draw_question();
}

/// The hooks in `folder` were written again or taken out, so what Codex said of them is over.
pub fn hooks_changed(folder: &Path) {
    with_state(|state| {
        state.trusted.retain(|(trusted, _)| trusted != folder);
        state.problem = None;
        state.changes += 1;
    });
}

/// The press in the row of `folder` that speaks of the hooks for `purpose`: Codex is asked which
/// of our hooks it has there.
pub fn pressed(folder: PathBuf, purpose: Purpose) {
    if with_state(|state| state.asking.is_some()) {
        return;
    }
    let asked = APP.with(|app| {
        let app = app.borrow();
        let app = app.as_ref()?;
        Some((
            app.tooling.home()?.to_owned(),
            app.tooling.sender_path(),
            agent_program(app.settings.values(), AgentSource::Codex).map(str::to_owned),
        ))
    });
    let Some((home, sender, chosen)) = asked else {
        return;
    };
    let executor = crate::git_protection::executor();
    let Some(program) = codex_program(Some(&home), chosen.as_deref()) else {
        failed(folder, &TrustProblem::NoProgram);
        redraw();
        return;
    };
    let question = Question::new(program, home, folder.clone(), own_hooks(&sender, &executor));
    let changes = with_state(|state| {
        state.problem = None;
        state.asking = Some(folder);
        state.changes
    });
    redraw();
    std::thread::spawn(move || {
        let listed = question.look();
        let _ = slint::invoke_from_event_loop(move || {
            if answered(changes) {
                looked(question, purpose, listed, &sender, &executor);
            }
            redraw();
        });
    });
}

/// Codex answered. Whether the answer is still about the hooks that stand there, given how many
/// changes there had been when it was asked.
fn answered(changes: u64) -> bool {
    with_state(|state| {
        state.asking = None;
        state.changes == changes
    })
}

/// The purposes Codex answered for, now that it trusts all it listed in `folder`.
fn trusted(folder: &Path, listed: BTreeSet<Purpose>) {
    with_state(|state| {
        let answered = listed
            .into_iter()
            .map(|purpose| (folder.to_owned(), purpose));
        state.trusted.extend(answered);
    });
}

fn looked(
    question: Question,
    purpose: Purpose,
    listed: Result<Vec<ListedHook>, TrustProblem>,
    sender: &str,
    executor: &str,
) {
    let hooks = match listed {
        Ok(hooks) => hooks,
        Err(problem) => return failed(question.folder, &problem),
    };
    let listed = hooks.iter().map(|hook| hook.purpose).collect();
    match trust_rules::looked(&hooks, purpose) {
        Looked::Failed(problem) => failed(question.folder, &problem),
        Looked::Trusted => {
            log_event(&format!(
                "Codex already trusts Agent Watch's hooks in {}",
                question.folder.display()
            ));
            trusted(&question.folder, listed);
        }
        Looked::Ask(waiting) => {
            let file = question.folder.join(CODEX_HOOKS_FILE);
            let text = question_text(&waiting, sender, executor, &file.to_string_lossy());
            with_state(|state| {
                state.shown = Some(Shown {
                    question,
                    listed,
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
        draw_question();
        return;
    };
    let changes = with_state(|state| {
        state.asking = Some(shown.question.folder.clone());
        state.changes
    });
    redraw();
    std::thread::spawn(move || {
        let outcome = shown.question.trust(&shown.hooks);
        let _ = slint::invoke_from_event_loop(move || {
            let is_current = answered(changes);
            let folder = shown.question.folder;
            match outcome {
                Ok(()) => {
                    log_event(&format!(
                        "Codex trusts {} of Agent Watch's hooks in {}",
                        shown.hooks.len(),
                        folder.display()
                    ));
                    if is_current {
                        trusted(&folder, shown.listed);
                    }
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
    draw_question();
}

/// The question over the window, or its absence.
fn draw_question() {
    APP.with(|app| {
        let app = app.borrow();
        let window = app.as_ref().and_then(|app| app.window.as_ref());
        with_state(|state| {
            // With the window closed nobody is there to answer.
            if window.is_none_or(|window| !window.window().is_visible()) {
                state.shown = None;
            }
            let Some(window) = window else {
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

pub fn wire(window: &AppWindow) {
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
        let of = |folder: &Path| offer(folder, Purpose::Reporting, true);
        assert_eq!(of(one), TrustOffer::Ask);
        assert_eq!(
            offer(one, Purpose::Reporting, false),
            TrustOffer::Unavailable
        );
        with_state(|state| state.asking = Some(one.to_owned()));
        assert_eq!(of(other), TrustOffer::Asking);
        with_state(|state| state.asking = None);
        trusted(one, BTreeSet::from([Purpose::Reporting]));
        assert_eq!(of(one), TrustOffer::Trusted);
        assert_eq!(of(other), TrustOffer::Ask);
        assert_eq!(
            offer(one, Purpose::GitProtection, true),
            TrustOffer::Ask,
            "nobody asked about Git protection's hook"
        );
        hooks_changed(one);
        assert_eq!(of(one), TrustOffer::Ask);
    }

    /// The reporting hooks there are another copy's, and Git protection's is ours.
    #[test]
    fn a_row_whose_own_hooks_codex_does_not_list_is_not_told_they_are_trusted() {
        let folder = PathBuf::from(r"C:\another-copy");
        let question = Question::new(
            PathBuf::from("codex.exe"),
            PathBuf::from(r"C:\home"),
            folder.clone(),
            own_hooks("s", "e"),
        );
        let git = |is_trusted| ListedHook {
            key: "k".to_owned(),
            hash: "h".to_owned(),
            event: "PreToolUse",
            command: "e".to_owned(),
            purpose: Purpose::GitProtection,
            is_trusted,
            is_enabled: true,
        };
        for is_trusted in [false, true] {
            let hooks = Ok(vec![git(is_trusted)]);
            looked(question.clone(), Purpose::Reporting, hooks, "s", "e");
            assert!(with_state(|state| state.shown.is_none()), "no question");
            assert!(problem().is_some_and(|(at, _)| at == folder));
            assert_eq!(offer(&folder, Purpose::Reporting, true), TrustOffer::Ask);
        }
        let hooks = Ok(vec![git(true)]);
        looked(question, Purpose::GitProtection, hooks, "s", "e");
        assert_eq!(
            offer(&folder, Purpose::GitProtection, true),
            TrustOffer::Trusted
        );
        assert_eq!(offer(&folder, Purpose::Reporting, true), TrustOffer::Ask);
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
            purpose: Purpose::Reporting,
            is_trusted: true,
            is_enabled: true,
        };
        let look = |hook: &ListedHook| {
            let hooks = Ok(vec![hook.clone()]);
            looked(question.clone(), Purpose::Reporting, hooks, "s", "e");
        };
        let offered = || offer(&folder, Purpose::Reporting, true);
        look(&hook);
        assert!(with_state(|state| state.shown.is_none()));
        assert_eq!(offered(), TrustOffer::Trusted);

        // Turned off by the person: it will not run, whatever Codex thinks of its hash.
        hook.is_enabled = false;
        hooks_changed(&folder);
        look(&hook);
        assert_eq!(offered(), TrustOffer::Ask);
        assert!(problem().is_some_and(|(_, text)| text.contains("turned off")));

        hook.is_enabled = true;
        hook.is_trusted = false;
        hooks_changed(&folder);
        look(&hook);
        assert!(with_state(|state| state.shown.is_some()));
    }

    #[test]
    fn an_answer_from_before_the_hooks_were_rewritten_does_not_count() {
        let asked = with_state(|state| state.changes);
        assert!(answered(asked));
        hooks_changed(Path::new(r"C:\rewritten"));
        assert!(!answered(asked));
    }
}
