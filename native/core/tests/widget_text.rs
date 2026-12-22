//! What a row of the widget says.
//!
//! The cases named as in Swift are `RowPartTextTests`, the row's half of `HUDStatusTextTests`
//! and `BackgroundWorkRowTests`, and one case of `DiscoveredProcessRowTests`. Where a Swift case
//! asks the whole hover card whether it holds a text, the case here asks whether the card holds
//! it as a whole line. The cases after them exist only here.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::widget_card::hover_card_text;
use agent_watch_core::widget_row::{ContextStyle, ModelStyle, NameStyle};
use agent_watch_core::widget_row::{RowLayout, RowLayoutChange, RowPart};
use agent_watch_core::widget_text::{
    COUNTER_ORDER, ClockText, NO_NAME_MARK, NO_NAME_YET, activities_text, activity_counts,
    activity_name, background_work_text, compact_elapsed, compact_elapsed_between, counter_text,
    row_name, row_part_text, short_usage_changes_at, thread_text, usage_text, widget_context_text,
};
use agent_watch_core::{
    ActivityKind, AgentSource, AgentUsageLimits, AwaitedDialog, BackgroundWorkKind,
    DiscoveredAgentProcess, EventEnvelope, HookIngressRequest, JsonValue, Moment, SessionActivity,
    SessionClientKind, SessionContextTelemetry, SessionMode, SessionPhase, SessionSnapshot,
    SessionStateEngine, SessionThreadKind, UsageWindow, UserInputRequestKind, normalize_request,
};
use support::{ingest, moment, session};

fn now() -> Moment {
    moment(1_000_000)
}

fn start() -> Moment {
    moment(3_000)
}

fn claude(phase: SessionPhase) -> SessionSnapshot {
    session(AgentSource::Claude, SessionMode::Unknown, phase, start())
}

fn codex(phase: SessionPhase) -> SessionSnapshot {
    session(AgentSource::Codex, SessionMode::Unknown, phase, start())
}

fn activity(id: &str, kind: ActivityKind) -> SessionActivity {
    SessionActivity::new(id, kind, start())
}

fn background_call(id: &str) -> SessionActivity {
    SessionActivity {
        outlives_turn: true,
        outlives_its_call: true,
        ..activity(id, ActivityKind::BackgroundTask)
    }
}

fn kinds(counts: &[(ActivityKind, usize)]) -> Vec<ActivityKind> {
    counts.iter().map(|(kind, _)| *kind).collect()
}

fn numbers(counts: &[(ActivityKind, usize)]) -> Vec<usize> {
    counts.iter().map(|(_, count)| *count).collect()
}

fn with_model_style(style: ModelStyle) -> RowLayout {
    RowLayout::new(&[RowPart::Model, RowPart::Gap]).changing(RowLayoutChange {
        model_style: Some(style),
        ..RowLayoutChange::default()
    })
}

