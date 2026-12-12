//! A click over the bridge (`click`, `menuClick`).
//!
//! `session_reach::click` asks the app about processes and asks it to act — mark the row, bring
//! the host forward — as it goes, and a question over the bridge is answered once. So the app
//! sends the steps it has taken so far, and the rule runs again from the start, answered from
//! them, until it needs a step the app has not taken: that step goes back as the answer, and
//! the pass is thrown away. Once every step it needs is there, the click and the lines for the
//! log go back (ADR-0050). The rule itself is the one the Windows shell runs, unchanged.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine_bridge::moment;
use crate::memory_files::SessionRecord;
use crate::session::SessionSnapshot;
use crate::session_reach::{
    self, AgentEnding, AgentProcessFacts, ClickHost, FocusOutcome, SessionClick, TabFocusAttempt,
    TerminalState,
};
use crate::time::Moment;

/// One step the app took: a question it answered, or something it did and how that went.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Step {
    #[serde(rename_all = "camelCase")]
    StartedAt {
        #[serde(rename = "processID")]
        process_id: i32,
        at: Option<f64>,
    },
    #[serde(rename_all = "camelCase")]
    TerminalState {
        #[serde(rename = "processID")]
        process_id: i32,
        state: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    TerminalDevicePath {
        #[serde(rename = "processID")]
        process_id: i32,
        path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    TerminalProcessChain {
        #[serde(rename = "processID")]
        process_id: i32,
        chain: Vec<i32>,
    },
    MarkTerminalClosed {
        session: Option<Value>,
    },
    FocusHost {
        raised: bool,
        tab: Tab,
    },
    TabIsGoneWithTerminalKept {
        gone: bool,
    },
}

/// `TabFocusAttempt`, with its words.
#[derive(Deserialize)]
pub(crate) struct Tab {
    kind: String,
    #[serde(default)]
    words: Option<String>,
}

impl Tab {
    fn attempt(self) -> Option<TabFocusAttempt> {
        Some(match (self.kind.as_str(), self.words) {
            ("asked", _) => TabFocusAttempt::Asked,
            ("unaddressable", _) => TabFocusAttempt::Unaddressable,
            ("missing", Some(words)) => TabFocusAttempt::Missing(words),
            ("gone", Some(words)) => TabFocusAttempt::Gone(words),
            _ => return None,
        })
    }
}

fn terminal_state(name: &str) -> Option<TerminalState> {
    Some(match name {
        "attached" => TerminalState::Attached,
        "lost" => TerminalState::Lost,
        "neverHad" => TerminalState::NeverHad,
        _ => return None,
    })
}

fn session(record: &Value) -> Option<SessionSnapshot> {
    SessionRecord::deserialize(record).ok()?.snapshot()
}

/// A `ClickHost` that answers from the steps taken, in order. The first question past them is
/// kept as the step the app owes, and every question after it gets a placeholder: the pass is
/// thrown away. A step that does not answer the question asked — another kind, another process
/// — spoils the pass, and the bridge refuses.
struct Replay {
    steps: std::vec::IntoIter<Step>,
    owed: Option<Value>,
    spoiled: bool,
    notes: Vec<String>,
}

impl Replay {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: steps.into_iter(),
            owed: None,
            spoiled: false,
            notes: Vec::new(),
        }
    }

    /// The next step, when the pass still runs on taken steps; otherwise `None`, with `question`
    /// owed if nothing is owed yet.
    fn next(&mut self, question: Value) -> Option<Step> {
        if self.owed.is_some() || self.spoiled {
            return None;
        }
        let step = self.steps.next();
        if step.is_none() {
            self.owed = Some(question);
        }
        step
    }

    fn spoil<T>(&mut self) -> Option<T> {
        self.spoiled = true;
        None
    }

    /// The click, the step owed, or `None` when the steps did not fit the questions.
    fn answer(self, click: &SessionClick) -> Option<Value> {
        // A step the rule never asked for is a step that does not fit either.
        if self.spoiled || !self.steps.as_slice().is_empty() {
            return None;
        }
        Some(match self.owed {
            Some(question) => json!({ "ask": question }),
            None => json!({ "click": click_form(click), "notes": self.notes }),
        })
    }
}

