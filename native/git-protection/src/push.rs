use crate::confirmation::{self, Form};
use crate::domain::{Arguments, Plan};
use crate::git::Git;
use crate::levels::{Level, Operation};
use crate::process::{self, Cancellation};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How many characters of Git's output the agent gets.
const MAX_SHOWN: usize = 16_000;

pub fn execute(
    args: &Arguments,
    cancel: &Cancellation,
    titled_choices: bool,
    confirm: impl Fn(Form, Instant) -> Result<Value, String>,
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let git = Git::new(cancel.clone(), deadline)?;
    let plan = git.prepare(args)?;
    if plan.level == Level::Forbid {
        return Ok(plan.stopped(&forbidden(&plan)));
    }
    let confirmed = || -> Result<(), String> {
        cancel.check(deadline)?;
        // At `none` the person chose no window for this branch rule, so nothing is asked.
        let risks = if plan.level == Level::None {
            &[][..]
        } else {
            &plan.risks[..]
        };
        for (index, risk) in risks.iter().enumerate() {
            let form = confirmation::risk_form(&plan, *risk, index, titled_choices);
            let answer = confirm(form, deadline)?;
            if answer.get("action") != Some(&json!("accept"))
                || answer.get("content") != Some(&json!({"decision":"continue"}))
            {
                return Err(format!("Confirmation stopped at risk {}.", index + 1));
            }
        }
        if plan.level != Level::None && !plan.single_click() {
            let form = confirmation::execution_form(&plan);
            let answer = confirm(form, deadline)?;
            if answer.get("action") != Some(&json!("accept"))
                || answer.get("content") != Some(&json!({"repository_name":plan.name}))
            {
                return Err(
                    "The final confirmation was declined or the name did not match.".into(),
                );
            }
        }
        if !git.unchanged(&plan)? {
            return Err(
                "The repository, source, destination or branch protection changed during confirmation.".into(),
            );
        }
        cancel.check(deadline)
    };
    if let Err(reason) = confirmed() {
        return Ok(plan.stopped(&reason));
    }
    // There is one execution site. Consent is consumed even when spawning fails.
    match process::run_confirmed(
        &mut git.command(&plan.command[1..]),
        cancel,
        Instant::now() + Duration::from_secs(600),
        deadline,
    ) {
        Ok(output) if output.status.success() => Ok(
            json!({"status":"completed","message":"The confirmed push finished.","output":shown(&output.stdout)}),
        ),
        // Git names each refused ref on one stream and says why on the other.
        Ok(output) => Ok(
            json!({"status":"failed","message":"Git rejected or could not finish the push. This confirmation is consumed. Check the remote before requesting another push.","output":shown(&format!("{}{}", output.stdout, output.stderr))}),
        ),
        Err(process::RunError::NotStarted(reason)) => Ok(plan.stopped(&reason)),
        Err(process::RunError::SpawnFailed(reason)) => {
            Ok(plan.stopped(&format!("{reason}; this confirmation is consumed.")))
        }
        Err(process::RunError::Interrupted(_)) => Ok(
            json!({"status":"outcome_unknown","message":"Git was interrupted or could not finish after confirmation. Check the remote before retrying."}),
        ),
    }
}

/// The end of what Git printed, for the agent. The credentials go first: cut the other way
/// round, a password could lose the `://` that marks it.
fn shown(output: &str) -> String {
    let safe = without_credentials(output);
    let start = safe
        .char_indices()
        .rev()
        .nth(MAX_SHOWN - 1)
        .map_or(0, |(start, _)| start);
    safe[start..].to_owned()
}

/// `text` with no `user:password@` and no secret query values in its URLs, plain or written in
/// JSON with `\/`: a hook or the server may print the address it was given.
fn without_credentials(text: &str) -> String {
    without_secret_values(&without_users(text))
}

fn without_users(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(':') {
        let marks = [":", "://", r":\/\/"];
        let len = marks
            .iter()
            .filter(|mark| rest[at..].starts_with(**mark))
            .map(|mark| mark.len())
            .max()
            .unwrap_or(1);
        let (before, after) = rest.split_at(at + len);
        safe.push_str(before);
        rest = after;
        if len > 1 {
            let end = after
                .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#'))
                .unwrap_or(after.len());
            rest = &after[after[..end].rfind('@').map_or(0, |at| at + 1)..];
        }
    }
    safe.push_str(rest);
    safe
}