/// The lines of the hover card under the standard template, as the Swift cases draw it.
fn card_lines(snapshot: &SessionSnapshot) -> Vec<String> {
    hover_card_text(snapshot, start(), &RowLayout::standard(), None, None)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn without_the_name() -> RowLayout {
    let parts: Vec<RowPart> = RowLayout::standard()
        .parts()
        .iter()
        .copied()
        .filter(|part| *part != RowPart::Name)
        .collect();
    RowLayout::new(&parts)
}

fn telemetry(tokens: i64, percentage: Option<f64>) -> SessionContextTelemetry {
    SessionContextTelemetry {
        total_input_tokens: tokens,
        used_percentage: percentage,
    }
}

// MARK: - RowPartTextTests

#[test]
fn the_model_part_says_the_effort_only_when_it_is_asked_to() {
    let mut codex = codex(SessionPhase::Idle);
    codex.title = Some("Port the probe".to_owned());
    codex.model_name = Some("gpt-5-codex".to_owned());
    codex.reasoning_effort = Some("high".to_owned());

    assert_eq!(
        row_part_text(RowPart::Model, &codex, &with_model_style(ModelStyle::Plain)).as_deref(),
        Some("gpt-5-codex")
    );
    assert_eq!(
        row_part_text(
            RowPart::Model,
            &codex,
            &with_model_style(ModelStyle::Effort)
        )
        .as_deref(),
        Some("gpt-5-codex · high")
    );
}

#[test]
fn a_model_with_no_effort_reported_is_drawn_without_a_separator() {
    let mut claude = claude(SessionPhase::Idle);
    claude.model_name = Some("claude-opus-5".to_owned());

    assert_eq!(
        row_part_text(
            RowPart::Model,
            &claude,
            &with_model_style(ModelStyle::Effort)
        )
        .as_deref(),
        Some("claude-opus-5")
    );
}

#[test]
fn the_context_part_draws_whichever_number_was_asked_for() {
    let mut session = claude(SessionPhase::Idle);
    session.context_telemetry = Some(telemetry(212_000, Some(63.0)));

    assert_eq!(
        widget_context_text(&session, ContextStyle::Percent).as_deref(),
        Some("63%")
    );
    assert_eq!(
        widget_context_text(&session, ContextStyle::Tokens).as_deref(),
        Some("212k")
    );
    assert_eq!(
        widget_context_text(&session, ContextStyle::Both).as_deref(),
        Some("63% · 212k")
    );
}

#[test]
fn asking_for_a_share_nobody_reported_draws_the_count() {
    let mut session = claude(SessionPhase::Idle);
    session.context_telemetry = Some(telemetry(85_000, None));

    assert_eq!(
        widget_context_text(&session, ContextStyle::Percent).as_deref(),
        Some("85k")
    );
    assert_eq!(
        widget_context_text(&session, ContextStyle::Both).as_deref(),
        Some("85k")
    );
}

#[test]
fn the_parts_without_a_choice_say_what_the_card_says() {
    let mut codex = codex(SessionPhase::Idle);
    codex.client_kind = Some(SessionClientKind::Cli);
    codex.thread_kind = Some(SessionThreadKind::Subagent);
    codex.thread_nickname = Some("Darwin".to_owned());
    codex.git_branch = Some("row-format".to_owned());
    let layout = RowLayout::standard();

    assert_eq!(
        row_part_text(RowPart::Host, &codex, &layout).as_deref(),
        Some("CLI")
    );
    assert_eq!(
        row_part_text(RowPart::Thread, &codex, &layout).as_deref(),
        Some("subagent Darwin")
    );
    assert_eq!(
        row_part_text(RowPart::Branch, &codex, &layout).as_deref(),
        Some("row-format")
    );
    assert_eq!(
        row_part_text(RowPart::Project, &codex, &layout),
        codex.project_name
    );
}

#[test]
fn a_part_the_session_cannot_fill_says_nothing() {
    let mut plain = claude(SessionPhase::Idle);
    plain.thread_kind = Some(SessionThreadKind::User);
    plain.git_branch = None;
    plain.model_name = None;

    for part in [RowPart::Thread, RowPart::Branch, RowPart::Model] {
        assert_eq!(
            row_part_text(part, &plain, &RowLayout::standard()),
            None,
            "{part:?} drew something"
        );
    }
}

#[test]
fn the_parts_that_are_not_text_have_none_of_it() {
    let session = claude(SessionPhase::Idle);

    for part in [
        RowPart::Timer,
        RowPart::Lamp,
        RowPart::Agent,
        RowPart::Fault,
        RowPart::Counters,
        RowPart::Context,
        RowPart::Resources,
        RowPart::Gap,
    ] {
        assert_eq!(
            row_part_text(part, &session, &RowLayout::standard()),
            None,
            "{part:?} is not a word"
        );
    }
}

// MARK: - HUDStatusTextTests, the row's half

#[test]
fn counts_waiting_activities_by_kind() {
    let mut waiting = claude(SessionPhase::WaitingForChildren);
    waiting.activities = vec![
        activity("shell", ActivityKind::Shell),
        activity("agent", ActivityKind::Subagent),
        activity("agent-2", ActivityKind::Subagent),
    ];

    let counts = activity_counts(&waiting);

    assert_eq!(
        kinds(&counts),
        [ActivityKind::Subagent, ActivityKind::Shell],
        "the order is fixed, not the arrival order"
    );
    assert_eq!(numbers(&counts), [2, 1]);
}

#[test]
fn an_advisor_call_is_counted_beside_compaction_and_without_a_number() {
    let mut executing = claude(SessionPhase::Executing);
    executing.activities = vec![
        activity("shell", ActivityKind::Shell),
        activity("advisor", ActivityKind::Advisor),
        activity("compaction", ActivityKind::Compaction),
    ];

    assert_eq!(
        kinds(&activity_counts(&executing)),
        [
            ActivityKind::Compaction,
            ActivityKind::Advisor,
            ActivityKind::Shell
        ]
    );
    assert_eq!(
        counter_text(ActivityKind::Advisor, 1),
        None,
        "a digit that never varies says nothing"
    );
    assert_eq!(
        activity_name(ActivityKind::Advisor, 1),
        "asking the advisor"
    );
}

#[test]
fn each_counter_explains_itself_in_words_and_agrees_with_its_number() {
    assert_eq!(activity_name(ActivityKind::Subagent, 1), "1 subagent");
    assert_eq!(activity_name(ActivityKind::Subagent, 3), "3 subagents");
    assert_eq!(activity_name(ActivityKind::Shell, 2), "2 shell commands");
    assert_eq!(
        activity_name(ActivityKind::BackgroundTask, 1),
        "1 background task"
    );
    assert_eq!(activity_name(ActivityKind::Tool, 4), "4 tool calls");

    let mut busy = claude(SessionPhase::Executing);
    busy.activities = vec![
        activity("agent", ActivityKind::Subagent),
        activity("shell", ActivityKind::Shell),
        activity("shell-2", ActivityKind::Shell),
    ];

    let line = activities_text(&busy);
    assert_eq!(line, "waiting on 1 subagent · 2 shell commands");
    assert_eq!(
        line.matches("waiting on").count(),
        1,
        "said once, not per count"
    );
    assert!(!line.contains("running"));
    assert_eq!(
        activities_text(&claude(SessionPhase::Idle)),
        "",
        "a quiet session waits on nothing"
    );
}

#[test]
fn the_row_says_how_full_the_context_is_rather_than_how_large_it_is() {
    let mut session = claude(SessionPhase::Executing);
    session.context_telemetry = Some(telemetry(85_000, Some(42.5)));

    assert_eq!(
        widget_context_text(&session, ContextStyle::Percent).as_deref(),
        Some("43%")
    );
}

#[test]
fn without_a_percentage_the_row_falls_back_to_the_count() {
    let mut session = claude(SessionPhase::Executing);
    session.context_telemetry = Some(telemetry(85_000, None));

    assert_eq!(
        widget_context_text(&session, ContextStyle::Percent).as_deref(),
        Some("85k")
    );
}

#[test]
fn a_quiet_session_carries_no_counters_at_all() {
    let mut claude_desktop = claude(SessionPhase::Executing);
    claude_desktop.client_kind = Some(SessionClientKind::Desktop);
    let mut codex_cli = codex(SessionPhase::Completed);
    codex_cli.client_kind = Some(SessionClientKind::Cli);

    assert!(activity_counts(&claude_desktop).is_empty());
    assert_eq!(
        widget_context_text(&claude_desktop, ContextStyle::Percent),
        None
    );
    assert!(activity_counts(&codex_cli).is_empty());
}

#[test]
fn an_mcp_servers_question_is_counted_first_and_without_a_number() {
    let mut asked = claude(SessionPhase::WaitingForUser);
    asked.activities = vec![activity("mcp-call", ActivityKind::Tool)];
    asked.set_awaited_dialogs(vec![AwaitedDialog {
        activity_id: Some("elicitation".to_owned()),
        kind: Some(UserInputRequestKind::Elicitation),
        ..AwaitedDialog::default()
    }]);

    assert_eq!(
        kinds(&activity_counts(&asked)),
        [ActivityKind::Elicitation, ActivityKind::Tool]
    );
    assert_eq!(counter_text(ActivityKind::Elicitation, 1), None);
    assert_eq!(
        activities_text(&asked),
        "waiting on your answer to an MCP server · 1 tool call"
    );

    asked.clear_awaited();
    assert_eq!(
        kinds(&activity_counts(&asked)),
        [ActivityKind::Tool],
        "answered, it is gone"
    );
}

#[test]
fn the_elapsed_time_changes_unit_rather_than_width() {
    assert_eq!(compact_elapsed(0.0), "0s");
    assert_eq!(compact_elapsed(59.0), "59s");
    assert_eq!(compact_elapsed(60.0), "1m");
    assert_eq!(compact_elapsed(59.0 * 60.0 + 59.0), "59m");
    assert_eq!(compact_elapsed(3_600.0), "1h");
    assert_eq!(compact_elapsed(23.0 * 3_600.0), "23h");
    assert_eq!(compact_elapsed(24.0 * 3_600.0), "1d");

    for interval in [
        0.0,
        59.0,
        60.0,
        3_599.0,
        3_600.0,
        86_400.0,
        400.0 * 86_400.0,
    ] {
        assert!(
            compact_elapsed(interval).chars().count() <= 3,
            "{interval} printed too wide"
        );
    }
}

#[test]
fn a_clock_running_backwards_reads_as_zero() {
    assert_eq!(compact_elapsed(-10.0), "0s");
}

// MARK: - BackgroundWorkRowTests

#[test]
fn a_finished_row_counts_what_it_left_running() {
    let mut completed = claude(SessionPhase::Completed);
    completed.background_work = Some(vec![BackgroundWorkKind::Shell, BackgroundWorkKind::Monitor]);

    let counts = activity_counts(&completed);

    assert_eq!(kinds(&counts), [ActivityKind::BackgroundTask]);
    assert_eq!(numbers(&counts), [2]);
}

#[test]
fn the_sessions_own_list_replaces_the_calls_the_app_counted() {
    let mut completed = claude(SessionPhase::WaitingForChildren);
    completed.activities = vec![background_call("call")];
    completed.background_work = Some(vec![BackgroundWorkKind::Shell]);

    assert_eq!(
        numbers(&activity_counts(&completed)),
        [1],
        "one command, counted once"
    );
}

#[test]
fn a_row_with_no_list_of_its_own_still_counts_the_calls_it_saw() {
    let mut waiting = claude(SessionPhase::WaitingForChildren);
    waiting.activities = vec![background_call("call")];

    assert_eq!(numbers(&activity_counts(&waiting)), [1]);
}

#[test]
fn the_card_names_what_is_still_running() {
    let mut completed = claude(SessionPhase::Completed);
    completed.background_work = Some(vec![
        BackgroundWorkKind::Shell,
        BackgroundWorkKind::Shell,
        BackgroundWorkKind::Monitor,
    ]);

    assert!(
        card_lines(&completed)
            .contains(&"still running in the background: 2 shell commands · 1 monitor".to_owned()),
        "the card explains the counter the row has room only to number"
    );
}

#[test]
fn the_card_never_says_the_turn_is_waiting_on_work_it_walked_away_from() {
    let mut completed = claude(SessionPhase::Completed);
    completed.background_work = Some(vec![BackgroundWorkKind::Shell]);

    let card = card_lines(&completed);
    assert!(
        !card.iter().any(|line| line.contains("waiting on")),
        "the turn ended, so it waits on nothing"
    );
    assert!(card.contains(&"still running in the background: 1 shell command".to_owned()));
}

#[test]
fn a_row_with_no_list_still_names_the_background_call_it_saw() {
    let mut waiting = claude(SessionPhase::WaitingForChildren);
    waiting.activities = vec![background_call("call")];

    assert!(card_lines(&waiting).contains(&"still running in the background: 1 task".to_owned()));
}

#[test]
fn a_subagent_is_not_drawn_twice_because_it_is_in_both_lists() {
    let mut waiting = claude(SessionPhase::WaitingForChildren);
    waiting.activities = vec![SessionActivity {
        outlives_turn: true,
        ..activity("agent", ActivityKind::Subagent)
    }];
    waiting.background_work = Some(vec![
        BackgroundWorkKind::Subagent,
        BackgroundWorkKind::Shell,
    ]);

    let counts = activity_counts(&waiting);

    assert_eq!(
        kinds(&counts),
        [ActivityKind::Subagent, ActivityKind::BackgroundTask]
    );
    assert_eq!(numbers(&counts), [1, 1], "the agent once, the command once");
    let card = card_lines(&waiting);
    assert!(card.contains(&"waiting on 1 subagent".to_owned()));
    assert!(card.contains(&"still running in the background: 1 shell command".to_owned()));
    assert!(
        !card
            .iter()
            .any(|line| line.contains("background: 1 subagent")),
        "said once, by the line that has a symbol"
    );
}

#[test]
fn a_row_with_nothing_running_says_nothing_about_it() {
    let mut completed = claude(SessionPhase::Completed);
    completed.background_work = Some(Vec::new());

    assert!(activity_counts(&completed).is_empty());
    assert!(
        !card_lines(&completed)
            .iter()
            .any(|line| line.contains("in the background"))
    );
}

fn hook(
    event: &str,
    fields: &[(&str, &str)],
    runs_in_background: Option<bool>,
    background_work: Option<Vec<BackgroundWorkKind>>,
) -> EventEnvelope {
    let mut payload = BTreeMap::from([("session_id".to_owned(), JsonValue::string("id_session"))]);
    for (key, value) in fields {
        payload.insert((*key).to_owned(), JsonValue::string(value));
    }
    let mut request =
        HookIngressRequest::new(AgentSource::Claude, event, JsonValue::Object(payload));
    request.tool_runs_in_background = runs_in_background;
    request.background_work = background_work;
    normalize_request(&request, start()).expect("a hook of the current schema")
}

fn background_shell_call() -> EventEnvelope {
    hook(
        "PreToolUse",
        &[("tool_use_id", "call"), ("tool_name", "Bash")],
        Some(true),
        None,
    )
}

#[test]
fn a_background_command_is_counted_while_the_turn_that_started_it_runs_on() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("SessionStart", &[], None, None));
    ingest(&mut engine, &hook("UserPromptSubmit", &[], None, None));

    let working = ingest(&mut engine, &background_shell_call());

    assert_eq!(
        kinds(&activity_counts(&working)),
        [ActivityKind::BackgroundTask]
    );
    assert!(
        card_lines(&working).contains(&"still running in the background: 1 task".to_owned()),
        "the card said nothing about the command the turn had just started"
    );
}

