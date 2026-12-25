//! How Git is asked (`git_command`) and what it is asked about a branch (`git_preview`), for the
//! Swift app (ADR-0032). The app runs each command and hands the answers in.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::git_command::{self, Failure};
use crate::git_preview::{Answer, Problem, Reading, questions};
use crate::git_rules_bridge::Evidence;

/// One rule, under `rule`.
#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// What every call holds, and what is said when one has no answer.
    Words,
    /// The arguments of the questions about a branch: `{"questions": …}` or `{"problem": …}`.
    PreviewQuestions { branch: String },
    /// What their answers come to: `{"evidence": …, "changes": …}` or `{"problem": …}`.
    /// `changes` makes the repository's own rule stand or go, as `protected` says; `null` asks
    /// for no change.
    PreviewReading {
        branch: String,
        answers: [AnswerForm; 4],
        protected: Option<bool>,
    },
}

#[derive(Deserialize)]
pub(crate) struct AnswerForm {
    status: i32,
    output: String,
}

pub(crate) fn answer(rule: Rule) -> Value {
    match rule {
        Rule::Words => json!({
            "firstArguments": git_command::FIRST_ARGUMENTS,
            "removedPrefix": git_command::REMOVED_PREFIX,
            "environment": BTreeMap::from(git_command::ENVIRONMENT),
            "outputLimit": git_command::OUTPUT_LIMIT,
            "cannotRun": Failure::CannotRun.text(),
            "cannotRead": Failure::CannotRead.text(),
            "timedOut": Failure::TimedOut.text(),
            "tooMuchOutput": Failure::OutputLimit.text(),
        }),
        Rule::PreviewQuestions { branch } => match questions(&branch) {
            Ok(questions) => json!({ "questions": questions }),
            Err(error) => problem(error),
        },
        Rule::PreviewReading {
            branch,
            answers,
            protected,
        } => {
            let answers = answers.map(|AnswerForm { status, output }| Answer { status, output });
            match Reading::of(&branch, &answers) {
                Ok(reading) => {
                    let changes = protected
                        .map(|protected| reading.changes(&branch, protected))
                        .unwrap_or_default();
                    json!({
                        "evidence": Evidence::from(reading.preview),
                        "changes": changes
                            .iter()
                            .map(|change| json!({
                                "arguments": change.arguments,
                                "accepted": change.accepted,
                            }))
                            .collect::<Vec<_>>(),
                    })
                }
                Err(error) => problem(error),
            }
        }
    }
}

fn problem(problem: Problem) -> Value {
    json!({ "problem": problem.text() })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "gitCommandRule", "rule": rule });
        let answer = crate::engine_bridge::query(question.to_string().as_bytes()).expect("a rule");
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn a_branch_is_asked_about_and_its_own_rule_goes_with_every_spelling() {
        let asked = ask(&json!({ "rule": "previewQuestions", "branch": "release" }));
        assert_eq!(
            asked["questions"][1],
            json!(["check-ref-format", "refs/heads/release"])
        );
        assert_eq!(asked["questions"].as_array().map(Vec::len), Some(4));
        assert!(
            ask(&json!({ "rule": "previewQuestions", "branch": "" }))["problem"].is_string(),
            "a name not worth asking about"
        );

        let read = |own: &str, protected: Value| {
            let answer = |output: &str| json!({ "status": 0, "output": output });
            ask(
                &json!({ "rule": "previewReading", "branch": "release", "protected": protected,
                "answers": [answer("/r\n"), answer(""), answer(own), answer(own)] }),
            )
        };
        let found = read("Release\0other\0release\0", json!(false));
        assert_eq!(found["evidence"], "projectRule");
        let gone: Vec<&str> = found["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|change| change["arguments"][6].as_str())
            .collect();
        assert_eq!(gone, ["Release", "release"]);
        assert_eq!(read("release\0", Value::Null)["changes"], json!([]));
        assert_eq!(read("", json!(true))["evidence"], "dependsOnRemote");
    }

    #[test]
    fn the_words_say_how_git_is_kept_local() {
        let words = ask(&json!({ "rule": "words" }));
        assert_eq!(words["environment"]["GIT_NO_LAZY_FETCH"], "1");
        assert_eq!(words["removedPrefix"], "GIT_");
    }
}
