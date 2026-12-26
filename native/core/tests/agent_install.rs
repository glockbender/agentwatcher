//! The cases of `ToolingIntegrationTests`, under the same names, then the cases this side has:
//! the parts of installing that read and decide, not the disk.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::agent_install::{
    CLAUDE_PLUGIN_NAME, HookCommandForm, HookDelivery, HooksFileChange, InstallationState,
    SetupJourney, SetupStep, Unreadable, adding_our_hooks, adding_our_hooks_written_as,
    backup_name, change_codex_hooks, claude_hooks_document, claude_hooks_document_written_as,
    claude_plugin_manifest, configuration_file, hooks, installation_state, is_our_plugin_manifest,
    powershell_quoted, powershell_unquoted, read_codex_hooks_file, read_hooks_file,
    removing_our_hooks, sender_paths, shell_quoted, shell_unquoted,
};
use agent_watch_core::{AgentSource, JsonValue, Moment, RequestFacts, normalize};

const SOURCES: [AgentSource; 2] = [AgentSource::Claude, AgentSource::Codex];

fn parse(text: &str) -> JsonValue {
    serde_json::from_str(text).expect("JSON")
}

fn paths(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(event, path)| ((*event).to_owned(), (*path).to_owned()))
        .collect()
}

fn every_hook(source: AgentSource, path: &str) -> BTreeMap<String, String> {
    hooks(source)
        .into_iter()
        .map(|hook| (hook.to_owned(), path.to_owned()))
        .collect()
}

fn command(document: &JsonValue, event: &str) -> String {
    let JsonValue::Array(groups) =
        &document.as_object().unwrap()["hooks"].as_object().unwrap()[event]
    else {
        panic!("no groups for {event}");
    };
    let JsonValue::Array(entries) = &groups[0].as_object().unwrap()["hooks"] else {
        panic!("no entries for {event}");
    };
    entries[0].as_object().unwrap()["command"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn groups(document: &JsonValue, event: &str) -> Vec<JsonValue> {
    match document
        .as_object()
        .and_then(|root| root.get("hooks"))
        .and_then(JsonValue::as_object)
        .and_then(|events| events.get(event))
    {
        Some(JsonValue::Array(groups)) => groups.clone(),
        _ => Vec::new(),
    }
}

fn set<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
    names.into_iter().collect()
}

// MARK: - ToolingIntegrationTests

#[test]
fn neither_agent_is_asked_for_post_tool_use() {
    for source in SOURCES {
        assert!(!hooks(source).contains(&"PostToolUse"), "{source:?}");
    }
}

#[test]
fn claude_is_asked_when_an_mcp_server_questions_the_person() {
    let asked = hooks(AgentSource::Claude);
    assert!(asked.contains(&"Elicitation"));
    assert!(asked.contains(&"ElicitationResult"));
}

#[test]
fn the_hook_command_names_the_sender_as_one_word_for_a_shell() {
    let sender = "/Users/someone/Library/Application Support/AgentWatch/AgentWatchSend";
    let document = adding_our_hooks(
        &JsonValue::object([]),
        AgentSource::Claude,
        sender,
        &["Stop"],
    );
    assert_eq!(
        command(&document, "Stop"),
        format!("'{sender}' --source claude --event Stop")
    );
    assert_eq!(
        sender_paths(&document, AgentSource::Claude)["Stop"],
        sender,
        "and the app reads back the path, not the quotes around it"
    );
}

#[test]
fn an_unquoted_entry_from_an_earlier_version_is_still_ours() {
    let sender = "/Users/someone/Library/Application Support/AgentWatch/AgentWatchSend";
    let as_written_before = parse(&format!(
        r#"{{"hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"{sender} --source claude --event Stop"}}]}}]}}}}"#
    ));
    assert_eq!(
        sender_paths(&as_written_before, AgentSource::Claude)["Stop"],
        sender
    );
    let reinstalled = adding_our_hooks(&as_written_before, AgentSource::Claude, sender, &["Stop"]);
    assert_eq!(
        groups(&reinstalled, "Stop").len(),
        1,
        "the old entry was replaced, not joined by a second one"
    );
}

/// Every hook asked for is one the protocol accepts, with the fields a payload carries.
#[test]
fn every_hook_asked_for_is_one_the_protocol_understands() {
    let payload = JsonValue::object([
        ("session_id", JsonValue::string("a-session")),
        ("tool_use_id", JsonValue::string("a-call")),
        ("tool_name", JsonValue::string("Bash")),
        ("agent_id", JsonValue::string("a-subagent")),
    ]);
    for source in SOURCES {
        for event in hooks(source) {
            assert!(
                normalize(
                    source,
                    event,
                    &payload,
                    Moment::from_unix_seconds(0),
                    RequestFacts::default()
                )
                .is_ok(),
                "{source:?} asks for {event}, which the protocol refuses"
            );
        }
    }
}

#[test]
fn codex_is_asked_for_every_event_codex_offers_and_declines_only_on_purpose() {
    let offered = set([
        "SessionStart",
        "SessionEnd",
        "UserPromptSubmit",
        "Stop",
        "Interrupt",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "SubagentStart",
        "SubagentStop",
        "PreCompact",
        "PostCompact",
    ]);
    let declined = set(["PostToolUse"]);
    let asked = set(hooks(AgentSource::Codex));
    let listening: BTreeSet<&str> = offered.difference(&declined).copied().collect();
    assert_eq!(
        listening.difference(&asked).count(),
        0,
        "Codex reports these and nobody is listening"
    );
    assert_eq!(asked.difference(&offered).count(), 0);
    assert_eq!(asked.intersection(&declined).count(), 0);
}

/// Measured on Claude Code 2.1.293: the catalogue is the list of hook names in its executable.
#[test]
fn claude_is_asked_for_every_event_claude_offers_and_declines_only_on_purpose() {
    let offered = set([
        "SessionStart",
        "SessionEnd",
        "Setup",
        "UserPromptSubmit",
        "UserPromptExpansion",
        "Stop",
        "StopFailure",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PostToolBatch",
        "PermissionRequest",
        "PermissionDenied",
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "TeammateIdle",
        "TaskCreated",
        "TaskCompleted",
        "PreCompact",
        "PostCompact",
        "PreModelSwitch",
        "PostModelSwitch",
        "Elicitation",
        "ElicitationResult",
        "ConfigChange",
        "InstructionsLoaded",
        "CwdChanged",
        "FileChanged",
        "DirectoryAdded",
        "WorktreeCreate",
        "WorktreeRemove",
        "MessageDisplay",
    ]);
    let declined = set([
        "PostToolUse",
        "PostToolBatch",
        "MessageDisplay",
        "Notification",
        "UserPromptExpansion",
        "PreModelSwitch",
        "PostModelSwitch",
        "Setup",
        "TeammateIdle",
        "TaskCreated",
        "TaskCompleted",
        "ConfigChange",
        "InstructionsLoaded",
        "CwdChanged",
        "FileChanged",
        "DirectoryAdded",
        "WorktreeCreate",
        "WorktreeRemove",
    ]);
    let asked = set(hooks(AgentSource::Claude));
    let listening: BTreeSet<&str> = offered.difference(&declined).copied().collect();
    assert_eq!(listening.difference(&asked).count(), 0);
    assert_eq!(asked.difference(&offered).count(), 0);
    assert_eq!(asked.intersection(&declined).count(), 0);
}

fn expected_entry(event: &str) -> JsonValue {
    JsonValue::Array(vec![JsonValue::object([(
        "hooks",
        JsonValue::Array(vec![JsonValue::object([
            ("type", JsonValue::string("command")),
            (
                "command",
                JsonValue::String(format!(
                    "'/Applications/AgentWatch.app/Contents/MacOS/AgentWatchSend' --source claude --event {event}"
                )),
            ),
            ("timeout", JsonValue::Number(10.0)),
        ])]),
    )])])
}

#[test]
fn the_plugin_file_registers_each_hook_against_the_sender() {
    let document = claude_hooks_document(
        "/Applications/AgentWatch.app/Contents/MacOS/AgentWatchSend",
        &["SessionStart", "Stop"],
    );
    assert_eq!(
        document,
        JsonValue::object([(
            "hooks",
            JsonValue::object([
                ("SessionStart", expected_entry("SessionStart")),
                ("Stop", expected_entry("Stop")),
            ]),
        )])
    );
}

#[test]
fn a_hooks_document_reads_back_as_the_events_and_the_sender_they_name() {
    let document = claude_hooks_document("/A/AgentWatchSend", &["SessionStart", "Stop"]);
    assert_eq!(
        sender_paths(&document, AgentSource::Claude),
        paths(&[
            ("SessionStart", "/A/AgentWatchSend"),
            ("Stop", "/A/AgentWatchSend"),
        ])
    );
}

#[test]
fn a_hook_belonging_to_somebody_else_is_not_read() {
    let document = parse(
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"bash /Users/someone/.claude/hooks/git-guard.sh"}]}]}}"#,
    );
    assert!(sender_paths(&document, AgentSource::Claude).is_empty());
}