#[test]
fn the_stop_that_ends_the_turn_names_the_command_it_left_running() {
    let mut engine = SessionStateEngine::new();
    ingest(&mut engine, &hook("SessionStart", &[], None, None));
    ingest(&mut engine, &hook("UserPromptSubmit", &[], None, None));
    ingest(&mut engine, &background_shell_call());

    let completed = ingest(
        &mut engine,
        &hook("Stop", &[], None, Some(vec![BackgroundWorkKind::Shell])),
    );

    assert_eq!(
        numbers(&activity_counts(&completed)),
        [1],
        "one command, counted once"
    );
    assert!(
        card_lines(&completed)
            .contains(&"still running in the background: 1 shell command".to_owned())
    );
}

// MARK: - DiscoveredProcessRowTests, the row's name

#[test]
fn a_row_without_a_name_shows_the_directory_it_is_working_in() {
    let discovered = DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 4_242,
        started_at: now(),
        project_name: Some("agent-watch".to_owned()),
        known_session_label: None,
        client_kind: None,
    }
    .row(0);
    let mut unnamed = SessionSnapshot::new("claude:abc", AgentSource::Claude, 1, now());
    unnamed.project_name = Some("agent-watch".to_owned());

    let standard = RowLayout::standard();
    assert_eq!(
        row_name(&discovered, &standard, true).as_deref(),
        Some("[still no name] in agent-watch ⓘ")
    );
    assert_eq!(
        row_name(&unnamed, &standard, true).as_deref(),
        Some("[still no name] in agent-watch ⓘ")
    );

    let mut named = unnamed.clone();
    named.title = Some("Slack thread diagnostic".to_owned());
    assert_eq!(
        row_name(&named, &standard, true).as_deref(),
        Some("Slack thread diagnostic"),
        "a name of its own still wins over the directory"
    );
    assert_eq!(
        row_name(&discovered, &without_the_name(), true),
        None,
        "the setting hides what a row is about, whichever source named it"
    );
}

