//! Which file is a session's transcript, as the Swift app asks over the bridge (ADR-0032). The
//! rules are `transcript_locator`'s; this module only spells them for the app.
//!
//! The app walks the folders itself — the system lists them, resolves links and stops when the
//! search is no longer wanted — so it asks about names, one root's at a time, and resolves only
//! a file whose name already matched before asking which root it belongs to.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::transcript_locator::{root_containing, transcript_label};
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The label of the session each file name is the transcript of, or `null`.
    Labels {
        source: AgentSource,
        names: Vec<String>,
    },
    /// Which of these roots holds the file, each as the components of its canonical path, the
    /// system's root first.
    RootContaining {
        source: AgentSource,
        file: Vec<String>,
        roots: Vec<Vec<String>>,
    },
}

pub(crate) fn answer(rule: Rule) -> Value {
    match rule {
        Rule::Labels { source, names } => json!(
            names
                .iter()
                .map(|name| transcript_label(name, source))
                .collect::<Vec<_>>()
        ),
        Rule::RootContaining {
            source,
            file,
            roots,
        } => json!(root_containing(&file, source, &roots)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;

    fn ask(rule: &Value) -> Option<Value> {
        let question = json!({ "op": "transcriptLocatorRule", "rule": rule });
        let answer = query(question.to_string().as_bytes())?;
        Some(serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone())
    }

    #[test]
    fn only_a_transcript_name_has_a_label() {
        let answer = ask(&json!({ "rule": "labels", "source": "claude", "names": [
            "bfe119e1-b5de-45e1-9035-d58c671803d0.jsonl",
            "agent-1234.jsonl",
            "bfe119e1-b5de-45e1-9035-d58c671803d0.json",
        ] }))
        .unwrap();

        assert!(answer[0].is_string());
        assert_eq!(answer[1], Value::Null);
        assert_eq!(answer[2], Value::Null);
    }

    #[test]
    fn a_file_belongs_to_the_root_its_layout_names() {
        let ask_root = |roots: Value| {
            ask(&json!({ "rule": "rootContaining", "source": "claude",
                "file": ["/", "h", ".claude", "projects", "p", "x.jsonl"], "roots": roots }))
            .unwrap()
        };

        assert_eq!(
            ask_root(json!([
                ["/", "o", "projects"],
                ["/", "h", ".claude", "projects"]
            ])),
            json!(1)
        );
        assert_eq!(ask_root(json!([["/", "o", "projects"]])), Value::Null);
    }
}