#[test]
fn a_configuration_with_none_of_our_entries_reads_as_not_installed() {
    assert_eq!(
        installation_state(
            &BTreeMap::new(),
            &hooks(AgentSource::Claude),
            |_| true,
            HookDelivery::Unknown
        ),
        InstallationState::Absent
    );
}

#[test]
fn every_hook_present_and_pointing_somewhere_real_reads_as_installed() {
    let hooks = hooks(AgentSource::Claude);
    assert_eq!(
        installation_state(
            &every_hook(AgentSource::Claude, "/A/AgentWatchSend"),
            &hooks,
            |_| true,
            HookDelivery::Arrived
        ),
        InstallationState::Installed
    );
}

#[test]
fn missing_hooks_are_named_in_the_order_they_are_declared() {
    let hooks = hooks(AgentSource::Claude);
    let mut paths = every_hook(AgentSource::Claude, "/A/AgentWatchSend");
    paths.remove("PreCompact");
    paths.remove("Stop");
    assert_eq!(
        installation_state(&paths, &hooks, |_| true, HookDelivery::Arrived),
        InstallationState::Incomplete {
            missing: vec!["Stop".into(), "PreCompact".into()]
        }
    );
}

#[test]
fn an_entry_naming_a_sender_that_is_gone_reads_as_stale() {
    let hooks = hooks(AgentSource::Claude);
    assert_eq!(
        installation_state(
            &every_hook(AgentSource::Claude, "/gone/AgentWatchSend"),
            &hooks,
            |_| false,
            HookDelivery::Arrived
        ),
        InstallationState::Stale {
            sender_paths: vec!["/gone/AgentWatchSend".into()]
        }
    );
}

#[test]
fn records_that_have_never_delivered_anything_do_not_read_as_working() {
    let hooks = hooks(AgentSource::Codex);
    let paths = every_hook(AgentSource::Codex, "/A/AgentWatchSend");
    assert_eq!(
        installation_state(&paths, &hooks, |_| true, HookDelivery::NothingSinceInstall),
        InstallationState::Unheard
    );
    assert_eq!(
        installation_state(&paths, &hooks, |_| true, HookDelivery::Arrived),
        InstallationState::Installed,
        "one event is all the proof needed, and it never expires"
    );
}

#[test]
fn records_this_app_never_installed_are_not_accused_of_silence() {
    let hooks = hooks(AgentSource::Codex);
    assert_eq!(
        installation_state(
            &every_hook(AgentSource::Codex, "/A/AgentWatchSend"),
            &hooks,
            |_| true,
            HookDelivery::Unknown
        ),
        InstallationState::Installed
    );
}

#[test]
fn missing_records_matter_more_than_never_having_heard_anything() {
    let hooks = hooks(AgentSource::Codex);
    let mut paths = every_hook(AgentSource::Codex, "/A/AgentWatchSend");
    paths.remove("Stop");
    assert_eq!(
        installation_state(&paths, &hooks, |_| true, HookDelivery::NothingSinceInstall),
        InstallationState::Incomplete {
            missing: vec!["Stop".into()]
        }
    );
}

#[test]
fn an_entry_for_an_event_we_no_longer_ask_for_still_reads_as_installed() {
    let hooks = hooks(AgentSource::Claude);
    let mut paths = every_hook(AgentSource::Claude, "/A/AgentWatchSend");
    paths.insert("PostToolUse".into(), "/A/AgentWatchSend".into());
    assert_eq!(
        installation_state(&paths, &hooks, |_| true, HookDelivery::Arrived),
        InstallationState::Installed
    );
}

