//! What Codex is asked about Agent Watch's hooks, which of the listed ones are ours and what may
//! be trusted (ADR-0067). The listings have the shape Codex 0.180.0-alpha.5 answers with.

use agent_watch_core::AgentSource;
use agent_watch_core::agent_install::{
    HookCommandForm, InstallationState, adding_our_hooks_written_as, hooks,
};
use agent_watch_core::codex_trust::{
    ListedHook, OwnHook, Purpose, TRUST_TITLE, TRUSTED, TrustOffer, TrustProblem, answer,
    check_trusted, list_request, our_hooks, question_text, reporting_hooks, still_the_shown_ones,
    trust_request, waiting_for_trust, windows_git_hook,
};
use agent_watch_core::json::JsonValue;
use agent_watch_core::tooling_page::{
    FolderReading, Press, Section, agent_sections, offering_codex_trust,
};
use serde_json::{Value, json};

const SENDER: &str = r"C:\AgentWatch\agent-watch-send.exe";
const EXECUTOR: &str = r"C:\AgentWatch\agent-watch-git.exe";
const FILE: &str = r"C:\home\.codex\hooks.json";

fn own() -> Vec<OwnHook> {
    let mut own = reporting_hooks(SENDER, HookCommandForm::PowerShellCall);
    own.push(windows_git_hook(EXECUTOR));
    own
}

fn stop_command() -> String {
    format!("& '{SENDER}' --source codex --event Stop")
}

fn listed(event: &str, group: u32, command: &str, status: &str) -> Value {
    json!({
        "key": format!("{FILE}:{event}:{group}:0"),
        "eventName": event,
        "command": command,
        "source": "user",
        "sourcePath": FILE,
        "enabled": true,
        "currentHash": format!("sha256:{event}{group}"),
        "trustStatus": status,
    })
}

fn listing(hooks: &[Value]) -> Value {
    json!({ "data": [{ "cwd": r"C:\home\.codex", "hooks": hooks, "warnings": [], "errors": [] }] })
}

fn read(hooks: &[Value]) -> Result<Vec<ListedHook>, TrustProblem> {
    our_hooks(&listing(hooks), &own(), |file| file == FILE)
}

/// What is asked for is what the installer writes: one drifting from the other would leave the
/// button with nothing to trust.
#[test]
fn the_expected_commands_are_those_the_installer_writes() {
    for form in [HookCommandForm::PowerShellCall, HookCommandForm::PosixShell] {
        let written = adding_our_hooks_written_as(
            &JsonValue::object([]),
            AgentSource::Codex,
            SENDER,
            &hooks(AgentSource::Codex),
            form,
        );
        let written = serde_json::to_value(&written).unwrap();
        let expected = reporting_hooks(SENDER, form);
        assert_eq!(expected.len(), hooks(AgentSource::Codex).len());
        for hook in expected {
            assert_eq!(
                written["hooks"][hook.event][0]["hooks"][0]["command"], hook.command,
                "{}",
                hook.event
            );
        }
    }
}

#[test]
fn only_our_own_commands_in_this_file_are_ours() {
    let ours = stop_command();
    let mut from_a_project = listed("stop", 1, &ours, "untrusted");
    from_a_project["source"] = json!("project");
    let mut from_another_file = listed("stop", 2, &ours, "untrusted");
    from_another_file["sourcePath"] = json!(r"C:\other\hooks.json");
    let found = read(&[
        listed("stop", 0, &ours, "untrusted"),
        from_a_project,
        from_another_file,
        listed("stop", 3, "echo someone else", "untrusted"),
        // Looks like ours and starts another program.
        listed(
            "stop",
            4,
            r"& 'C:\Temp\agent-watch-send.exe' --source codex --event Stop",
            "untrusted",
        ),
        // Ours with something after it.
        listed("stop", 5, &format!("{ours}; calc"), "untrusted"),
        // Ours, under an event it is not written for.
        listed("sessionStart", 0, &ours, "untrusted"),
    ])
    .unwrap();
    let keys: Vec<&str> = found.iter().map(|hook| hook.key.as_str()).collect();
    assert_eq!(keys, [format!("{FILE}:stop:0:0")]);
    assert_eq!(found[0].event, "Stop");
    assert_eq!(found[0].purpose, Purpose::Reporting);
}