// MARK: - Only here: names

#[test]
fn a_name_of_spaces_is_a_name_and_an_empty_one_is_not() {
    let mut session = claude(SessionPhase::Idle);
    session.project_name = Some("agent-watch".to_owned());
    let standard = RowLayout::standard();

    session.title = Some("  ".to_owned());
    assert_eq!(row_name(&session, &standard, true).as_deref(), Some("  "));

    session.title = Some(String::new());
    assert_eq!(
        row_name(&session, &standard, false).as_deref(),
        Some("[still no name] in agent-watch"),
        "unmarked for what assistive technology reads"
    );
    assert_eq!(
        format!("{NO_NAME_YET} in agent-watch {NO_NAME_MARK}"),
        row_name(&session, &standard, true).expect("a stand-in")
    );

    session.project_name = Some(String::new());
    assert_eq!(row_name(&session, &standard, true), None);
}

#[test]
fn the_name_only_style_draws_no_stand_in() {
    let mut session = claude(SessionPhase::Idle);
    session.title = None;
    session.project_name = Some("agent-watch".to_owned());
    let title_only = RowLayout::standard().changing(RowLayoutChange {
        name_style: Some(NameStyle::Title),
        ..RowLayoutChange::default()
    });

    assert_eq!(row_name(&session, &title_only, true), None);
    assert_eq!(
        row_part_text(RowPart::Name, &session, &RowLayout::standard()).as_deref(),
        Some("[still no name] in agent-watch ⓘ")
    );

    session.title = Some("Fix the row".to_owned());
    assert_eq!(
        row_name(&session, &title_only, true).as_deref(),
        Some("Fix the row")
    );
}