fn our_entry(event: &str) -> String {
    format!(
        r#"{{"type":"command","command":"/old/AgentWatchSend --source claude --event {event}","timeout":3}}"#
    )
}

#[test]
fn our_own_entries_come_out_of_settings_and_nothing_else_moves() {
    let theirs = r#"{"type":"command","command":"bash ~/.claude/hooks/git-guard.sh"}"#;
    let settings = parse(&format!(
        r#"{{"model":"opus","hooks":{{"PreToolUse":[{{"hooks":[{}]}},{{"matcher":"Bash","hooks":[{theirs}]}}],"Stop":[{{"hooks":[{}]}}]}}}}"#,
        our_entry("PreToolUse"),
        our_entry("Stop")
    ));
    assert_eq!(
        removing_our_hooks(&settings, AgentSource::Claude),
        parse(&format!(
            r#"{{"model":"opus","hooks":{{"PreToolUse":[{{"matcher":"Bash","hooks":[{theirs}]}}]}}}}"#
        ))
    );
}

#[test]
fn codex_hooks_are_merged_in_beside_what_is_already_there_and_only_once() {
    let theirs = parse(r#"{"hooks":[{"type":"command","command":"say hello"}]}"#);
    let existing = JsonValue::object([(
        "hooks",
        JsonValue::object([("SessionStart", JsonValue::Array(vec![theirs.clone()]))]),
    )]);
    let once = adding_our_hooks(
        &existing,
        AgentSource::Codex,
        "/A/AgentWatchSend",
        &["SessionStart"],
    );
    let twice = adding_our_hooks(
        &once,
        AgentSource::Codex,
        "/A/AgentWatchSend",
        &["SessionStart"],
    );
    assert_eq!(
        sender_paths(&once, AgentSource::Codex),
        paths(&[("SessionStart", "/A/AgentWatchSend")])
    );
    assert_eq!(
        twice, once,
        "installing twice must leave what installing once left"
    );
    assert!(groups(&once, "SessionStart").contains(&theirs));
}

#[test]
fn our_entries_go_after_somebody_elses_so_theirs_never_moves() {
    let theirs = parse(r#"{"hooks":[{"type":"command","command":"plannotate"}]}"#);
    let existing = JsonValue::object([(
        "hooks",
        JsonValue::object([("Stop", JsonValue::Array(vec![theirs.clone()]))]),
    )]);
    let installed = adding_our_hooks(
        &existing,
        AgentSource::Codex,
        "/A/AgentWatchSend",
        &["Stop"],
    );
    assert_eq!(groups(&installed, "Stop").first(), Some(&theirs));
    assert_eq!(groups(&installed, "Stop").len(), 2);
    assert_eq!(
        removing_our_hooks(&installed, AgentSource::Codex),
        existing,
        "and removal must put the file back exactly, index for index"
    );
}

#[test]
fn only_a_whole_installation_offers_to_be_removed() {
    assert!(InstallationState::Absent.wants_installing());
    assert!(
        InstallationState::Incomplete {
            missing: vec!["Stop".into()]
        }
        .wants_installing()
    );
    assert!(
        InstallationState::Stale {
            sender_paths: vec!["/gone".into()]
        }
        .wants_installing()
    );
    assert!(!InstallationState::Installed.wants_installing());
}

// MARK: - The setup guide

#[test]
fn choose_back_and_choose_another_agent() {
    let mut journey = SetupJourney::new();
    assert_eq!(journey.step(), SetupStep::Choose);
    journey.choose(AgentSource::Claude);
    assert_eq!(journey.step(), SetupStep::Connect);
    journey.back();
    journey.choose(AgentSource::Codex);
    assert_eq!(journey.source(), Some(AgentSource::Codex));
    assert_eq!(journey.step(), SetupStep::Connect);
}

#[test]
fn only_complete_hooks_permit_verification() {
    for hooks in [
        InstallationState::Absent,
        InstallationState::Incomplete {
            missing: vec!["Stop".into()],
        },
        InstallationState::Stale {
            sender_paths: vec!["gone".into()],
        },
        InstallationState::Unreadable,
    ] {
        let mut journey = SetupJourney::new();
        journey.choose(AgentSource::Claude);
        journey.continue_to_verification(&hooks);
        assert_eq!(journey.step(), SetupStep::Connect, "{hooks:?}");
    }
    for hooks in [InstallationState::Unheard, InstallationState::Installed] {
        let mut journey = SetupJourney::new();
        journey.choose(AgentSource::Codex);
        journey.continue_to_verification(&hooks);
        assert_eq!(journey.step(), SetupStep::Verify, "{hooks:?}");
    }
}

#[test]
fn delivery_cannot_skip_choice_or_connection() {
    let mut journey = SetupJourney::new();
    journey.continue_to_verification(&InstallationState::Installed);
    journey.observe(&InstallationState::Installed, true);
    assert_eq!(journey.step(), SetupStep::Choose);
    journey.choose(AgentSource::Claude);
    journey.observe(&InstallationState::Installed, true);
    assert_eq!(journey.step(), SetupStep::Connect);
}

#[test]
fn ready_requires_both_complete_installation_and_delivery() {
    let mut journey = SetupJourney::new();
    journey.choose(AgentSource::Codex);
    journey.continue_to_verification(&InstallationState::Unheard);
    journey.observe(&InstallationState::Unheard, false);
    assert_eq!(journey.step(), SetupStep::Verify);
    journey.observe(&InstallationState::Installed, false);
    assert_eq!(journey.step(), SetupStep::Verify);
    journey.observe(
        &InstallationState::Incomplete {
            missing: vec!["Stop".into()],
        },
        true,
    );
    assert_eq!(journey.step(), SetupStep::Verify);
    journey.observe(&InstallationState::Installed, true);
    assert_eq!(journey.step(), SetupStep::Ready);
    journey.observe(&InstallationState::Absent, true);
    assert_eq!(journey.step(), SetupStep::Verify);
    journey.back();
    assert_eq!(journey.step(), SetupStep::Connect);
}

#[test]
fn restart_forgets_only_navigation() {
    let mut journey = SetupJourney::new();
    journey.choose(AgentSource::Claude);
    journey.continue_to_verification(&InstallationState::Installed);
    journey.observe(&InstallationState::Installed, true);
    journey.back();
    assert_eq!(journey.step(), SetupStep::Connect);
    journey = SetupJourney::default();
    assert_eq!(journey.step(), SetupStep::Choose);
    assert_eq!(journey.source(), None);
}

// MARK: - Cases this side has

/// Swift's `removingAgentWatchHooks` takes the key away rather than leave `"hooks": {}`.
#[test]
fn removing_the_last_entry_takes_the_hooks_key_away() {
    let settings = parse(&format!(
        r#"{{"model":"opus","hooks":{{"Stop":[{{"hooks":[{}]}}]}}}}"#,
        our_entry("Stop")
    ));
    assert_eq!(
        removing_our_hooks(&settings, AgentSource::Claude),
        parse(r#"{"model":"opus"}"#)
    );
}

/// Back from connecting is back to the choice, and only connecting leads on to verification:
/// not the choice an agent was already picked in, nor a step past it.
#[test]
fn the_guide_moves_on_to_verification_only_from_connecting() {
    let mut journey = SetupJourney::new();
    journey.choose(AgentSource::Claude);
    journey.back();
    assert_eq!(journey.step(), SetupStep::Choose);
    assert_eq!(journey.source(), Some(AgentSource::Claude));
    journey.continue_to_verification(&InstallationState::Installed);
    assert_eq!(journey.step(), SetupStep::Choose);
    journey.back();
    assert_eq!(journey.step(), SetupStep::Choose);

    journey.choose(AgentSource::Claude);
    journey.continue_to_verification(&InstallationState::Installed);
    journey.observe(&InstallationState::Installed, true);
    assert_eq!(journey.step(), SetupStep::Ready);
    journey.continue_to_verification(&InstallationState::Installed);
    assert_eq!(journey.step(), SetupStep::Ready);
}

/// A home directory really can be called `O'Brien`.
#[test]
fn a_single_quote_survives_the_trip_through_a_shell_word() {
    for value in ["/Users/O'Brien/AgentWatchSend", "'", "''", "plain", ""] {
        assert_eq!(shell_unquoted(&shell_quoted(value)), value, "{value:?}");
    }
    assert_eq!(shell_quoted("/O'B"), r"'/O'\''B'");
    // One quote alone is not a quoted word.
    assert_eq!(shell_unquoted("'"), "'");
    assert_eq!(shell_unquoted("'half"), "'half");
}

/// For Codex a group of ours with somebody else's after it stays, emptied, so theirs keeps
/// its index and its trust; for Claude, and with nothing after it, it goes.
#[test]
fn an_emptied_group_stays_only_where_codex_counts_places() {
    let theirs = r#"{"hooks":[{"type":"command","command":"theirs"}]}"#;
    let ours = |source: &str| {
        format!(
            r#"{{"hooks":[{{"type":"command","command":"/A/AgentWatchSend --source {source} --event Stop"}}]}}"#
        )
    };
    let codex = parse(&format!(
        r#"{{"hooks":{{"Stop":[{},{theirs},{}]}}}}"#,
        ours("codex"),
        ours("codex")
    ));
    assert_eq!(
        removing_our_hooks(&codex, AgentSource::Codex),
        parse(&format!(
            r#"{{"hooks":{{"Stop":[{{"hooks":[]}},{theirs}]}}}}"#
        ))
    );
    let claude = parse(&format!(
        r#"{{"hooks":{{"Stop":[{},{theirs},{}]}}}}"#,
        ours("claude"),
        ours("claude")
    ));
    assert_eq!(
        removing_our_hooks(&claude, AgentSource::Claude),
        parse(&format!(r#"{{"hooks":{{"Stop":[{theirs}]}}}}"#))
    );
}

/// Codex remembers the trust of a hook by its place, so an install again or a repair writes ours
/// where it stood: moved to the end, it would have to be approved once more.
#[test]
fn our_group_is_written_again_where_it_stands() {
    let theirs = r#"{"hooks":[{"type":"command","command":"theirs"}]}"#;
    for source in SOURCES {
        let ours = |sender: &str| {
            let alone = adding_our_hooks(&parse("{}"), source, sender, &["Stop"]);
            groups(&alone, "Stop")[0].clone()
        };
        let around = |group: JsonValue| {
            JsonValue::object([(
                "hooks",
                JsonValue::object([(
                    "Stop",
                    JsonValue::Array(vec![parse(theirs), group, parse(theirs)]),
                )]),
            )])
        };
        let stands = around(ours("/A/AgentWatchSend"));
        assert_eq!(
            adding_our_hooks(&stands, source, "/A/AgentWatchSend", &["Stop"]),
            stands,
            "{source:?}"
        );
        assert_eq!(
            adding_our_hooks(&stands, source, "/B/AgentWatchSend", &["Stop"]),
            around(ours("/B/AgentWatchSend")),
            "{source:?}"
        );
    }
}

/// Removed and installed again, ours comes back to the place its removal left empty.
#[test]
fn an_install_after_a_removal_returns_to_the_same_place_for_codex() {
    let theirs = r#"{"hooks":[{"type":"command","command":"theirs"}]}"#;
    let install = |document: &JsonValue| {
        adding_our_hooks(document, AgentSource::Codex, "/A/AgentWatchSend", &["Stop"])
    };
    let alone = groups(&install(&parse("{}")), "Stop")[0].clone();
    let installed = JsonValue::object([(
        "hooks",
        JsonValue::object([("Stop", JsonValue::Array(vec![alone, parse(theirs)]))]),
    )]);
    let removed = removing_our_hooks(&installed, AgentSource::Codex);
    assert_eq!(groups(&removed, "Stop")[0], parse(r#"{"hooks":[]}"#));
    assert_eq!(install(&removed), installed);

    // A group with a matcher runs its hooks for some tools only: ours would miss the others.
    let narrow = parse(r#"{"hooks":{"Stop":[{"matcher":"Bash","hooks":[]}]}}"#);
    let installed = install(&narrow);
    assert_eq!(groups(&installed, "Stop").len(), 2);
    assert_eq!(removing_our_hooks(&installed, AgentSource::Codex), narrow);
}

/// Two entries of ours, one in a group a person narrowed: one is left, in the plain group's place.
#[test]
fn what_is_left_of_several_of_ours_is_one_in_the_first_plain_place() {
    let sender = "'/A/AgentWatchSend' --source codex --event Stop";
    let entry = format!(r#"{{"type":"command","command":"{sender}"}}"#);
    let document = parse(&format!(
        r#"{{"hooks":{{"Stop":[{{"matcher":"x","hooks":[{entry}]}},{{"hooks":[{entry}]}},{{"hooks":[{{"type":"command","command":"theirs"}}]}},{{"hooks":[{entry}]}}]}}}}"#
    ));
    let written = adding_our_hooks(
        &document,
        AgentSource::Codex,
        "/A/AgentWatchSend",
        &["Stop"],
    );
    let after = groups(&written, "Stop");
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], parse(r#"{"matcher":"x","hooks":[]}"#));
    assert_eq!(
        sender_paths(&written, AgentSource::Codex),
        paths(&[("Stop", "/A/AgentWatchSend")])
    );
    assert_eq!(
        sender_paths(
            &JsonValue::object([(
                "hooks",
                JsonValue::object([("Stop", JsonValue::Array(vec![after[1].clone()]))])
            )]),
            AgentSource::Codex
        ),
        paths(&[("Stop", "/A/AgentWatchSend")])
    );
}

/// The place matters to Codex alone. Claude's file keeps an empty group of somebody else's.
#[test]
fn an_empty_group_is_filled_for_codex_only_and_the_first_one() {
    let two = parse(r#"{"hooks":{"Stop":[{"hooks":[]},{"hooks":[]}]}}"#);
    let install = |source| {
        groups(
            &adding_our_hooks(&two, source, "/A/AgentWatchSend", &["Stop"]),
            "Stop",
        )
    };
    let empty = parse(r#"{"hooks":[]}"#);
    let codex = install(AgentSource::Codex);
    assert_eq!(codex.len(), 2);
    assert_ne!(codex[0], empty);
    assert_eq!(codex[1], empty);
    let claude = install(AgentSource::Claude);
    assert_eq!(claude.len(), 3);
    assert_eq!(claude[..2], [empty.clone(), empty]);
}

/// Up to 0.9.0 an install after a removal went to the end and left the empty group. An update
/// leaves it there, where Codex trusts it.
#[test]
fn what_an_earlier_version_wrote_after_a_removal_is_not_moved() {
    let install = |document: &JsonValue| {
        adding_our_hooks(document, AgentSource::Codex, "/A/AgentWatchSend", &["Stop"])
    };
    let ours = groups(&install(&parse("{}")), "Stop")[0].clone();
    let earlier = JsonValue::object([(
        "hooks",
        JsonValue::object([(
            "Stop",
            JsonValue::Array(vec![parse(r#"{"hooks":[]}"#), ours]),
        )]),
    )]);
    assert_eq!(install(&earlier), earlier);
}

/// An event this version no longer listens to loses its hook, though it stood in a plain group.
#[test]
fn a_hook_of_an_event_no_longer_wanted_goes() {
    for source in SOURCES {
        let install = |document: &JsonValue, events: &[&str]| {
            adding_our_hooks(document, source, "/A/AgentWatchSend", events)
        };
        let before = install(&parse("{}"), &["Stop", "SessionStart"]);
        assert_eq!(
            install(&before, &["Stop"]),
            install(&parse("{}"), &["Stop"]),
            "{source:?}"
        );
    }
}

/// The emptied second group is not filled while the first stands, so another install is quiet.
#[test]
fn a_second_plain_group_of_ours_is_emptied_once_and_stays_so() {
    let theirs = r#"{"hooks":[{"type":"command","command":"theirs"}]}"#;
    let install = |document: &JsonValue| {
        adding_our_hooks(document, AgentSource::Codex, "/A/AgentWatchSend", &["Stop"])
    };
    let ours = groups(&install(&parse("{}")), "Stop")[0].clone();
    let twice = JsonValue::object([(
        "hooks",
        JsonValue::object([(
            "Stop",
            JsonValue::Array(vec![ours.clone(), ours.clone(), parse(theirs)]),
        )]),
    )]);
    let once = install(&twice);
    assert_eq!(
        groups(&once, "Stop"),
        [ours, parse(r#"{"hooks":[]}"#), parse(theirs)]
    );
    assert_eq!(install(&once), once);
}

/// What is not the shape the app writes is somebody else's, and stays as it is.
#[test]
fn what_removal_cannot_recognise_it_leaves_alone() {
    let document = parse(
        r#"{"hooks":{"Stop":"not a list","PreToolUse":[{"hooks":[]},"a word",{"matcher":"x"},{"hooks":[{"type":"command"},7]}]}}"#,
    );
    assert_eq!(removing_our_hooks(&document, AgentSource::Codex), document);
    assert_eq!(removing_our_hooks(&document, AgentSource::Claude), document);
    for unchanged in [r#"{"hooks":[]}"#, "[1]", r#""text""#, r#"{"model":"x"}"#] {
        let document = parse(unchanged);
        assert_eq!(
            removing_our_hooks(&document, AgentSource::Codex),
            document,
            "{unchanged}"
        );
    }
    // A document that is not an object gets nothing added either.
    let list = parse("[1]");
    assert_eq!(
        adding_our_hooks(&list, AgentSource::Codex, "/A", &["Stop"]),
        list
    );
}

/// An entry is the app's only for the agent and the event its command names.
#[test]
fn an_entry_is_ours_only_for_its_own_agent_and_event() {
    let document = parse(
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"'/A' --source claude --event Stop"},{"type":"command","command":"'/A' --source claude --event SessionStart"}]}]}}"#,
    );
    assert!(sender_paths(&document, AgentSource::Codex).is_empty());
    assert_eq!(removing_our_hooks(&document, AgentSource::Codex), document);
    assert_eq!(
        sender_paths(&document, AgentSource::Claude),
        paths(&[("Stop", "/A")])
    );
    assert_eq!(
        removing_our_hooks(&document, AgentSource::Claude),
        parse(
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"'/A' --source claude --event SessionStart"}]}]}}"#
        )
    );
}

/// A sender that moved is rewritten, not joined by a second entry; and the last of two
/// entries of ours for one event is the one read.
#[test]
fn a_reinstall_after_the_sender_moved_rewrites_the_path() {
    let old = claude_hooks_document("/old/AgentWatchSend", &["Stop"]);
    let new = adding_our_hooks(&old, AgentSource::Claude, "/new/AgentWatchSend", &["Stop"]);
    assert_eq!(groups(&new, "Stop").len(), 1);
    assert_eq!(
        sender_paths(&new, AgentSource::Claude),
        paths(&[("Stop", "/new/AgentWatchSend")])
    );
    let both = parse(
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"/first --source claude --event Stop"},{"command":"/second --source claude --event Stop"}]}]}}"#,
    );
    assert_eq!(
        sender_paths(&both, AgentSource::Claude),
        paths(&[("Stop", "/second")])
    );
}