/// Hides the value of each `?name=value` or `&name=value` whose name speaks of a secret. JSON
/// may write the `&` as `\u0026`, which then reads as a part of the name.
fn without_secret_values(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('=') {
        let (before, after) = rest.split_at(at + 1);
        safe.push_str(before);
        rest = after;
        let start = before[..at]
            .rfind(|c: char| !(c.is_alphanumeric() || "-_.[]%".contains(c)))
            .filter(|start| before[*start..].starts_with(['?', '&', ';', '#', '\\']));
        let Some(start) = start else {
            continue;
        };
        let name = before[start..at].to_lowercase();
        if ["token", "password", "secret", "key"]
            .iter()
            .any(|word| name.contains(word))
        {
            safe.push_str("***");
            let end = after
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '#' | '"' | '\'' | '<' | '>')
                })
                .unwrap_or(after.len());
            rest = &after[end..];
        }
    }
    safe.push_str(rest);
    safe
}

fn forbidden(plan: &Plan) -> String {
    let operation = match plan.operation {
        Operation::Push => "push",
        Operation::ForcePush => "force push",
        Operation::Delete => "deletion",
    };
    let branch = plan
        .destination
        .strip_prefix("refs/heads/")
        .unwrap_or(&plan.destination);
    let rule = plan
        .branch_type
        .as_ref()
        .map_or(String::new(), |kind| format!(" (branch rule '{kind}')"));
    format!(
        "Agent Watch settings forbid the {operation} of branch '{branch}'{rule}. Nothing was pushed and no window was shown. Do not call AgentWatchGit for it again."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_lose_their_credentials_and_nothing_else() {
        for (text, safe) in [
            ("https://me:pw@host/r.git", "https://host/r.git"),
            ("https://ghp_token@host/r", "https://host/r"),
            ("a https://u:p@q@h b://x:y@z", "a https://h b://z"),
            ("'https://h/x': mail me@h", "'https://h/x': mail me@h"),
            ("git@host:owner/r.git ://", "git@host:owner/r.git ://"),
            ("п://я:ю@ж", "п://ж"),
            (r"https:\/\/me:pw@host\/r.git", r"https:\/\/host\/r.git"),
            (r#"{"u":"https:\/\/t0k@h"}"#, r#"{"u":"https:\/\/h"}"#),
            (
                "https://h/r?private_token=abc&x=1 next",
                "https://h/r?private_token=***&x=1 next",
            ),
            (
                "https://h/r?a=b&access_token=abc#top",
                "https://h/r?a=b&access_token=***#top",
            ),
            (
                r"https:\/\/h\/r?a=b\u0026API-Key=abc",
                r"https:\/\/h\/r?a=b\u0026API-Key=***",
            ),
            (
                "'?client_secret=a=b' ?Password=x&key=",
                "'?client_secret=***' ?Password=***&key=***",
            ),
            ("https://h/r?page=2&sort=x", "https://h/r?page=2&sort=x"),
            ("token=abc, key = b", "token=abc, key = b"),
        ] {
            assert_eq!(without_credentials(text), safe, "{text}");
        }
    }

    #[test]
    fn only_the_end_of_long_output_is_shown() {
        let long = format!("https://u:secret@h/{}конец", "ж".repeat(MAX_SHOWN));
        let text = shown(&long);
        assert_eq!(text.chars().count(), MAX_SHOWN);
        assert!(text.ends_with("конец"));
        // Without the credentials taken out first, the cut would fall inside the password and
        // leave `ret@h`, with no `://` to know it by.
        let cut = format!("https://u:secret@h{}", "/".repeat(MAX_SHOWN - 5));
        assert!(!shown(&cut).contains('@'), "{}", &shown(&cut)[..20]);
        assert_eq!(shown("short"), "short");
        assert_eq!(shown(""), "");
    }
}