#[test]
fn the_parts_of_a_place_say_the_project_and_an_empty_effort_says_nothing() {
    let mut codex = codex(SessionPhase::Idle);
    codex.project_name = Some("agent-watch".to_owned());
    codex.git_branch = Some(String::new());
    codex.model_name = Some("gpt-5-codex".to_owned());
    codex.reasoning_effort = Some(String::new());

    assert_eq!(
        row_part_text(RowPart::Project, &codex, &RowLayout::standard()).as_deref(),
        Some("agent-watch")
    );
    assert_eq!(
        row_part_text(RowPart::Branch, &codex, &RowLayout::standard()),
        None
    );
    assert_eq!(
        row_part_text(
            RowPart::Model,
            &codex,
            &with_model_style(ModelStyle::Effort)
        )
        .as_deref(),
        Some("gpt-5-codex")
    );
}

#[test]
fn a_thread_says_whose_it_is() {
    let mut codex = codex(SessionPhase::Idle);
    assert_eq!(thread_text(&codex), None, "nothing said, nothing drawn");

    codex.thread_kind = Some(SessionThreadKind::Subagent);
    assert_eq!(thread_text(&codex).as_deref(), Some("subagent"));

    codex.thread_kind = Some(SessionThreadKind::Review);
    codex.thread_nickname = Some("Darwin".to_owned());
    assert_eq!(thread_text(&codex).as_deref(), Some("review thread"));
}