#[test]
fn git_protection_s_hook_is_ours_too() {
    let found = read(&[listed(
        "preToolUse",
        3,
        &format!("& '{EXECUTOR}' hook --host codex"),
        "modified",
    )])
    .unwrap();
    assert_eq!(found[0].purpose, Purpose::GitProtection);
    assert!(!found[0].is_trusted);
}

#[test]
fn a_hook_listed_for_two_folders_counts_once() {
    let hook = listed("stop", 0, &stop_command(), "untrusted");
    let twice = json!({ "data": [{ "hooks": [hook] }, { "hooks": [hook] }] });
    assert_eq!(our_hooks(&twice, &own(), |_| true).unwrap().len(), 1);
}

#[test]
fn an_answer_of_another_shape_is_not_guessed_at() {
    let mut without_hash = listed("stop", 0, &stop_command(), "untrusted");
    without_hash.as_object_mut().unwrap().remove("currentHash");
    assert_eq!(read(&[without_hash]), Err(TrustProblem::UnknownAnswer));
    for answer in [json!(null), json!({}), json!({ "data": [{}] })] {
        assert_eq!(
            our_hooks(&answer, &own(), |_| true),
            Err(TrustProblem::UnknownAnswer)
        );
    }
    assert_eq!(read(&[]), Err(TrustProblem::NoneListed));
}

/// A hook a person turned off stays off: it is neither asked about nor waited for.
#[test]
fn a_trusted_hook_and_one_turned_off_do_not_wait() {
    let mut off = listed("stop", 1, &stop_command(), "untrusted");
    off["enabled"] = json!(false);
    let found = read(&[listed("stop", 0, &stop_command(), "trusted"), off]).unwrap();
    assert_eq!(found.len(), 2);
    assert!(waiting_for_trust(&found).is_empty());
    assert_eq!(check_trusted(&found[..1]), Ok(()));
    // It will not run, and trust would not change that.
    let off = check_trusted(&found).unwrap_err();
    assert_eq!(off, TrustProblem::TurnedOff(vec!["Stop".to_owned()]));
    assert!(off.text().contains("turned off"), "{}", off.text());
}

#[test]
fn only_what_the_person_saw_is_trusted() {
    let shown = read(&[listed("stop", 0, &stop_command(), "untrusted")]).unwrap();
    assert_eq!(still_the_shown_ones(&shown, &shown), Ok(shown.clone()));

    let mut changed = shown.clone();
    changed[0].hash = "sha256:other".to_owned();
    assert_eq!(
        still_the_shown_ones(&changed, &shown),
        Err(TrustProblem::Changed)
    );
    let mut moved = shown.clone();
    moved[0].key = format!("{FILE}:stop:1:0");
    assert_eq!(
        still_the_shown_ones(&moved, &shown),
        Err(TrustProblem::Changed)
    );
    // Trusted meanwhile in Codex itself: nothing is left to do, and nothing is wrong.
    let mut trusted = shown.clone();
    trusted[0].is_trusted = true;
    assert_eq!(still_the_shown_ones(&trusted, &shown), Ok(Vec::new()));
    assert_eq!(
        check_trusted(&shown),
        Err(TrustProblem::StillNotTrusted(vec!["Stop".to_owned()]))
    );
}

#[test]
fn the_requests_are_one_line_each_and_carry_codex_s_own_hash() {
    let shown = read(&[listed("stop", 0, &stop_command(), "untrusted")]).unwrap();
    let request = trust_request(3, &shown);
    assert_eq!(
        request.iter().position(|byte| *byte == b'\n'),
        Some(request.len() - 1)
    );
    let request: Value = serde_json::from_slice(&request).unwrap();
    assert_eq!(request["method"], "config/batchWrite");
    let edit = &request["params"]["edits"][0];
    assert_eq!(edit["keyPath"], "hooks.state");
    assert_eq!(edit["mergeStrategy"], "upsert");
    assert_eq!(
        edit["value"],
        json!({ format!("{FILE}:stop:0:0"): { "trusted_hash": "sha256:stop0" } })
    );
    let request: Value = serde_json::from_slice(&list_request(2, r"C:\a b")).unwrap();
    assert_eq!(request["params"]["cwds"], json!([r"C:\a b"]));
}

