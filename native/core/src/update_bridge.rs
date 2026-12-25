//! The part of the list of changes a person updating has not seen (`changelog`), and the one
//! message a second copy of the app sends the first (`wire::control`), for the Swift app
//! (ADR-0032).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::changelog::{logical_lines, unseen};
use crate::wire::{HookIngressRequest, control};

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// The versions after the installed one, up to the offered one, or `null` with none.
    Unseen {
        text: String,
        installed: String,
        offered: String,
    },
    /// The text's lines with the ones wrapped by hand joined.
    LogicalLines { text: String },
    /// The request that asks a running copy to show itself.
    Reveal,
    /// Whether a request is exactly that one.
    IsReveal { request: Box<HookIngressRequest> },
}

pub(crate) fn answer(rule: &Rule) -> Value {
    match rule {
        Rule::Unseen {
            text,
            installed,
            offered,
        } => json!(unseen(text, installed, offered)),
        Rule::LogicalLines { text } => json!(logical_lines(text)),
        Rule::Reveal => json!(control::reveal_existing_instance_request()),
        Rule::IsReveal { request } => json!(control::is_reveal_existing_instance(request)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "updateRule", "rule": rule });
        let answer = query(question.to_string().as_bytes()).expect("the core reads the rule");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn the_request_to_show_itself_is_known_by_the_copy_it_reaches() {
        let request = ask(&json!({ "rule": "reveal" }));
        assert_eq!(
            ask(&json!({ "rule": "isReveal", "request": request })),
            json!(true)
        );
        let mut other = request;
        other["declaredEvent"] = json!("Stop");
        assert_eq!(
            ask(&json!({ "rule": "isReveal", "request": other })),
            json!(false)
        );
    }

    #[test]
    fn a_person_sees_only_the_versions_they_do_not_have() {
        let text = "# Log\n## [0.3.0]\n- c\n## [0.2.0]\n- b\n  more\n## [0.1.0]\n- a";
        let unseen = |installed: &str, offered: &str| {
            ask(
                &json!({ "rule": "unseen", "text": text, "installed": installed, "offered": offered }),
            )
        };
        assert_eq!(unseen("0.1.0", "0.2.0"), json!("## [0.2.0]\n- b\n  more"));
        assert_eq!(unseen("0.3.0", "0.3.0"), Value::Null);
        assert_eq!(
            ask(&json!({ "rule": "logicalLines", "text": "- b\n  more" })),
            json!(["- b more"])
        );
    }
}