#[test]
fn an_empty_project_is_no_project() {
    let mut session = claude(SessionPhase::Idle);
    session.project_name = Some(String::new());

    assert_eq!(
        row_part_text(RowPart::Project, &session, &RowLayout::standard()),
        None
    );
}

#[test]
fn a_background_session_on_screen_in_a_terminal_is_hosted_by_the_terminal() {
    let mut background = claude(SessionPhase::Idle);
    background.client_kind = Some(SessionClientKind::Background);
    assert_eq!(
        row_part_text(RowPart::Host, &background, &RowLayout::standard()).as_deref(),
        Some("Background")
    );

    background.viewer_process_id = Some(77);
    assert_eq!(
        row_part_text(RowPart::Host, &background, &RowLayout::standard()).as_deref(),
        Some("CLI")
    );

    background.client_kind = Some(SessionClientKind::Headless);
    assert_eq!(
        row_part_text(RowPart::Host, &background, &RowLayout::standard()).as_deref(),
        Some("Headless")
    );
    background.client_kind = Some(SessionClientKind::Desktop);
    assert_eq!(
        row_part_text(RowPart::Host, &background, &RowLayout::standard()).as_deref(),
        Some("Desktop")
    );
}

// MARK: - Only here: counters

#[test]
fn the_counters_stand_in_this_order() {
    assert_eq!(
        COUNTER_ORDER,
        [
            ActivityKind::Elicitation,
            ActivityKind::Compaction,
            ActivityKind::Advisor,
            ActivityKind::Subagent,
            ActivityKind::Shell,
            ActivityKind::BackgroundTask,
            ActivityKind::Tool,
        ]
    );

    let mut everything = claude(SessionPhase::Executing);
    everything.activities = vec![
        activity("tool", ActivityKind::Tool),
        background_call("background"),
        activity("shell", ActivityKind::Shell),
        activity("agent", ActivityKind::Subagent),
        activity("advisor", ActivityKind::Advisor),
        activity("compaction", ActivityKind::Compaction),
    ];
    everything.set_awaited_dialogs(vec![AwaitedDialog {
        kind: Some(UserInputRequestKind::Elicitation),
        ..AwaitedDialog::default()
    }]);

    assert_eq!(kinds(&activity_counts(&everything)), COUNTER_ORDER);
}

#[test]
fn only_a_question_from_an_mcp_server_is_counted_as_one() {
    let mut asked = claude(SessionPhase::WaitingForUser);
    asked.set_awaited_dialogs(vec![
        AwaitedDialog {
            kind: Some(UserInputRequestKind::Approval),
            ..AwaitedDialog::default()
        },
        AwaitedDialog {
            agent_id: Some("agent".to_owned()),
            kind: None,
            ..AwaitedDialog::default()
        },
    ]);

    assert!(activity_counts(&asked).is_empty());
}

#[test]
fn every_counter_but_the_single_ones_carries_its_number() {
    for kind in ActivityKind::ALL {
        let single = matches!(
            kind,
            ActivityKind::Compaction | ActivityKind::Advisor | ActivityKind::Elicitation
        );
        assert_eq!(
            counter_text(kind, 3),
            (!single).then(|| "3".to_owned()),
            "{kind:?}"
        );
    }
    assert_eq!(
        activity_name(ActivityKind::Compaction, 2),
        "compacting context"
    );
    assert_eq!(
        activity_name(ActivityKind::Elicitation, 2),
        "your answer to an MCP server"
    );
    assert_eq!(activity_name(ActivityKind::Tool, 1), "1 tool call");
    assert_eq!(activity_name(ActivityKind::Shell, 1), "1 shell command");
    assert_eq!(
        activity_name(ActivityKind::BackgroundTask, 2),
        "2 background tasks"
    );
}

#[test]
fn background_work_is_named_in_the_order_of_its_kinds() {
    let mut completed = claude(SessionPhase::Completed);
    completed.background_work = Some(vec![
        BackgroundWorkKind::Other,
        BackgroundWorkKind::Workflow,
        BackgroundWorkKind::Monitor,
        BackgroundWorkKind::Other,
        BackgroundWorkKind::Shell,
        BackgroundWorkKind::Workflow,
    ]);

    assert_eq!(
        background_work_text(&completed),
        "still running in the background: 1 shell command · 1 monitor · 2 workflows · 2 tasks"
    );

    completed.background_work = Some(vec![
        BackgroundWorkKind::Workflow,
        BackgroundWorkKind::Monitor,
        BackgroundWorkKind::Monitor,
        BackgroundWorkKind::Shell,
        BackgroundWorkKind::Shell,
        BackgroundWorkKind::Other,
    ]);
    assert_eq!(
        background_work_text(&completed),
        "still running in the background: 2 shell commands · 2 monitors · 1 workflow · 1 task"
    );
}

// MARK: - Only here: numbers

