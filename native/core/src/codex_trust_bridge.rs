//! Having Codex trust Agent Watch's hooks (`codex_trust`, ADR-0067), for a shell that asks through
//! the bridge: what is said to Codex's server, what its answers mean, which hooks are ours and the
//! words of the question.
//!
//! The shell starts the server, waits for its lines and compares paths; it holds the listed hooks
//! between the questions and sends them back as it got them. Every rule answers from what it is
//! given. A problem crosses as `{"problem": {"kind": …, "text": …}}`.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent_install::{HookCommandForm, hook_events};
use crate::codex_trust::{
    ARGUMENTS, CONFIRM, ListedHook, Looked, OwnHook, Purpose, QUESTION, TRUST_HINT, TRUST_TITLE,
    TRUSTED, TrustOffer, TrustProblem, answer as answer_to, check_trusted, git_hook,
    initialize_request, initialized_notice, list_request, listed_files, looked, our_hooks,
    question_text, reporting_hooks, still_the_shown_ones, trust_request,
};
use crate::foreign_json;
use crate::git_hook_macos::hook_command;
use crate::wire::AgentSource;

#[derive(Deserialize)]
#[serde(tag = "rule")]
pub(crate) enum Rule {
    /// The words around the question, and those the program is started with.
    #[serde(rename = "words")]
    Words,
    /// What is written to the server, a line of JSON.
    #[serde(rename = "request")]
    Request { id: u32, ask: Ask },
    /// What a line of the server's is to the request `id`: `{"answered": true}`, a problem, or
    /// `null` when it is about something else. The shell keeps an answering line as it came and
    /// hands it back as `listing`.
    #[serde(rename = "answer")]
    Answer { line: String, id: u32 },
    /// The files the listed hooks stand in, for the shell to say which one is the folder's own.
    #[serde(rename = "listedFiles")]
    ListedFiles { listing: String },
    /// The hooks of this copy of the app in one of `files`: `{"hooks": […]}` or a problem.
    #[serde(rename = "ourHooks")]
    OurHooks {
        listing: String,
        #[serde(rename = "senderPath")]
        sender_path: String,
        /// Where the script of Git protection's hook is; the core knows its command.
        #[serde(rename = "gitScript")]
        git_script: String,
        files: Vec<String>,
    },
    /// What the listed `hooks` come to for a row about those for `purpose`: `{"ask": […]}` with
    /// the ones to show, `{"trusted": true}` or a problem.
    #[serde(rename = "looked")]
    Looked {
        hooks: Vec<HookForm>,
        purpose: String,
    },
    /// Those that may be trusted now, given the ones the person was shown: `{"hooks": […]}` or a
    /// problem.
    #[serde(rename = "stillShown")]
    StillShown {
        now: Vec<HookForm>,
        shown: Vec<HookForm>,
    },
    /// Whether a listing with nothing left to ask about says Codex trusts them and runs them:
    /// `null` or a problem.
    #[serde(rename = "checkTrusted")]
    CheckTrusted { after: Vec<HookForm> },
    #[serde(rename = "questionText")]
    QuestionText {
        hooks: Vec<HookForm>,
        #[serde(rename = "senderPath")]
        sender_path: String,
        executor: String,
        file: String,
    },
    /// What the shell itself met: `noProgram`, `noAnswer`, `noneListed` for the hooks the
    /// person pressed about, or `didNotStart` with the system's word.
    #[serde(rename = "problem")]
    Problem { kind: String, detail: String },
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
pub(crate) enum Ask {
    #[serde(rename = "initialize")]
    Initialize,
    /// A notice; its `id` is not sent.
    #[serde(rename = "initialized")]
    Initialized,
    #[serde(rename = "list")]
    List { folder: String },
    #[serde(rename = "trust")]
    Trust { hooks: Vec<HookForm> },
}

#[derive(Deserialize)]
pub(crate) struct HookForm {
    key: String,
    hash: String,
    event: String,
    command: String,
    purpose: String,
    #[serde(rename = "isTrusted")]
    is_trusted: bool,
    #[serde(rename = "isEnabled")]
    is_enabled: bool,
}

/// The rule's value, or `None` for a hook or a problem that is not one of the core's.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Words => json!({
            "arguments": ARGUMENTS,
            "title": TRUST_TITLE,
            "hint": TRUST_HINT,
            "question": QUESTION,
            "confirm": CONFIRM,
            "trusted": TRUSTED,
        }),
        Rule::Request { id, ask } => {
            let line = match ask {
                Ask::Initialize => initialize_request(id),
                Ask::Initialized => initialized_notice(),
                Ask::List { folder } => list_request(id, &folder),
                Ask::Trust { hooks } => trust_request(id, &read(hooks)?),
            };
            json!(String::from_utf8(line).ok()?)
        }
        Rule::Answer { line, id } => match answer_to(line.as_bytes(), id) {
            None => Value::Null,
            Some(Ok(_)) => json!({ "answered": true }),
            Some(Err(problem)) => problem_form(&problem),
        },
        Rule::ListedFiles { listing } => json!(listed_files(&answered(&listing))),
        Rule::OurHooks {
            listing,
            sender_path,
            git_script,
            files,
        } => {
            let mut own: Vec<OwnHook> = reporting_hooks(&sender_path, HookCommandForm::PosixShell);
            own.push(git_hook(hook_command(&git_script, AgentSource::Codex)));
            hooks_or_problem(our_hooks(&answered(&listing), &own, |file| {
                files.iter().any(|known| known == file)
            }))
        }
        Rule::Looked { hooks, purpose } => match looked(&read(hooks)?, purpose_named(&purpose)?) {
            Looked::Ask(waiting) => {
                json!({ "ask": waiting.iter().map(hook_form).collect::<Vec<_>>() })
            }
            Looked::Trusted => json!({ "trusted": true }),
            Looked::Failed(problem) => problem_form(&problem),
        },
        Rule::StillShown { now, shown } => {
            hooks_or_problem(still_the_shown_ones(&read(now)?, &read(shown)?))
        }
        Rule::CheckTrusted { after } => match check_trusted(&read(after)?) {
            Ok(()) => Value::Null,
            Err(problem) => problem_form(&problem),
        },
        Rule::QuestionText {
            hooks,
            sender_path,
            executor,
            file,
        } => json!(question_text(&read(hooks)?, &sender_path, &executor, &file)),
        Rule::Problem { kind, detail } => problem_form(&match kind.as_str() {
            "noProgram" => TrustProblem::NoProgram,
            "noAnswer" => TrustProblem::NoAnswer,
            "noneListed" => TrustProblem::NoneListed,
            "didNotStart" => TrustProblem::DidNotStart(detail),
            _ => return None,
        }),
    })
}