impl AgentProcessFacts for Replay {
    fn started_at(&mut self, process_id: i32) -> Option<Moment> {
        match self.next(json!({ "kind": "startedAt", "processID": process_id }))? {
            Step::StartedAt {
                process_id: asked,
                at,
            } if asked == process_id => match at {
                // Clamped as every moment over the bridge is: a test's `.distantPast` too.
                Some(seconds) => moment(seconds).or_else(|| self.spoil()),
                None => None,
            },
            _ => self.spoil(),
        }
    }

    fn terminal_state(&mut self, process_id: i32) -> Option<TerminalState> {
        match self.next(json!({ "kind": "terminalState", "processID": process_id }))? {
            Step::TerminalState {
                process_id: asked,
                state,
            } if asked == process_id => match state {
                Some(name) => terminal_state(&name).or_else(|| self.spoil()),
                None => None,
            },
            _ => self.spoil(),
        }
    }

    fn terminal_device_path(&mut self, process_id: i32) -> Option<String> {
        match self.next(json!({ "kind": "terminalDevicePath", "processID": process_id }))? {
            Step::TerminalDevicePath {
                process_id: asked,
                path,
            } if asked == process_id => path,
            _ => self.spoil(),
        }
    }

    fn terminal_process_chain(&mut self, process_id: i32) -> Vec<i32> {
        match self.next(json!({ "kind": "terminalProcessChain", "processID": process_id })) {
            Some(Step::TerminalProcessChain {
                process_id: asked,
                chain,
            }) if asked == process_id => chain,
            Some(_) => {
                self.spoiled = true;
                Vec::new()
            }
            None => Vec::new(),
        }
    }
}

impl ClickHost for Replay {
    fn mark_terminal_closed(&mut self, _session_id: &str) -> Option<SessionSnapshot> {
        match self.next(json!({ "kind": "markTerminalClosed" }))? {
            Step::MarkTerminalClosed { session: None } => None,
            Step::MarkTerminalClosed {
                session: Some(record),
            } => session(&record).or_else(|| self.spoil()),
            _ => self.spoil(),
        }
    }

    fn focus_host(&mut self, _session: &SessionSnapshot) -> FocusOutcome {
        let nothing = FocusOutcome {
            raised: false,
            tab: TabFocusAttempt::Unaddressable,
        };
        match self.next(json!({ "kind": "focusHost" })) {
            Some(Step::FocusHost { raised, tab }) => {
                if let Some(tab) = tab.attempt() {
                    FocusOutcome { raised, tab }
                } else {
                    self.spoiled = true;
                    nothing
                }
            }
            Some(_) => {
                self.spoiled = true;
                nothing
            }
            None => nothing,
        }
    }

    fn tab_is_gone_with_terminal_kept(&mut self, _session: &SessionSnapshot) -> bool {
        match self.next(json!({ "kind": "tabIsGoneWithTerminalKept" })) {
            Some(Step::TabIsGoneWithTerminalKept { gone }) => gone,
            Some(_) => {
                self.spoiled = true;
                false
            }
            None => false,
        }
    }

    fn note(&mut self, line: String) {
        self.notes.push(line);
    }
}

fn ending_form(ending: &AgentEnding) -> Value {
    match ending {
        AgentEnding::DiscardOutput { device_path } => {
            json!({ "kind": "discardOutput", "devicePath": device_path })
        }
        AgentEnding::HangUp { process_ids } => {
            json!({ "kind": "hangUp", "processIDs": process_ids })
        }
        AgentEnding::Terminate { process_id } => {
            json!({ "kind": "terminate", "processID": process_id })
        }
    }
}

fn click_form(click: &SessionClick) -> Value {
    match click {
        SessionClick::Raised => json!({ "kind": "raised" }),
        SessionClick::NothingRaised => json!({ "kind": "nothingRaised" }),
        SessionClick::AsksToEndAgent(ending) => {
            json!({ "kind": "asksToEndAgent", "ending": ending_form(ending) })
        }
    }
}

/// A click on a row: the step owed, or the click with the lines for the log.
pub(crate) fn click(record: &Value, steps: Vec<Step>) -> Option<Value> {
    let session = session(record)?;
    let mut host = Replay::new(steps);
    let click = session_reach::click(&session, &mut host);
    host.answer(&click)
}

/// A click on a menu line, from its session as it is now — `null` when it has gone.
pub(crate) fn menu_click(record: &Value, steps: Vec<Step>) -> Option<Value> {
    let session = if record.is_null() {
        None
    } else {
        Some(session(record)?)
    };
    let mut host = Replay::new(steps);
    let click = session_reach::menu_click(session.as_ref(), &mut host);
    host.answer(&click)
}