#[test]
fn the_share_is_rounded_half_away_from_zero() {
    let share = |percentage: f64| {
        let mut session = claude(SessionPhase::Executing);
        session.context_telemetry = Some(telemetry(1, Some(percentage)));
        widget_context_text(&session, ContextStyle::Percent).expect("a share")
    };

    assert_eq!(share(62.5), "63%");
    assert_eq!(share(62.4), "62%");
    assert_eq!(share(0.4), "0%");
    assert_eq!(share(-0.4), "0%");
    assert_eq!(share(100.0), "100%");
}

#[test]
fn a_thousand_tokens_is_the_first_count_in_thousands() {
    let tokens = |count: i64| {
        let mut session = claude(SessionPhase::Executing);
        session.context_telemetry = Some(telemetry(count, None));
        widget_context_text(&session, ContextStyle::Tokens).expect("a count")
    };

    assert_eq!(tokens(999), "999");
    assert_eq!(tokens(1_000), "1k");
    assert_eq!(tokens(1_999), "1k");
    assert_eq!(tokens(0), "0");
}

#[test]
fn the_timer_rounds_its_seconds_and_stops_at_ninety_nine_days() {
    assert_eq!(compact_elapsed(59.4), "59s");
    assert_eq!(compact_elapsed(59.5), "1m");
    assert_eq!(compact_elapsed(3_599.0), "59m");
    assert_eq!(compact_elapsed(86_399.0), "23h");
    assert_eq!(compact_elapsed(99.0 * 86_400.0), "99d");
    assert_eq!(compact_elapsed(400.0 * 86_400.0), "99d");
    assert_eq!(compact_elapsed(-0.4), "0s");
}

/// Where Swift's `Int(_:)` would stop the app, the timer reads a value at the end of its range.
#[test]
fn a_time_no_integer_holds_reads_at_the_end_of_the_range() {
    assert_eq!(compact_elapsed(f64::NAN), "0s");
    assert_eq!(compact_elapsed(1e300), "99d");
    assert_eq!(compact_elapsed(-1e300), "0s");
}

#[test]
fn the_timer_between_two_moments_reads_the_seconds_between_them() {
    assert_eq!(compact_elapsed_between(moment(3_090), moment(3_000)), "1m");
    assert_eq!(compact_elapsed_between(moment(3_000), moment(3_090)), "0s");
    assert_eq!(
        compact_elapsed_between(
            Moment::from_unix_nanoseconds(3_059_500_000_000),
            moment(3_000)
        ),
        "1m"
    );
    assert_eq!(
        compact_elapsed_between(
            Moment::from_unix_nanoseconds(i64::MAX),
            Moment::from_unix_nanoseconds(i64::MIN)
        ),
        "99d"
    );
}

// MARK: - HUDStatusTextTests, the usage line

/// The clock a UTC system with a 24-hour day would give: `14:05`, `Fri`.
fn utc_clock(moment: Moment, style: ClockText) -> String {
    let seconds = moment.unix_nanoseconds().div_euclid(1_000_000_000);
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    match style {
        ClockText::TimeOfDay => format!("{:02}:{:02}", of_day / 3_600, of_day % 3_600 / 60),
        // The first of January 1970 was a Thursday.
        ClockText::Weekday => ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]
            [usize::try_from(days.rem_euclid(7)).expect("a remainder of 7")]
        .to_owned(),
    }
}

/// 2026-11-20 14:05 UTC, a Friday.
const TAKEN: i64 = 1_795_183_500;

fn window(percentage: f64, resets_at: Option<i64>) -> UsageWindow {
    UsageWindow {
        used_percentage: percentage,
        resets_at: resets_at.map(moment),
    }
}

fn limits(five_hour: Option<UsageWindow>, seven_day: Option<UsageWindow>) -> AgentUsageLimits {
    AgentUsageLimits {
        source: AgentSource::Claude,
        five_hour,
        seven_day,
        observed_at: moment(TAKEN),
    }
}

#[test]
fn shows_only_the_usage_windows_the_provider_actually_reported() {
    let text = usage_text(&limits(Some(window(17.0, None)), None), None, &utc_clock);

    assert_eq!(text, "Claude  ·  5h 17%  ·  as of 14:05");
}

#[test]
fn says_when_each_window_starts_again() {
    let text = usage_text(
        &limits(
            // 2026-11-20 22:30 and 2026-11-27 19:00.
            Some(window(21.0, Some(1_795_213_800))),
            Some(window(3.0, Some(1_795_806_000))),
        ),
        None,
        &utc_clock,
    );

    assert_eq!(
        text,
        "Claude  ·  5h 21% till 22:30  ·  7d 3% till Fri  ·  as of 14:05"
    );
}