/// `ask`, `asking`, `trusted` or `unavailable`: what a row of the Tooling page offers.
pub(crate) fn offer_named(name: &str) -> Option<TrustOffer> {
    Some(match name {
        "ask" => TrustOffer::Ask,
        "asking" => TrustOffer::Asking,
        "trusted" => TrustOffer::Trusted,
        "unavailable" => TrustOffer::Unavailable,
        _ => return None,
    })
}

/// What an answering line carries, nothing when it is not one.
fn answered(line: &str) -> Value {
    foreign_json::object(line.as_bytes())
        .and_then(|message| message.get("result").cloned())
        .unwrap_or(Value::Null)
}

fn hooks_or_problem(hooks: Result<Vec<ListedHook>, TrustProblem>) -> Value {
    match hooks {
        Ok(hooks) => json!({ "hooks": hooks.iter().map(hook_form).collect::<Vec<_>>() }),
        Err(problem) => problem_form(&problem),
    }
}

fn problem_form(problem: &TrustProblem) -> Value {
    let kind = match problem {
        TrustProblem::NoProgram => "noProgram",
        TrustProblem::DidNotStart(_) => "didNotStart",
        TrustProblem::NoAnswer => "noAnswer",
        TrustProblem::Refused(_) => "refused",
        TrustProblem::UnknownAnswer => "unknownAnswer",
        TrustProblem::NoneListed => "noneListed",
        TrustProblem::Changed => "changed",
        TrustProblem::StillNotTrusted(_) => "stillNotTrusted",
        TrustProblem::TurnedOff(_) => "turnedOff",
    };
    json!({ "problem": { "kind": kind, "text": problem.text() } })
}

fn hook_form(hook: &ListedHook) -> Value {
    json!({
        "key": hook.key,
        "hash": hook.hash,
        "event": hook.event,
        "command": hook.command,
        "purpose": match hook.purpose {
            Purpose::Reporting => "reporting",
            Purpose::GitProtection => "gitProtection",
        },
        "isTrusted": hook.is_trusted,
        "isEnabled": hook.is_enabled,
    })
}

fn purpose_named(name: &str) -> Option<Purpose> {
    match name {
        "reporting" => Some(Purpose::Reporting),
        "gitProtection" => Some(Purpose::GitProtection),
        _ => None,
    }
}