#[test]
fn only_the_answer_to_this_request_is_taken() {
    for other in [
        r#"{"method":"notice"}"#,
        r#"{"id":1,"result":{}}"#,
        r#"{"id":"2","result":{}}"#,
        "not json",
        "",
    ] {
        assert_eq!(answer(other.as_bytes(), 2), None, "{other}");
    }
    assert_eq!(
        answer(br#"{"id":2,"result":{"a":1}}"#, 2),
        Some(Ok(json!({ "a": 1 })))
    );
    assert_eq!(
        answer(
            br#"{"id":2,"error":{"code":-1,"message":"no such method"}}"#,
            2
        ),
        Some(Err(TrustProblem::Refused("no such method".to_owned())))
    );
}

#[test]
fn the_question_names_the_hooks_their_programs_and_the_file() {
    let found = read(&[
        listed("stop", 0, &stop_command(), "untrusted"),
        listed(
            "preToolUse",
            1,
            &format!("& '{EXECUTOR}' hook --host codex"),
            "untrusted",
        ),
    ])
    .unwrap();
    let text = question_text(&found, SENDER, EXECUTOR, FILE);
    for part in [
        "Stop",
        "PreToolUse",
        SENDER,
        EXECUTOR,
        FILE,
        "without asking",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let text = question_text(&found[..1], SENDER, EXECUTOR, FILE);
    assert!(!text.contains(EXECUTOR), "{text}");
}

#[test]
fn every_problem_says_how_to_trust_by_hand() {
    for problem in [
        TrustProblem::NoProgram,
        TrustProblem::NoAnswer,
        TrustProblem::Refused("x".to_owned()),
        TrustProblem::Changed,
    ] {
        assert!(problem.text().contains("/hooks"), "{}", problem.text());
    }
}

fn reading(folder: &str, is_default: bool, state: InstallationState) -> FolderReading {
    FolderReading {
        folder: folder.to_owned(),
        is_default,
        exists: true,
        state,
        hooks_path: format!(r"{folder}\hooks.json"),
    }
}

fn offered(folders: &[FolderReading], offer: TrustOffer) -> Vec<Section> {
    let sections = agent_sections(
        |_| folders[0].state.clone(),
        |_| folders[0].hooks_path.clone(),
        |source| {
            if source == AgentSource::Codex {
                folders.to_vec()
            } else {
                Vec::new()
            }
        },
        None,
    );
    offering_codex_trust(sections, folders, |_| offer)
}

/// Each complete row of Codex's gets the press for its own folder; Claude's rows, an incomplete
/// folder and the row that adds one get none.
#[test]
fn the_press_stands_in_codex_s_complete_rows() {
    let folders = [
        reading("/d", true, InstallationState::Unheard),
        reading("/absent", false, InstallationState::Absent),
        reading("/work", false, InstallationState::Installed),
    ];
    let sections = offered(&folders, TrustOffer::Ask);
    let trusting: Vec<(usize, usize, &Press)> = sections
        .iter()
        .enumerate()
        .flat_map(|(at, section)| {
            section
                .rows
                .iter()
                .enumerate()
                .flat_map(move |(row, shown)| {
                    shown
                        .actions
                        .iter()
                        .filter(|action| action.title == TRUST_TITLE && action.is_enabled)
                        .map(move |action| (at, row, &action.press))
                })
        })
        .collect();
    let codex = AgentSource::ALL
        .iter()
        .position(|source| *source == AgentSource::Codex)
        .unwrap();
    let press = |folder: &str| Press::TrustCodexHooks {
        folder: folder.to_owned(),
    };
    assert_eq!(
        trusting,
        [(codex, 0, &press("/d")), (codex, 2, &press("/work"))]
    );
    // What the row offered before stays.
    assert_eq!(sections[codex].rows[0].actions.len(), 2);
}

#[test]
fn a_row_says_when_codex_is_being_asked_and_when_it_trusts() {
    let folders = [reading("/d", true, InstallationState::Unheard)];
    let row = |offer| {
        offered(&folders, offer)
            .into_iter()
            .find(|section| section.title == AgentSource::Codex.shown_name())
            .unwrap()
            .rows
            .remove(0)
    };
    assert!(!row(TrustOffer::Asking).actions[0].is_enabled);
    let trusted = row(TrustOffer::Trusted);
    assert_eq!(trusted.next_step.as_deref(), Some(TRUSTED));
    assert_eq!(trusted.actions.len(), 1);
    let by_hand = row(TrustOffer::Unavailable);
    assert_eq!(by_hand.actions.len(), 1);
    assert!(by_hand.next_step.unwrap().contains("accept its prompt"));
}