/// Each sender that is gone is named once, in order, and a gone sender is reported ahead of
/// missing hooks.
#[test]
fn a_stale_installation_names_each_gone_sender_once() {
    let hooks = hooks(AgentSource::Claude);
    let mut paths = every_hook(AgentSource::Claude, "/b/gone");
    paths.insert("Stop".into(), "/a/gone".into());
    paths.insert("SessionStart".into(), "/here".into());
    paths.remove("PreCompact");
    assert_eq!(
        installation_state(
            &paths,
            &hooks,
            |path| path == "/here",
            HookDelivery::Arrived
        ),
        InstallationState::Stale {
            sender_paths: vec!["/a/gone".into(), "/b/gone".into()]
        }
    );
    assert!(!InstallationState::Unheard.wants_installing());
    assert!(!InstallationState::Unreadable.wants_installing());
}

/// Codex's file is changed only when it reads as a file Codex itself reads.
#[test]
fn a_codex_file_in_a_shape_codex_does_not_read_is_never_written() {
    assert_eq!(read_codex_hooks_file(None), Ok(None));
    for unreadable in [
        "{",
        "[]",
        r#""text""#,
        r#"{"hooks":[]}"#,
        r#"{"hooks":{"Stop":{}}}"#,
        r#"{"hooks":{"SessionStart":"x"}}"#,
    ] {
        assert_eq!(
            read_codex_hooks_file(Some(unreadable.as_bytes())),
            Err(Unreadable),
            "{unreadable}"
        );
    }
    // An event the app does not ask Codex for is not the app's to judge.
    for readable in [
        "{}",
        r#"{"model":1}"#,
        r#"{"hooks":{}}"#,
        r#"{"hooks":{"PostToolUse":"x"}}"#,
    ] {
        assert!(
            read_codex_hooks_file(Some(readable.as_bytes())).is_ok(),
            "{readable}"
        );
    }
    // Claude's plugin file is the app's own: any JSON is read, and only JSON.
    assert_eq!(read_hooks_file(Some(b"[1]")), Ok(Some(parse("[1]"))));
    assert_eq!(read_hooks_file(Some(b"{,}")), Err(Unreadable));
    assert_eq!(read_hooks_file(None), Ok(None));
}