fn read(hooks: Vec<HookForm>) -> Option<Vec<ListedHook>> {
    hooks
        .into_iter()
        .map(|form| {
            Some(ListedHook {
                event: hook_events(AgentSource::Codex)
                    .iter()
                    .map(|event| event.name())
                    .find(|name| *name == form.event)?,
                purpose: purpose_named(&form.purpose)?,
                key: form.key,
                hash: form.hash,
                command: form.command,
                is_trusted: form.is_trusted,
                is_enabled: form.is_enabled,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::engine_bridge::query;
    use crate::git_hook_macos::hook_command;
    use crate::wire::AgentSource;

    const SENDER: &str = "/Users/someone/Library/Application Support/AgentWatch/send";
    const SCRIPT: &str = "/App/git-guard.sh";
    const FILE: &str = "/Users/someone/.codex/hooks.json";

    fn ask(rule: &Value) -> Value {
        let question = json!({ "op": "codexTrustRule", "rule": rule });
        let answer = query(question.to_string().as_bytes());
        assert!(answer.is_some(), "{question}");
        serde_json::from_slice::<Value>(&answer.unwrap_or_default()).unwrap_or_default()["result"]
            .clone()
    }

    fn listed(event: &str, command: &str, file: &str) -> Value {
        json!({ "key": format!("{file}:{event}"), "eventName": event, "command": command,
            "source": "user", "sourcePath": file, "enabled": true,
            "currentHash": format!("sha256:{event}"), "trustStatus": "untrusted" })
    }

    fn listing() -> String {
        json!({ "id": 2, "result": { "data": [{ "hooks": [
            listed("preToolUse", &hook_command(SCRIPT, AgentSource::Codex), FILE),
            listed("stop", &format!("'{SENDER}' --source codex --event Stop"), FILE),
            listed("stop", &format!("'{SENDER}' --source codex --event Stop"), "/elsewhere/hooks.json"),
            listed("stop", "echo somebody else", FILE),
        ] }] } }).to_string()
    }

    fn ours() -> Value {
        ask(
            &json!({ "rule": "ourHooks", "listing": listing(), "senderPath": SENDER,
            "gitScript": SCRIPT, "files": [FILE] }),
        )["hooks"]
            .clone()
    }

    #[test]
    fn our_hooks_go_out_and_come_back_as_they_were() {
        assert_eq!(
            ask(&json!({ "rule": "listedFiles", "listing": listing() })),
            json!([FILE, "/elsewhere/hooks.json"])
        );
        let hooks = ours();
        let purposes: Vec<&Value> = hooks
            .as_array()
            .into_iter()
            .flatten()
            .map(|hook| &hook["purpose"])
            .collect();
        assert_eq!(purposes, ["gitProtection", "reporting"]);
        assert_eq!(
            ask(&json!({ "rule": "looked", "hooks": hooks.clone(), "purpose": "reporting" })),
            json!({ "ask": hooks.clone() })
        );
        let only_git = json!([hooks[0]]);
        let looked = ask(&json!({ "rule": "looked", "hooks": only_git, "purpose": "reporting" }));
        assert_eq!(looked["problem"]["kind"], "noneListed");
        assert_eq!(
            ask(&json!({ "rule": "stillShown", "now": hooks.clone(), "shown": hooks.clone() })),
            json!({ "hooks": hooks.clone() })
        );
        let request = ask(&json!({ "rule": "request", "id": 3,
            "ask": { "kind": "trust", "hooks": hooks.clone() } }));
        let request: Value =
            serde_json::from_str(request.as_str().unwrap_or_default()).unwrap_or_default();
        assert_eq!(
            request["params"]["edits"][0]["value"][format!("{FILE}:stop")]["trusted_hash"],
            "sha256:stop"
        );
        let left = ask(&json!({ "rule": "checkTrusted", "after": hooks }));
        assert_eq!(left["problem"]["kind"], "stillNotTrusted");
    }

    #[test]
    fn a_changed_hook_and_a_refusal_are_problems_with_words() {
        let shown = ours();
        let mut now = shown.clone();
        now[0]["hash"] = json!("sha256:another");
        let changed = ask(&json!({ "rule": "stillShown", "now": now, "shown": shown }));
        assert_eq!(changed["problem"]["kind"], "changed");
        let refused = ask(&json!({ "rule": "answer", "id": 4,
            "line": r#"{"id":4,"error":{"message":"read-only"}}"# }));
        assert_eq!(refused["problem"]["kind"], "refused");
        assert!(
            refused["problem"]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("read-only")
        );
        let answered = ask(&json!({ "rule": "answer", "id": 2, "line": listing() }));
        assert_eq!(answered, json!({ "answered": true }));
        let notice = json!({ "rule": "answer", "id": 4, "line": r#"{"method":"note"}"# });
        assert_eq!(ask(&notice), Value::Null);
        let own =
            ask(&json!({ "rule": "problem", "kind": "didNotStart", "detail": "no such file" }));
        assert_eq!(own["problem"]["kind"], "didNotStart");
    }
}
