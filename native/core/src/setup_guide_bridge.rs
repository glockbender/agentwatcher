//! What the guide that connects an agent says (`setup_guide`), for a shell that asks through the
//! bridge. Where the guide goes is `tooling_bridge`'s `guide`.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::agent_install::SetupStep;
use crate::codex_trust::TrustOffer;
use crate::codex_trust_bridge::offer_named;
use crate::settings_pages::IconHome;
use crate::setup_guide::{
    BACK, CONNECT_AGENT, CONNECT_AGENT_SPOKEN, CONTINUE, HEADING, HOOKS_EXPLAINED, OVERVIEW_BUTTON,
    OVERVIEW_FOOTNOTE, OVERVIEW_TITLE, READ_THE_WIDGET, STEP_TITLES, TEXT, TITLE, choose_title,
    connecting, finish_title, step_index, trying, widget_explained,
};
use crate::tooling_bridge::state_of;
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The words that stand whatever the machine says.
    Words,
    /// The second step for an agent; `path` is the file its hooks go into.
    Connecting {
        agent: String,
        state: Value,
        path: String,
    },
    /// The last step for an agent. `trust` is what Codex's default folder offers, `null` without
    /// one; `shortcut` is there only while it works.
    Trying {
        agent: String,
        state: Value,
        ready: bool,
        trust: Option<String>,
        shortcut: Option<String>,
    },
}

/// The rule's answer, or `None` for an agent, a state or an offer that is not one of the core's.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => words(),
        Rule::Connecting { agent, state, path } => {
            let said = connecting(AgentSource::named(&agent)?, &state_of(&state)?, &path);
            json!({
                "heading": said.heading,
                "connection": said.connection,
                "writes": said.writes,
                "button": said.button,
                "nextStep": said.next_step,
            })
        }
        Rule::Trying {
            agent,
            state,
            ready,
            trust,
            shortcut,
        } => {
            let trust = match trust {
                Some(name) => offer_named(&name)?,
                None => TrustOffer::Unavailable,
            };
            let state = state_of(&state)?;
            let said = trying(AgentSource::named(&agent)?, &state, ready, trust);
            json!({
                "heading": said.heading,
                "trustButton": said.trust_button,
                "whatToDo": said.what_to_do,
                "signal": said.signal,
                "problem": said.problem,
                "widget": widget_explained(shortcut.as_deref(), IconHome::MenuBar),
            })
        }
    })
}

fn words() -> Value {
    let by_step = |word: fn(SetupStep) -> Value| {
        json!({
            "choose": word(SetupStep::Choose),
            "connect": word(SetupStep::Connect),
            "verify": word(SetupStep::Verify),
            "ready": word(SetupStep::Ready),
        })
    };
    let choose: Map<String, Value> = AgentSource::ALL
        .into_iter()
        .map(|source| (source.name().to_owned(), json!(choose_title(source))))
        .collect();
    json!({
        "overviewTitle": OVERVIEW_TITLE,
        "overviewButton": OVERVIEW_BUTTON,
        "overviewFootnote": OVERVIEW_FOOTNOTE,
        "heading": HEADING,
        "title": TITLE,
        "text": TEXT,
        "stepTitles": STEP_TITLES,
        "stepIndexes": by_step(|step| json!(step_index(step))),
        "finish": by_step(|step| json!(finish_title(step))),
        "back": BACK,
        "continueTitle": CONTINUE,
        "choose": choose,
        "hooksExplained": HOOKS_EXPLAINED,
        "readTheWidget": READ_THE_WIDGET,
        "connectAgent": CONNECT_AGENT,
        "connectAgentSpoken": CONNECT_AGENT_SPOKEN,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "setupGuideRule", "rule": rule }).to_string();
        let answer = crate::engine_bridge::query(question.as_bytes()).unwrap_or_default();
        serde_json::from_slice::<Value>(&answer).unwrap_or_default()["result"].clone()
    }

    #[test]
    fn the_guide_says_what_each_step_needs() {
        let words = ask(&json!({ "rule": "words" }));
        assert_eq!(words["choose"]["claude"], "Set Up Claude Code");
        assert_eq!(words["stepIndexes"]["ready"], 2);
        assert_eq!(words["finish"]["ready"], "Done");
        let connecting = ask(&json!({ "rule": "connecting", "agent": "codex",
            "state": { "kind": "absent" }, "path": "/h" }));
        assert_eq!(connecting["button"], "Install Connection");
        assert_eq!(connecting["nextStep"], Value::Null);
        let trying = ask(&json!({ "rule": "trying", "agent": "codex",
            "state": { "kind": "unheard" }, "ready": false, "trust": "ask", "shortcut": "K" }));
        assert_eq!(trying["trustButton"], true);
        assert!(
            trying["widget"]
                .as_str()
                .unwrap_or_default()
                .contains("K shows or hides")
        );
    }
}