/// A file that already says it is not written and not copied; a file that is not there is
/// written without a copy; anybody's existing file is copied first.
#[test]
fn a_change_writes_only_what_differs_and_copies_what_was_there() {
    let install = |document: &JsonValue| {
        adding_our_hooks(document, AgentSource::Codex, "/A/AgentWatchSend", &["Stop"])
    };
    let HooksFileChange::Write { document, back_up } = change_codex_hooks(None, install).unwrap()
    else {
        panic!("nothing written");
    };
    assert!(!back_up);
    let written = configuration_file(&document).unwrap();
    assert_eq!(
        change_codex_hooks(Some(&written), install),
        Ok(HooksFileChange::Unchanged)
    );
    let theirs = br#"{"hooks":{"Stop":[{"hooks":[{"command":"theirs"}]}]}}"#;
    assert!(matches!(
        change_codex_hooks(Some(theirs), install),
        Ok(HooksFileChange::Write { back_up: true, .. })
    ));
    assert_eq!(change_codex_hooks(Some(b"{"), install), Err(Unreadable));
    // Removing from a file with nothing of ours changes nothing.
    assert_eq!(
        change_codex_hooks(Some(theirs), |document| removing_our_hooks(
            document,
            AgentSource::Codex
        )),
        Ok(HooksFileChange::Unchanged)
    );
}