#[test]
fn a_reset_before_the_figure_is_left_out() {
    // 2026-11-20 12:00, two hours before the figure.
    let text = usage_text(
        &limits(Some(window(21.0, Some(1_795_176_000))), None),
        None,
        &utc_clock,
    );

    assert_eq!(text, "Claude  ·  5h 21%  ·  as of 14:05");
}

// MARK: - Only here: the usage line

#[test]
fn a_reset_a_whole_day_away_is_its_weekday_and_one_at_the_figure_is_left_out() {
    let a_day = limits(Some(window(50.0, Some(TAKEN + 86_400))), None);
    let a_second_less = limits(Some(window(50.0, Some(TAKEN + 86_399))), None);
    let at_the_figure = limits(Some(window(50.0, Some(TAKEN))), None);

    assert_eq!(
        usage_text(&a_day, None, &utc_clock),
        "Claude  ·  5h 50% till Sat  ·  as of 14:05"
    );
    assert_eq!(
        usage_text(&a_second_less, None, &utc_clock),
        "Claude  ·  5h 50% till 14:04  ·  as of 14:05"
    );
    assert_eq!(
        usage_text(&at_the_figure, None, &utc_clock),
        "Claude  ·  5h 50%  ·  as of 14:05"
    );
}

#[test]
fn the_share_is_rounded_and_the_account_is_named_not_the_agent() {
    let mut codex = limits(Some(window(20.5, None)), Some(window(0.4, None)));
    codex.source = AgentSource::Codex;

    assert_eq!(
        usage_text(&codex, None, &utc_clock),
        "Codex  ·  5h 21%  ·  7d 0%  ·  as of 14:05"
    );
    assert_eq!(
        usage_text(&limits(None, None), None, &utc_clock),
        "Claude  ·  as of 14:05",
        "no window, and still the time the figure was taken"
    );
}

#[test]
fn the_short_form_says_expired_once_a_reset_has_passed() {
    let reset = TAKEN + 3_600;
    let reported = limits(Some(window(80.0, Some(reset))), None);

    assert_eq!(
        usage_text(&reported, Some(moment(reset - 1)), &utc_clock),
        "Claude 5h 80%"
    );
    assert_eq!(
        usage_text(&reported, Some(moment(reset)), &utc_clock),
        "Claude 5h expired"
    );
}

#[test]
fn the_short_form_says_stale_once_a_window_without_a_reset_has_gone_by() {
    let reported = limits(Some(window(80.0, None)), Some(window(10.0, None)));

    assert_eq!(
        usage_text(&reported, Some(moment(TAKEN + 5 * 3_600 - 1)), &utc_clock),
        "Claude 5h 80% · 7d 10%"
    );
    assert_eq!(
        usage_text(&reported, Some(moment(TAKEN + 5 * 3_600)), &utc_clock),
        "Claude 5h stale · 7d 10%"
    );
    assert_eq!(
        usage_text(&reported, Some(moment(TAKEN + 7 * 86_400 - 1)), &utc_clock),
        "Claude 5h stale · 7d 10%"
    );
    assert_eq!(
        usage_text(&reported, Some(moment(TAKEN + 7 * 86_400)), &utc_clock),
        "Claude 5h stale · 7d stale"
    );
    assert_eq!(
        usage_text(&limits(None, None), Some(moment(TAKEN)), &utc_clock),
        "Claude",
        "the short form leaves out what is not known, the time included"
    );
}

#[test]
fn the_short_form_names_the_moment_it_next_changes() {
    let reset = TAKEN + 3_600;
    let one = limits(Some(window(80.0, Some(reset))), Some(window(10.0, None)));
    let behind = limits(Some(window(80.0, Some(TAKEN - 60))), None);
    let next = |limits: &[AgentUsageLimits], now| short_usage_changes_at(limits, moment(now));

    assert_eq!(next(&[one], TAKEN), Some(moment(reset)));
    assert_eq!(next(&[one], reset), Some(moment(TAKEN + 7 * 86_400)));
    assert_eq!(next(&[one], TAKEN + 7 * 86_400), None);
    assert_eq!(next(&[behind], TAKEN), Some(moment(TAKEN + 5 * 3_600)));
    assert_eq!(next(&[behind, one], TAKEN), Some(moment(reset)));
    assert_eq!(next(&[limits(None, None)], TAKEN), None);
}

#[test]
fn a_reset_behind_the_figure_ages_like_no_reset_at_all() {
    let behind = limits(Some(window(80.0, Some(TAKEN - 60))), None);

    assert_eq!(
        usage_text(&behind, Some(moment(TAKEN + 60)), &utc_clock),
        "Claude 5h 80%",
        "a reset before the figure is not a reset that has passed"
    );
    assert_eq!(
        usage_text(&behind, Some(moment(TAKEN + 5 * 3_600)), &utc_clock),
        "Claude 5h stale"
    );
}
