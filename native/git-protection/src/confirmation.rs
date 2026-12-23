use crate::domain::{Plan, Risk};
use crate::levels::Operation;
use serde_json::{Value, json};

pub struct Form {
    pub message: String,
    pub schema: Value,
    /// Only the Windows window reads it (ADR-0037); a client's form has nothing to open.
    pub window_accepts_program_input: bool,
}

fn reference_name(plan: &Plan) -> &str {
    plan.destination
        .strip_prefix("refs/heads/")
        .or_else(|| plan.destination.strip_prefix("refs/tags/"))
        .unwrap_or(&plan.destination)
}

fn action(plan: &Plan) -> String {
    let name = reference_name(plan);
    let target = if plan.destination.starts_with("refs/heads/") {
        "branch"
    } else {
        "tag"
    };
    if plan.delete {
        format!("Delete the {target} “{name}”")
    } else if plan.old.is_empty() {
        format!("Create the {target} “{name}”")
    } else if plan.risks.contains(&Risk::ForceUpdate) {
        format!("Force-update the {target} “{name}”")
    } else {
        format!("Update the {target} “{name}”")
    }
}

fn context(plan: &Plan) -> String {
    let location = if crate::domain::on_this_computer(&plan.url) {
        "on this computer"
    } else {
        &plan.url
    };
    let reason = plan
        .reason
        .as_ref()
        .map_or_else(String::new, |reason| format!("\nReason: {reason}"));
    let kind = plan
        .branch_type
        .as_ref()
        .map_or_else(String::new, |kind| format!("\nBranch rule: {kind}"));
    format!(
        "Repository: {}\nRemote: {location}{kind}{reason}",
        plan.name
    )
}

fn risk_heading(plan: &Plan, risk: Risk) -> &'static str {
    match risk {
        Risk::PushBranch => "Push to a branch",
        Risk::ProtectedBranch => "Protected branch",
        Risk::ForceUpdate if plan.destination.starts_with("refs/tags/") => "Replace a tag",
        Risk::ForceUpdate => "Force push",
        Risk::DeleteBranch => "Delete a branch",
        Risk::DeleteProtectedBranch => "Delete a protected branch",
        Risk::DeleteTag => "Delete a tag",
    }
}

pub fn risk_form(plan: &Plan, risk: Risk, index: usize, titled_choices: bool) -> Form {
    let name = reference_name(plan);
    let heading = risk_heading(plan, risk);
    let (consequence, permission) = match risk {
        Risk::PushBranch => (
            format!("The changes will be sent to the branch “{name}” on the remote."),
            "Push Changes",
        ),
        Risk::ProtectedBranch => (
            format!(
                "A change to the protected branch “{name}” can affect the work of other people."
            ),
            "Allow Changing the Protected Branch",
        ),
        Risk::ForceUpdate if plan.old.is_empty() => (
            format!(
                "This is a force push. The remote has no branch or tag “{name}” yet. If one appears before the push, the operation stops and leaves it unchanged."
            ),
            "Allow Force Push",
        ),
        Risk::ForceUpdate if plan.destination.starts_with("refs/tags/") => (
            format!(
                "This allows the push to replace the version of the code that the tag “{name}” points to."
            ),
            "Allow Replacing the Tag",
        ),
        Risk::ForceUpdate => (
            format!(
                "This allows the push to overwrite the history of the branch “{name}”. Commits that exist only on the remote can disappear from the history of this branch."
            ),
            "Allow Overwriting History",
        ),
        Risk::DeleteBranch | Risk::DeleteProtectedBranch => (
            format!(
                "The branch “{name}” will disappear from the remote. Local copies that other people have will stay."
            ),
            if risk == Risk::DeleteProtectedBranch {
                "Allow Deleting the Protected Branch"
            } else {
                "Delete Branch"
            },
        ),
        Risk::DeleteTag => (
            format!(
                "The tag “{name}”, a name for one version of the code, will disappear from the remote. Copies that other people have will stay."
            ),
            "Allow Deleting the Tag",
        ),
    };
    let single_click = plan.single_click();
    // The button of a single window runs the push, so it names the push, not a permission.
    let permission = if single_click && risk == Risk::ForceUpdate {
        "Overwrite Branch History"
    } else {
        permission
    };
    let total = plan.risks.len() + usize::from(!single_click);
    let next = if single_click {
        format!(
            "The “{permission}” button runs the operation. If you cancel, you get a command to run it yourself."
        )
    } else if index + 1 == plan.risks.len() {
        "Nothing changes at this step. Next: the last step, where you type the repository name."
            .into()
    } else {
        "Nothing changes at this step. Next: a separate confirmation of the next risk.".into()
    };
    let title = match (single_click, plan.operation) {
        (true, Operation::Delete) => "Delete the branch?",
        (true, Operation::ForcePush) => "Overwrite the branch history?",
        (true, Operation::Push) => "Push the changes?",
        (false, _) => "Continue?",
    };
    let mut decision = json!({"type":"string","title":title});
    if titled_choices {
        decision["oneOf"] = json!([
            {"const":"stop","title":"Cancel the Whole Operation"},
            {"const":"continue","title":permission}
        ]);
    } else {
        // Older clients cannot label choices separately from their wire values.
        decision["enum"] = json!(["stop", "continue"]);
        decision["description"] = json!(format!(
            "stop: Cancel the Whole Operation. continue: {permission}."
        ));
    }
    // A single window is also the last one, so it carries what the final step would show.
    let address = if single_click {
        format!("{}{}", version(plan), local_address(plan))
    } else {
        String::new()
    };
    Form {
        message: format!(
            "Step {} of {total}: {heading}\n\n{}\n{}{address}\n\n{consequence}\n\n{next}",
            index + 1,
            action(plan),
            context(plan),
        ),
        schema: json!({"type":"object","properties":{"decision":decision},"required":["decision"]}),
        window_accepts_program_input: plan.window_accepts_program_input,
    }
}

fn local_address(plan: &Plan) -> String {
    if crate::domain::on_this_computer(&plan.url) {
        format!("\nRemote address: {}", plan.url)
    } else {
        String::new()
    }
}

fn version(plan: &Plan) -> String {
    if plan.delete {
        String::new()
    } else {
        format!("\nCommit: {} ({})", plan.source, &plan.new[..12])
    }
}

pub fn execution_form(plan: &Plan) -> Form {
    let total = plan.risks.len() + 1;
    let version = version(plan);
    let address = local_address(plan);
    Form {
        message: format!(
            "Step {total} of {total}: Run the operation\n\n{}\n{}{version}{address}\n\nWhen you submit this form, the operation runs once. If you decline, nothing changes, and you get a command to run it yourself.",
            action(plan),
            context(plan),
        ),
        schema: json!({"type":"object","properties":{"repository_name":{"type":"string","title":format!("To run it, type: {}",plan.name),"description":"Type the repository name exactly, with no spaces before or after it.","minLength":1}},"required":["repository_name"]}),
        window_accepts_program_input: plan.window_accepts_program_input,
    }
}