/// Some editors on Windows write a byte order mark before a file's text. The document after it is
/// read as it stands.
#[test]
fn a_file_an_editor_marked_as_utf_8_is_read() {
    let marked = |text: &str| [b"\xEF\xBB\xBF", text.as_bytes()].concat();
    let document = r#"{"hooks":{"Stop":[]}}"#;
    let plain = read_hooks_file(Some(document.as_bytes()));
    assert!(matches!(plain, Ok(Some(_))));
    assert_eq!(read_hooks_file(Some(&marked(document))), plain);
    let manifest = format!(r#"{{"name":"{CLAUDE_PLUGIN_NAME}"}}"#);
    assert!(is_our_plugin_manifest(&marked(&manifest)));
}

#[test]
fn only_the_installers_manifest_proves_the_folder_is_ours() {
    let ours = configuration_file(&claude_plugin_manifest()).unwrap();
    assert!(is_our_plugin_manifest(&ours));
    assert!(is_our_plugin_manifest(br#"{"name":"agent-watch"}"#));
    for not_ours in [
        &br#"{"name":"agent-watch-2"}"#[..],
        br#"{"name":["agent-watch"]}"#,
        br#"["agent-watch"]"#,
        b"",
        b"{",
    ] {
        assert!(!is_our_plugin_manifest(not_ours));
    }
    assert_eq!(CLAUDE_PLUGIN_NAME, "agent-watch");
}

/// The form the Swift encoder writes with `.prettyPrinted` and `.sortedKeys`.
#[test]
fn a_configuration_is_written_as_the_swift_app_writes_it() {
    let document = JsonValue::object([
        ("b", JsonValue::Array(vec![JsonValue::Number(3.0)])),
        ("a", JsonValue::string("/x/y")),
    ]);
    assert_eq!(
        String::from_utf8(configuration_file(&document).unwrap()).unwrap(),
        "{\n  \"a\" : \"\\/x\\/y\",\n  \"b\" : [\n    3\n  ]\n}"
    );
    assert_eq!(
        String::from_utf8(configuration_file(&parse(r#"{"a":{},"b":[[]]}"#)).unwrap()).unwrap(),
        "{\n  \"a\" : {\n\n  },\n  \"b\" : [\n    [\n\n    ]\n  ]\n}"
    );
    assert_eq!(configuration_file(&parse("{}")), Some(b"{\n\n}".to_vec()));
    assert_eq!(configuration_file(&JsonValue::Number(f64::NAN)), None);
    let written = configuration_file(&claude_hooks_document("/A B/S", &["Stop"])).unwrap();
    assert_eq!(
        serde_json::from_slice::<JsonValue>(&written).unwrap(),
        claude_hooks_document("/A B/S", &["Stop"])
    );
}

#[test]
fn a_backup_is_named_by_its_second_in_utc_and_its_attempt() {
    let moment = Moment::from_unix_nanoseconds(1_796_610_449_900_000_000);
    assert_eq!(
        backup_name("hooks.json", moment, 1).as_deref(),
        Some("hooks.json.agentwatch-backup-2026-12-07T02-27-29Z")
    );
    assert_eq!(
        backup_name("hooks.json", moment, 2).as_deref(),
        Some("hooks.json.agentwatch-backup-2026-12-07T02-27-29Z-2")
    );
    // What `ISO8601DateFormatter` wrote for these moments on a Mac: the nearest millisecond, a
    // tie going up, and then the second it falls in.
    let base = 1_796_610_449_000_000_000;
    for (nanoseconds, stamp) in [
        (base + 499_400_000, "2026-12-07T02-27-29Z"),
        (base + 499_500_000, "2026-12-07T02-27-29Z"),
        (base + 999_400_000, "2026-12-07T02-27-29Z"),
        (base + 999_500_000, "2026-12-07T02-27-30Z"),
        (base + 999_600_000, "2026-12-07T02-27-30Z"),
        (base + 999_999_999, "2026-12-07T02-27-30Z"),
        (-400_000, "1970-01-01T00-00-00Z"),
        (-500_000, "1970-01-01T00-00-00Z"),
        (-600_000, "1969-12-31T23-59-59Z"),
        (-499_500_000, "1969-12-31T23-59-59Z"),
        (-999_500_000, "1969-12-31T23-59-59Z"),
        (-1_000_400_000, "1969-12-31T23-59-59Z"),
    ] {
        assert_eq!(
            backup_name("f", Moment::from_unix_nanoseconds(nanoseconds), 1),
            Some(format!("f.agentwatch-backup-{stamp}")),
            "{nanoseconds}"
        );
    }
    for (seconds, stamp) in [
        (0, "1970-01-01T00-00-00Z"),
        (-1, "1969-12-31T23-59-59Z"),
        (951_782_400, "2000-02-29T00-00-00Z"),
        (951_868_800, "2000-03-01T00-00-00Z"),
        (1_709_164_799, "2024-02-28T23-59-59Z"),
        (4_107_542_400, "2100-03-01T00-00-00Z"),
    ] {
        assert_eq!(
            backup_name("f", Moment::from_unix_seconds(seconds), 1),
            Some(format!("f.agentwatch-backup-{stamp}")),
            "{seconds}"
        );
    }
}

fn install_fixture(name: &str) -> Vec<u8> {
    let path = support::fixture("Install").join(name);
    std::fs::read(path).expect("a fixture")
}

/// The files the Swift app's installer wrote on macOS 27.2 with the sender at
/// `/A/AgentWatchSend` and every hook: the plugin's manifest and `hooks.json`, and Codex's
/// `hooks.json` before and after installing over somebody else's, with an empty group, an empty
/// object and an empty list in it. This side writes the same bytes, but for the empty group: Swift
/// left it, and it is filled since.
#[test]
fn the_files_the_swift_installer_wrote_are_the_ones_this_side_writes() {
    let sender = "/A/AgentWatchSend";
    let codex = change_codex_hooks(
        Some(&install_fixture("codex-hooks-before.json")),
        |document| {
            adding_our_hooks(
                document,
                AgentSource::Codex,
                sender,
                &hooks(AgentSource::Codex),
            )
        },
    );
    let Ok(HooksFileChange::Write { document, back_up }) = codex else {
        panic!("Codex's file is written: {codex:?}");
    };
    assert!(back_up, "the file was there, and it is not ours");
    for (name, bytes) in [
        (
            "claude-plugin-manifest.json",
            configuration_file(&claude_plugin_manifest()),
        ),
        (
            "claude-plugin-hooks.json",
            configuration_file(&claude_hooks_document(sender, &hooks(AgentSource::Claude))),
        ),
        ("codex-hooks-after.json", configuration_file(&document)),
    ] {
        assert_eq!(
            String::from_utf8(bytes.expect("a file")).unwrap(),
            String::from_utf8(install_fixture(name)).unwrap(),
            "{name}"
        );
    }
}

// MARK: - The forms of a hook command on Windows

/// A sender where a Windows installer may put it: a space, and an account called `O'Brien` or
/// `O’Brien`, which PowerShell reads as a quote too.
const WINDOWS_SENDER: &str =
    r"C:\Users\O'Brien O’Neil\AppData\Local\Agent Watch\agent-watch-send.exe";

fn entry(document: &JsonValue, event: &str) -> BTreeMap<String, JsonValue> {
    let JsonValue::Array(groups) =
        &document.as_object().unwrap()["hooks"].as_object().unwrap()[event]
    else {
        panic!("no groups for {event}");
    };
    let JsonValue::Array(entries) = &groups[0].as_object().unwrap()["hooks"] else {
        panic!("no entries for {event}");
    };
    assert_eq!(entries.len(), 1, "{event}");
    entries[0].as_object().unwrap().clone()
}

/// Claude Code on Windows runs a hook in Git Bash, where a path through `\` loses its separators;
/// with `args` it runs the program with no shell. No `onFailure`: a sender that fails lets the
/// action through, as monitoring must.
#[test]
fn a_claude_entry_on_windows_is_the_sender_and_its_words_apart() {
    let document = claude_hooks_document_written_as(
        WINDOWS_SENDER,
        &["Stop"],
        HookCommandForm::ProgramAndArguments,
    );
    let written = entry(&document, "Stop");
    assert_eq!(
        written.keys().map(String::as_str).collect::<Vec<_>>(),
        ["args", "command", "timeout", "type"]
    );
    assert_eq!(written["command"].as_str(), Some(WINDOWS_SENDER));
    assert_eq!(
        written["args"],
        parse(r#"["--source","claude","--event","Stop"]"#)
    );
    assert_eq!(
        sender_paths(&document, AgentSource::Claude),
        paths(&[("Stop", WINDOWS_SENDER)])
    );
}

/// Codex on Windows runs a hook's command in Windows PowerShell.
#[test]
fn a_codex_entry_on_windows_is_a_powershell_call() {
    let document = adding_our_hooks_written_as(
        &JsonValue::object([]),
        AgentSource::Codex,
        WINDOWS_SENDER,
        &["Stop"],
        HookCommandForm::PowerShellCall,
    );
    assert_eq!(
        command(&document, "Stop"),
        r"& 'C:\Users\O''Brien O’’Neil\AppData\Local\Agent Watch\agent-watch-send.exe' --source codex --event Stop"
    );
    assert!(!entry(&document, "Stop").contains_key("args"));
    assert_eq!(
        sender_paths(&document, AgentSource::Codex),
        paths(&[("Stop", WINDOWS_SENDER)])
    );
}

/// A file written in one form and installed again in another holds one entry per event, and
/// removing takes out every form.
#[test]
fn an_entry_of_any_form_is_ours_whatever_form_is_written() {
    let forms = [
        HookCommandForm::PosixShell,
        HookCommandForm::ProgramAndArguments,
        HookCommandForm::PowerShellCall,
    ];
    for source in SOURCES {
        for before in forms {
            for after in forms {
                let first = adding_our_hooks_written_as(
                    &JsonValue::object([]),
                    source,
                    WINDOWS_SENDER,
                    &hooks(source),
                    before,
                );
                let again = adding_our_hooks_written_as(
                    &first,
                    source,
                    r"D:\moved\agent-watch-send.exe",
                    &hooks(source),
                    after,
                );
                assert_eq!(
                    sender_paths(&again, source),
                    every_hook(source, r"D:\moved\agent-watch-send.exe"),
                    "{source:?} {before:?} then {after:?}"
                );
                for event in hooks(source) {
                    assert_eq!(groups(&again, event).len(), 1, "{source:?} {event}");
                }
                assert_eq!(
                    removing_our_hooks(&again, source),
                    parse("{}"),
                    "{source:?} {before:?} then {after:?}"
                );
            }
        }
    }
}

/// An entry that looks like ours and is not is left alone.
#[test]
fn an_entry_that_only_looks_like_ours_is_somebody_elses() {
    for theirs in [
        r#"{"type":"command","command":"C:\\S.exe","args":["--source","claude","--event","Stop","--more"]}"#,
        r#"{"type":"command","command":"C:\\S.exe","args":["--source","claude","--event","Start"]}"#,
        r#"{"type":"command","command":"C:\\S.exe","args":"--source claude --event Stop"}"#,
        r#"{"type":"command","command":"","args":["--source","claude","--event","Stop"]}"#,
        r#"{"type":"command","command":"C:\\S.exe --source claude --event Stop","args":[]}"#,
        r#"{"type":"command","command":"& C:\\S.exe --source claude --event Stop"}"#,
        r#"{"type":"command","command":"& 'C:\\O'B\\S.exe' --source claude --event Stop"}"#,
    ] {
        let document = parse(&format!(
            r#"{{"hooks":{{"Stop":[{{"hooks":[{theirs}]}}]}}}}"#
        ));
        assert!(
            sender_paths(&document, AgentSource::Claude).is_empty(),
            "{theirs}"
        );
        assert_eq!(
            removing_our_hooks(&document, AgentSource::Claude),
            document,
            "{theirs}"
        );
    }
}

/// What Windows PowerShell 5.1 reads from a doubled typographic quote is one quote (Measured on
/// Windows 10.0.22621).
#[test]
fn every_quote_powershell_reads_survives_the_trip_through_its_word() {
    for value in [WINDOWS_SENDER, "'", "’‘‚‛", "a''b", "plain", ""] {
        assert_eq!(
            powershell_unquoted(&powershell_quoted(value)).as_deref(),
            Some(value),
            "{value:?}"
        );
    }
    assert_eq!(powershell_quoted("a'b’c"), "'a''b’’c'");
    for not_a_word in ["'", "'a'b'", "a", "'a’b'", "'half"] {
        assert_eq!(powershell_unquoted(not_a_word), None, "{not_a_word:?}");
    }
}

/// The file the app writes keeps a path through `\` as it is.
#[test]
fn a_windows_path_comes_back_out_of_the_written_file() {
    for form in [
        HookCommandForm::ProgramAndArguments,
        HookCommandForm::PowerShellCall,
    ] {
        let document = claude_hooks_document_written_as(WINDOWS_SENDER, &["Stop"], form);
        let bytes = configuration_file(&document).expect("a file");
        let read = read_hooks_file(Some(&bytes)).unwrap().unwrap();
        assert_eq!(read, document, "{form:?}");
        assert_eq!(
            sender_paths(&read, AgentSource::Claude),
            paths(&[("Stop", WINDOWS_SENDER)]),
            "{form:?}"
        );
    }
}

/// A fraction below `1e-4` and minus zero as `JSONEncoder` writes them (measured on macOS 27.2).
#[test]
fn small_fractions_and_minus_zero_are_written_as_swift_writes_them() {
    let cases = [
        ("1e-05", 1e-5),
        ("-2.5e-07", -2.5e-7),
        ("5e-324", 5e-324),
        ("9.999999999999999e-05", 9.999_999_999_999_999e-5),
        ("0.0001", 1e-4),
        ("0.00012", 1.2e-4),
        ("-0", -0.0),
        ("0", 0.0),
        ("1e+21", 1e21),
    ];
    for (expected, number) in cases {
        let written =
            configuration_file(&JsonValue::Array(vec![JsonValue::Number(number)])).unwrap();
        assert_eq!(
            String::from_utf8(written).unwrap(),
            format!("[\n  {expected}\n]"),
            "{number:e}"
        );
    }
}
